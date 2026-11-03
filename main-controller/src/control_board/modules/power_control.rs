use embassy_stm32::gpio::{Level, Output, Pin, Speed};
use embassy_stm32::Peri;
use embassy_time::{Duration, Ticker, Timer};

use crate::{
    app::events::{MODE, POWER_READY},
    app::types::Mode,
    control_board::{
        events::{
            EmergencyReason, PdContract, PowerTelemetry, EMERGENCY_SHUTDOWN, PA_CURRENT_READING,
            PA_CURRENT_REQUEST, PA_FAST_MODE, PD_CONTRACT, POWER_TELEMETRY, RAIL_13V8_READY,
        },
        types::{ControlBoardI2C, ControlBoardI2cMutex},
    },
    i2c_map::I2cAddress,
    runtime_stats::TaskId,
};
use common::drivers::ina228::Ina228;
use common::error::BsodError;

const SHUNT_MOHM: u16 = 10;
const VBUS_MAX_CURRENT_MA: u32 = 5000;
const PA_MAX_CURRENT_MA: u32 = 5000;
const RAIL_3V3_MAX_CURRENT_MA: u32 = 2000;

const RAIL_3V3_ENABLE_MV: u32 = 2700;
const RAIL_3V3_DISABLE_MV: u32 = 2500;
const RAIL_3V3_UVLO_HITS: u8 = 4;
const RAIL_3V3_UVLO_BLANK_MS: u64 = 200;
const RAIL_3V3_RETRY_MS: u64 = 500;

const TELEMETRY_PERIOD: Duration = Duration::from_millis(50);

#[derive(Debug, defmt::Format)]
pub enum PowerControlError {
    Init,
    Telemetry,
    PaCurrent,
    PaMode,
}

#[druzhba_macros::module(error = PowerControlError)]
pub struct PowerControl {
    pin_pa_enabled: Output<'static>,
    pin_3v3_enabled: Output<'static>,
    ina_vbus: Ina228<ControlBoardI2C>,
    ina_pa: Ina228<ControlBoardI2C>,
    ina_3v3: Ina228<ControlBoardI2C>,
    rail_3v3_enabled: bool,
    rail_3v3_uvlo_hits: u8,
    rail_3v3_blank_until: embassy_time::Instant,
    rail_3v3_retry_after: embassy_time::Instant,

    #[dep(MODE)]
    mode: Mode,
}

impl PowerControl {
    pub fn new(
        pin_pa_enabled: Peri<'static, impl Pin>,
        pin_3v3_enabled: Peri<'static, impl Pin>,
        i2c: ControlBoardI2cMutex,
        ina228_vbus_addr: I2cAddress,
        ina228_pa_addr: I2cAddress,
        ina228_3v3_addr: I2cAddress,
    ) -> Self {
        Self {
            pin_pa_enabled: Output::new(pin_pa_enabled, Level::Low, Speed::Medium),
            pin_3v3_enabled: Output::new(pin_3v3_enabled, Level::Low, Speed::Medium),
            mode: Mode::Booting,
            rail_3v3_enabled: false,
            rail_3v3_uvlo_hits: 0,
            rail_3v3_blank_until: embassy_time::Instant::from_ticks(0),
            rail_3v3_retry_after: embassy_time::Instant::from_ticks(0),
            ina_vbus: Ina228::new(
                ina228_vbus_addr.into(),
                SHUNT_MOHM,
                VBUS_MAX_CURRENT_MA,
                i2c,
            ),
            ina_pa: Ina228::new(ina228_pa_addr.into(), SHUNT_MOHM, PA_MAX_CURRENT_MA, i2c),
            ina_3v3: Ina228::new(
                ina228_3v3_addr.into(),
                SHUNT_MOHM,
                RAIL_3V3_MAX_CURRENT_MA,
                i2c,
            ),
        }
    }

    async fn update(&mut self, change: PowerControlDepChange) -> Result<(), PowerControlError> {
        let PowerControlDepChange::mode { from, to } = change;
        self.apply_mode(from, to).await
    }

    async fn apply_mode(&mut self, prev: Mode, mode: Mode) -> Result<(), PowerControlError> {
        match mode {
            Mode::Booting => {
                match self.init().await {
                    Ok(()) => {
                        POWER_READY.signal(());
                        Ok(())
                    }
                    Err(e) => {
                        common::log_error!(mod: "Power", "boot init failed");
                        common::log_bsod!(mod: "Power", BsodError::PowerInitFailed);
                        Err(e)
                    }
                }
            }
            Mode::StandBy => {
                self.pin_pa_enabled.set_low();
                self.disable_3v3_rail();
                RAIL_13V8_READY.sender().send(false);
                Ok(())
            }
            Mode::CoolDown => {
                self.pin_pa_enabled.set_low();
                if self.rail_3v3_enabled {
                    self.pin_3v3_enabled.set_high();
                }
                RAIL_13V8_READY.sender().send(false);
                Ok(())
            }
            Mode::WarmUp => {
                self.pin_pa_enabled.set_low();
                if self.rail_3v3_enabled {
                    self.pin_3v3_enabled.set_high();
                }
                RAIL_13V8_READY.sender().send(false);
                Ok(())
            }
            Mode::Rx => {
                if prev == Mode::Tx {
                    self.pin_pa_enabled.set_low();
                    RAIL_13V8_READY.sender().send(false);
                }
                if self.rail_3v3_enabled {
                    self.pin_3v3_enabled.set_high();
                }
                Ok(())
            }
            Mode::Degraded => {
                self.pin_pa_enabled.set_low();
                if self.rail_3v3_enabled {
                    self.pin_3v3_enabled.set_high();
                }
                RAIL_13V8_READY.sender().send(false);
                Ok(())
            }
            Mode::Tx => {
                self.pin_pa_enabled.set_high();
                if self.rail_3v3_enabled {
                    self.pin_3v3_enabled.set_high();
                }
                Timer::after_millis(50).await;
                RAIL_13V8_READY.sender().send(true);
                Ok(())
            }
        }
    }

    pub async fn update_3v3_rail(&mut self, voltage_mv: u32) {
        let now = embassy_time::Instant::now();

        if self.rail_3v3_enabled {
            if now < self.rail_3v3_blank_until {
                self.rail_3v3_uvlo_hits = 0;
                return;
            }

            if voltage_mv < RAIL_3V3_DISABLE_MV {
                self.rail_3v3_uvlo_hits = self.rail_3v3_uvlo_hits.saturating_add(1);
                if self.rail_3v3_uvlo_hits >= RAIL_3V3_UVLO_HITS {
                    common::log_warn!(
                        mod: "Power",
                        "3V3 UVLO trip: {} mV (inrush/load)",
                        voltage_mv
                    );
                    self.disable_3v3_rail();
                    self.rail_3v3_retry_after =
                        now + Duration::from_millis(RAIL_3V3_RETRY_MS);
                }
            } else {
                self.rail_3v3_uvlo_hits = 0;
            }
            return;
        }

        if voltage_mv >= RAIL_3V3_ENABLE_MV && now >= self.rail_3v3_retry_after {
            self.enable_3v3_rail();
        }
    }

    fn enable_3v3_rail(&mut self) {
        self.rail_3v3_enabled = true;
        self.rail_3v3_uvlo_hits = 0;
        self.rail_3v3_blank_until =
            embassy_time::Instant::now() + Duration::from_millis(RAIL_3V3_UVLO_BLANK_MS);
        if self.mode != Mode::StandBy && self.mode != Mode::Booting {
            self.pin_3v3_enabled.set_high();
        }
        // CoolDown keeps 3V3 for shutdown audio
    }

    fn disable_3v3_rail(&mut self) {
        self.rail_3v3_enabled = false;
        self.rail_3v3_uvlo_hits = 0;
        self.pin_3v3_enabled.set_low();
    }

    pub async fn read_pa_current_ma(&mut self) -> Result<i32, PowerControlError> {
        self.ina_pa
            .read_current_ma()
            .await
            .map_err(|_| PowerControlError::PaCurrent)
    }

    pub async fn set_pa_fast_mode(&mut self) -> Result<(), PowerControlError> {

        self.ina_pa
            .set_fast_mode()
            .await
            .map_err(|_| PowerControlError::PaMode)
    }

    pub async fn set_pa_normal_mode(&mut self) -> Result<(), PowerControlError> {

        self.ina_pa
            .set_normal_mode()
            .await
            .map_err(|_| PowerControlError::PaMode)
    }

    pub fn check_limits(
        &self,
        telemetry: &PowerTelemetry,
        pd_contract: &PdContract,
    ) -> Option<EmergencyReason> {
        let vbus_limit = (pd_contract.current_ma * 95) / 100;
        if telemetry.vbus_current_ma > 0 && telemetry.vbus_current_ma as u32 > vbus_limit {
            return Some(EmergencyReason::VbusOvercurrent);
        }

        if self.mode != Mode::Tx && telemetry.pa_power_mw > 500 {
            return Some(EmergencyReason::PaOvercurrent);
        }

        None
    }

    pub fn emergency_shutdown(&mut self) {
        self.pin_3v3_enabled.set_low();
        self.pin_pa_enabled.set_low();
        self.mode = Mode::StandBy;
    }

    pub async fn read_power_telemetry(&mut self) -> Result<PowerTelemetry, PowerControlError> {
        let vbus = self
            .ina_vbus
            .read_all()
            .await
            .map_err(|_| PowerControlError::Telemetry)?;
        let pa = self
            .ina_pa
            .read_all()
            .await
            .map_err(|_| PowerControlError::Telemetry)?;
        let rail = self
            .ina_3v3
            .read_all()
            .await
            .map_err(|_| PowerControlError::Telemetry)?;

        Ok(PowerTelemetry {
            vbus_voltage_mv: vbus.bus_voltage_mv,
            vbus_current_ma: vbus.current_ma,
            vbus_power_mw: vbus.power_mw,
            pa_voltage_mv: pa.bus_voltage_mv,
            pa_current_ma: pa.current_ma,
            pa_power_mw: pa.power_mw,
            rail_3v3_voltage_mv: rail.bus_voltage_mv,
            rail_3v3_current_ma: rail.current_ma,
            rail_3v3_power_mw: rail.power_mw,
        })
    }

    pub async fn init(&mut self) -> Result<(), PowerControlError> {
        self.ina_vbus
            .init()
            .await
            .map_err(|_| PowerControlError::Init)?;
        self.ina_pa
            .init()
            .await
            .map_err(|_| PowerControlError::Init)?;
        self.ina_3v3
            .init()
            .await
            .map_err(|_| PowerControlError::Init)?;
        Ok(())
    }


}

#[cfg(target_os = "none")]
mod firmware {
    use super::*;
    use common::PlatformMutex;
    use embassy_executor::SendSpawner;
    use embassy_futures::select::{select4, Either4};
    use embassy_sync::mutex::Mutex;

    impl PowerControl {
        pub(super) fn spawn_workers(
            mutex: &'static Mutex<PlatformMutex, PowerControl>,
            spawner: SendSpawner,
        ) {
            spawner.spawn(power_monitor_task(mutex).unwrap());
        }
    }

    #[druzhba_macros::instrumented(TaskId::PowerMonitor)]
    #[embassy_executor::task]
    async fn power_monitor_task(mutex: &'static Mutex<PlatformMutex, PowerControl>) {
        let mut ticker = Ticker::every(TELEMETRY_PERIOD);
        let mut last_contract = PdContract::default();
        let mut pa_current_req_rcv = PA_CURRENT_REQUEST.receiver().unwrap();
        let mut pa_fast_mode_rcv = PA_FAST_MODE.receiver().unwrap();
        let mut pd_contract_rcv = PD_CONTRACT.receiver().unwrap();

        loop {
            match select4(
                ticker.next(),
                pa_current_req_rcv.changed(),
                pa_fast_mode_rcv.changed(),
                pd_contract_rcv.changed(),
            )
            .await
            {
                Either4::First(_) => {
                    let mut pc = mutex.lock().await;
                    match pc.read_power_telemetry().await {
                        Ok(telemetry) => {
                            pc.update_3v3_rail(telemetry.rail_3v3_voltage_mv).await;
                            if let Some(reason) = pc.check_limits(&telemetry, &last_contract) {
                                pc.emergency_shutdown();
                                EMERGENCY_SHUTDOWN.sender().send(reason);
                                match reason {
                                    EmergencyReason::VbusOvercurrent => {
                                        common::log_error!(mod: "Power", "Emergency: VBUS overcurrent");
                                    }
                                    EmergencyReason::PaOvercurrent => {
                                        common::log_error!(mod: "Power", "Emergency: PA overcurrent outside TX");
                                    }
                                    EmergencyReason::Thermal => {
                                        common::log_error!(mod: "Power", "Emergency: thermal shutdown");
                                    }
                                    EmergencyReason::VswrCritical => {
                                        common::log_error!(mod: "Power", "Emergency: VSWR critical");
                                    }
                                    EmergencyReason::VbusUndervoltage => {
                                        common::log_error!(mod: "Power", "Emergency: VBUS undervoltage");
                                    }
                                }
                            }
                            POWER_TELEMETRY.sender().send(telemetry);
                        }
                        Err(_e) => {
                            common::log_error!(mod: "Power", "telemetry read failed");
                        }
                    }
                }
                Either4::Second(_) => {
                    let mut pc = mutex.lock().await;
                    match pc.read_pa_current_ma().await {
                        Ok(current) => PA_CURRENT_READING.sender().send(current),
                        Err(_e) => {
                            common::log_error!(mod: "Power", "PA current read failed");
                            PA_CURRENT_READING.sender().send(0);
                        }
                    }
                }
                Either4::Third(fast) => {
                    let mut pc = mutex.lock().await;
                    let result = if fast {
                        pc.set_pa_fast_mode().await
                    } else {
                        pc.set_pa_normal_mode().await
                    };
                    if let Err(_e) = result {
                        common::log_error!(mod: "Power", "PA mode set failed");
                    }
                }
                Either4::Fourth(contract) => {
                    last_contract = contract;
                }
            }
        }
    }
}
