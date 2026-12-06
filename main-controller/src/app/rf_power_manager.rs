use common::PlatformMutex;
use embassy_sync::watch::Watch;
use embassy_time::Instant;

use crate::app::events::{
    COUPLER_METRICS, HF_AMP_ENABLED, MODE, PA_TEMPERATURES, RF_POWER, TX_DRIVE,
};
use crate::app::types::{
    CouplerMetrics, Mode, PaTemperatures, RfPower, TxDrive, PA_THERMAL_LIMIT_C,
};
use crate::control_board::events::{
    EmergencyReason, PdContract, PowerTelemetry, PA_EMERGENCY, PD_CONTRACT, POWER_TELEMETRY,
};

#[derive(Debug, defmt::Format)]
pub enum RfPowerManagerError {}

#[druzhba_macros::module(error = RfPowerManagerError)]
pub struct RfPowerManager {
    /// Last published drive; `step_drive` steps from it.
    drive: TxDrive,
    /// Amp allowed for this TX: supply checked on TX entry, cleared by a thermal trip.
    tx_amp: bool,
    coupler_at: Option<Instant>,
    tx_since: Option<Instant>,
    coupler_faulted: bool,

    #[dep(MODE)]
    mode: Mode,

    #[dep(RF_POWER)]
    setpoint: RfPower,

    #[dep(POWER_TELEMETRY)]
    telem: PowerTelemetry,

    #[dep(PD_CONTRACT)]
    contract: PdContract,

    #[dep(COUPLER_METRICS)]
    coupler: CouplerMetrics,

    #[dep(PA_TEMPERATURES)]
    temps: PaTemperatures,
}

impl RfPowerManager {
    pub const FULL_SCALE_W: u32 = 50;
    pub const AFT05_MIN_MV: u16 = 1750;
    pub const BLP5_MIN_MV: u16 = 1550;
    pub const BIAS_MAX_MV: u16 = 2500;
    pub const BIAS_STEP_MV: u16 = 50;
    const IF_MAX_CP: u16 = 10_000;
    const IF_STEP_CP: u16 = 1_000;
    const POWER_MARGIN_W: f32 = 0.5;
    const VBUS_LIMIT_NUM: u32 = 9;
    const VBUS_LIMIT_DEN: u32 = 10;
    const RAIL_SAG_MV: u32 = 12_500;
    const AMP_SPARE_MW: u32 = 10_000;
    const AMP_SUPPLY_MW: u32 = 20_000;

    pub fn setpoint_w(centipercent: u16) -> f32 {
        centipercent.min(10_000) as f32 / 10_000.0 * Self::FULL_SCALE_W as f32
    }

    pub fn idle_drive() -> TxDrive {
        TxDrive {
            if_cp: 0,
            urc_on: false,
            driver_mv: Self::AFT05_MIN_MV,
            final_mv: Self::BLP5_MIN_MV,
        }
    }

    pub fn thermal_cp(worst_c: i16) -> u16 {
        let full = PA_THERMAL_LIMIT_C * 8 / 10;
        let zero = PA_THERMAL_LIMIT_C * 9 / 10;
        if worst_c <= full {
            10_000
        } else if worst_c >= zero {
            0
        } else {
            ((zero - worst_c) as u32 * 10_000 / (zero - full) as u32) as u16
        }
    }

    pub fn supply_for_amp(contract_mw: u32, vbus_mw: u32, pa_mw: u32) -> bool {
        if contract_mw > Self::AMP_SUPPLY_MW {
            return true;
        }
        let rest = vbus_mw.saturating_sub(pa_mw);
        contract_mw.saturating_sub(rest) >= Self::AMP_SPARE_MW
    }

    pub fn power_limited(vbus_mw: u32, contract_mw: u32, rail_mv: u32) -> bool {
        let vbus_full = contract_mw > 0
            && vbus_mw.saturating_mul(Self::VBUS_LIMIT_DEN)
                >= contract_mw.saturating_mul(Self::VBUS_LIMIT_NUM);
        let rail_sag = rail_mv > 0 && rail_mv < Self::RAIL_SAG_MV;
        vbus_full || rail_sag
    }

    pub fn step_drive(
        prev: TxDrive,
        setpoint_w: f32,
        forward_w: f32,
        coupler_ok: bool,
        power_limited: bool,
        thermal_cp: u16,
        amp_on: bool,
    ) -> TxDrive {
        if !coupler_ok {
            return Self::idle_drive();
        }
        let allowed_w = setpoint_w * thermal_cp as f32 / 10_000.0;
        let mut drive = prev;
        if !amp_on {
            drive.driver_mv = Self::AFT05_MIN_MV;
            drive.final_mv = Self::BLP5_MIN_MV;
        }
        if allowed_w <= 0.0 || power_limited || forward_w > allowed_w + Self::POWER_MARGIN_W {
            if amp_on
                && (drive.driver_mv > Self::AFT05_MIN_MV || drive.final_mv > Self::BLP5_MIN_MV)
            {
                drive.driver_mv = drive
                    .driver_mv
                    .saturating_sub(Self::BIAS_STEP_MV)
                    .max(Self::AFT05_MIN_MV);
                drive.final_mv = drive
                    .final_mv
                    .saturating_sub(Self::BIAS_STEP_MV)
                    .max(Self::BLP5_MIN_MV);
            } else if drive.urc_on {
                drive.urc_on = false;
            } else {
                drive.if_cp = drive.if_cp.saturating_sub(Self::IF_STEP_CP);
            }
        } else if forward_w + Self::POWER_MARGIN_W < allowed_w {
            if drive.if_cp < Self::IF_MAX_CP {
                drive.if_cp = drive
                    .if_cp
                    .saturating_add(Self::IF_STEP_CP)
                    .min(Self::IF_MAX_CP);
            } else if !drive.urc_on {
                drive.urc_on = true;
            } else if amp_on {
                drive.driver_mv = drive
                    .driver_mv
                    .saturating_add(Self::BIAS_STEP_MV)
                    .min(Self::BIAS_MAX_MV);
                drive.final_mv = drive
                    .final_mv
                    .saturating_add(Self::BIAS_STEP_MV)
                    .min(Self::BIAS_MAX_MV);
            }
        }
        drive
    }

    pub fn new() -> Self {
        Self {
            drive: TxDrive::default(),
            tx_amp: false,
            coupler_at: None,
            tx_since: None,
            coupler_faulted: false,
            mode: Mode::StandBy,
            setpoint: RfPower::new(0),
            telem: PowerTelemetry::default(),
            contract: PdContract::default(),
            coupler: CouplerMetrics {
                forward_w: 0.0,
                reflected_w: 0.0,
                vswr: 1.0,
            },
            temps: PaTemperatures {
                driver_c: 0,
                final_c: 0,
            },
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        _mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, Self>,
        _spawner: embassy_executor::SendSpawner,
    ) {
    }

    async fn update(&mut self, change: RfPowerManagerDepChange) -> Result<(), RfPowerManagerError> {
        let now = Instant::now();
        let tx = self.mode == Mode::Tx;
        let worst_c = self.temps.driver_c.max(self.temps.final_c);

        match change {
            RfPowerManagerDepChange::mode { to: Mode::Tx, .. } => {
                self.tx_since = Some(now);
                self.coupler_at = None;
                self.coupler_faulted = false;
                self.drive = Self::idle_drive();
                self.tx_amp = Self::supply_for_amp(
                    self.contract.power_mw,
                    self.telem.vbus_power_mw,
                    self.telem.pa_power_mw,
                );
            }
            RfPowerManagerDepChange::mode { .. } => {
                self.tx_since = None;
                self.coupler_at = None;
                self.tx_amp = false;
            }
            RfPowerManagerDepChange::coupler { .. } => {
                self.coupler_at = Some(now);
                self.coupler_faulted = false;
            }
            _ => {}
        }
        let overheated = tx && worst_c >= PA_THERMAL_LIMIT_C;
        if overheated {
            self.tx_amp = false;
            PA_EMERGENCY.signal(EmergencyReason::Thermal);
        }

        let amp_on = tx && self.tx_amp;
        let drive = if !tx || overheated {
            TxDrive::default()
        } else {
            self.tx_drive(worst_c, amp_on)
        };
        self.drive = drive;

        publish(&HF_AMP_ENABLED, amp_on);
        publish(&TX_DRIVE, drive);
        Ok(())
    }

    /// TX drive: idle until the coupler reports, then one step towards the setpoint.
    fn tx_drive(&mut self, worst_c: i16, amp_on: bool) -> TxDrive {
        let coupler_ok = match self.coupler_at {
            Some(t) => t.elapsed().as_millis() < 500,
            None => self.tx_since.is_some_and(|t| t.elapsed().as_millis() < 500),
        };
        if !coupler_ok && !self.coupler_faulted {
            self.coupler_faulted = true;
            common::log_error!(mod: "RfPwr", "coupler missing");
        }
        if self.coupler_at.is_none() {
            return Self::idle_drive();
        }
        Self::step_drive(
            self.drive,
            Self::setpoint_w(self.setpoint.centipercent),
            self.coupler.forward_w,
            coupler_ok,
            Self::power_limited(
                self.telem.vbus_power_mw,
                self.contract.power_mw,
                self.telem.pa_voltage_mv,
            ),
            Self::thermal_cp(worst_c),
            amp_on,
        )
    }
}

/// Send `value` only when it differs from what the watch holds.
fn publish<T: Clone + PartialEq, const N: usize>(watch: &Watch<PlatformMutex, T, N>, value: T) {
    watch.sender().send_if_modified(|cur| {
        if cur.as_ref() == Some(&value) {
            return false;
        }
        *cur = Some(value.clone());
        true
    });
}
