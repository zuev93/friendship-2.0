use embassy_time::Instant;

use crate::app::events::{
    COUPLER_METRICS, HF_AMP_ENABLED, MODE, PA_TEMPERATURES, RF_POWER, TX_DRIVE,
};
use crate::app::types::{
    CouplerMetrics, Mode, PaTemperatures, RfPower, TxDrive, PA_THERMAL_LIMIT_C,
};
use crate::control_board::events::{
    EmergencyReason, PdContract, PowerTelemetry, EMERGENCY_SHUTDOWN, PD_CONTRACT, POWER_TELEMETRY,
};

#[derive(Debug, defmt::Format)]
pub enum RfPowerManagerError {}

#[druzhba_macros::module(error = RfPowerManagerError)]
pub struct RfPowerManager {
    drive: TxDrive,
    amp_on: bool,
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
            if amp_on && (drive.driver_mv > Self::AFT05_MIN_MV || drive.final_mv > Self::BLP5_MIN_MV) {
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
                drive.if_cp = drive.if_cp.saturating_add(Self::IF_STEP_CP).min(Self::IF_MAX_CP);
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

    fn publish_amp(&mut self, on: bool) {
        if self.amp_on == on {
            return;
        }
        self.amp_on = on;
        HF_AMP_ENABLED.sender().send(on);
    }

    pub fn new() -> Self {
        Self {
            drive: TxDrive::default(),
            amp_on: false,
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
        if let RfPowerManagerDepChange::coupler { .. } = change {
            self.coupler_at = Some(Instant::now());
            self.coupler_faulted = false;
        }
        if let RfPowerManagerDepChange::mode { to, .. } = change {
            if matches!(to, Mode::Tx) {
                self.tx_since = Some(Instant::now());
                self.coupler_at = None;
                self.coupler_faulted = false;
                self.drive = Self::idle_drive();
            } else {
                self.tx_since = None;
                self.coupler_at = None;
                self.drive = TxDrive::default();
                self.publish_amp(false);
                TX_DRIVE.sender().send(self.drive);
                return Ok(());
            }
        }
        if self.mode != Mode::Tx {
            return Ok(());
        }
        let worst = self.temps.driver_c.max(self.temps.final_c);
        if worst >= PA_THERMAL_LIMIT_C {
            EMERGENCY_SHUTDOWN.signal(EmergencyReason::Thermal);
            self.drive = TxDrive::default();
            self.publish_amp(false);
            TX_DRIVE.sender().send(self.drive);
            return Ok(());
        }
        let amp_on = Self::supply_for_amp(
            self.contract.power_mw,
            self.telem.vbus_power_mw,
            self.telem.pa_power_mw,
        );
        self.publish_amp(amp_on);
        let coupler_ok = match self.coupler_at {
            Some(t) => t.elapsed().as_millis() < 500,
            None => self.tx_since.is_some_and(|t| t.elapsed().as_millis() < 500),
        };
        if !coupler_ok && !self.coupler_faulted {
            self.coupler_faulted = true;
            common::log_error!(mod: "RfPwr", "coupler missing");
        }
        let prev = self.drive;
        self.drive = if self.coupler_at.is_none() {
            Self::idle_drive()
        } else {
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
                Self::thermal_cp(worst),
                amp_on,
            )
        };
        if self.drive != prev {
            let ms = self.tx_since.map(|t| t.elapsed().as_millis() as u32).unwrap_or(0);
            let fw = (self.coupler.forward_w * 1000.0) as u32;
            common::log_warn!(
                mod: "RfPwr",
                "t{} i{} u{} d{} f{} a{}",
                ms,
                self.drive.if_cp,
                self.drive.urc_on as u8,
                self.drive.driver_mv,
                fw,
                self.amp_on as u8
            );
        }
        TX_DRIVE.sender().send(self.drive);
        Ok(())
    }
}
