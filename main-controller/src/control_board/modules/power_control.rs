use embassy_stm32::gpio::{Level, Output, Pin, Speed};
use embassy_stm32::Peri;
use embassy_time::{Duration, Ticker};
use core::sync::atomic::{AtomicU8, Ordering};

use crate::{
    app::events::{HF_AMP_ENABLED, MODE, POWER_READY},
    app::types::Mode,
    control_board::{
        events::{
            EmergencyReason, PdContract, PowerTelemetry, PA_EMERGENCY, PD_CONTRACT,
            POWER_EMERGENCY, POWER_TELEMETRY, RAIL_3V3_ENABLED, RAIL_3V3_MAX_MA,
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
const RAIL_3V3_MAX_CURRENT_MA: u32 = 3000;

/// Port*16+pin of the two rail enables, recorded by `new` for `panic_power_off`;
/// `NO_PIN` until then.
const NO_PIN: u8 = u8::MAX;
static PANIC_OFF_PINS: [AtomicU8; 2] = [AtomicU8::new(NO_PIN), AtomicU8::new(NO_PIN)];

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

    #[dep(MODE)]
    mode: Mode,

    /// PA (13V8) rail; decided by RfPowerManager.
    #[dep(HF_AMP_ENABLED)]
    amp_enabled: bool,

    /// Switched 3V3; decided by the rail_3v3 arbiter.
    #[dep(RAIL_3V3_ENABLED)]
    rail_3v3_enabled: bool,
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
        for (slot, pin) in PANIC_OFF_PINS
            .iter()
            .zip([pin_pa_enabled.port() * 16 + pin_pa_enabled.pin(), pin_3v3_enabled.port() * 16 + pin_3v3_enabled.pin()])
        {
            slot.store(pin, Ordering::Relaxed);
        }
        Self {
            pin_pa_enabled: Output::new(pin_pa_enabled, Level::Low, Speed::Medium),
            pin_3v3_enabled: Output::new(pin_3v3_enabled, Level::Low, Speed::Medium),
            mode: Mode::Booting,
            amp_enabled: false,
            rail_3v3_enabled: false,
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
        if let PowerControlDepChange::mode { to: Mode::Booting, .. } = change {
            if let Err(e) = self.init().await {
                common::log_error!(mod: "Power", "boot init failed");
                common::log_bsod!(mod: "Power", BsodError::PowerInitFailed);
                return Err(e);
            }
            POWER_READY.signal(());
        }
        self.update_outputs();
        Ok(())
    }

    /// The only method that drives the power pins: they follow the arbiters' flags.
    fn update_outputs(&mut self) {
        self.pin_pa_enabled.set_level(Level::from(self.amp_enabled));
        self.pin_3v3_enabled.set_level(Level::from(self.rail_3v3_enabled));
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

        if telemetry.rail_3v3_current_ma > RAIL_3V3_MAX_MA {
            return Some(EmergencyReason::Rail3v3Overcurrent);
        }

        if telemetry.pa_current_ma > 2500 {
            return Some(EmergencyReason::PaOvercurrent);
        }

        if self.mode != Mode::Tx && telemetry.pa_power_mw > 500 {
            return Some(EmergencyReason::PaLeak);
        }

        None
    }

    /// Panic/fault path: drive the PA rail and switched 3V3 enables low through
    /// their GPIO registers (`self` is out of reach there). Nothing else.
    #[cfg(target_os = "none")]
    pub fn panic_power_off() {
        use embassy_stm32::gpio::AnyPin;
        for slot in &PANIC_OFF_PINS {
            let pin_port = slot.load(Ordering::Relaxed);
            if pin_port == NO_PIN {
                continue;
            }
            // SAFETY: only writes BSRR of a pin `new` configured as a push-pull output.
            let pin = unsafe { AnyPin::steal(pin_port) };
            pin.block().bsrr().write(|w| w.set_br(pin.pin() as usize, true));
        }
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
    use embassy_futures::select::{select, Either};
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
        let mut pd_contract_rcv = PD_CONTRACT.receiver().unwrap();

        loop {
            match select(ticker.next(), pd_contract_rcv.changed()).await {
                Either::First(_) => {
                    let mut pc = mutex.lock().await;
                    match pc.read_power_telemetry().await {
                        Ok(telemetry) => {
                            if let Some(reason) = pc.check_limits(&telemetry, &last_contract) {
                                match reason {
                                    EmergencyReason::VbusOvercurrent
                                    | EmergencyReason::VbusUndervoltage
                                    | EmergencyReason::Rail3v3Overcurrent
                                    | EmergencyReason::PaLeak => POWER_EMERGENCY.signal(reason),
                                    EmergencyReason::PaOvercurrent
                                    | EmergencyReason::Thermal
                                    | EmergencyReason::VswrCritical => PA_EMERGENCY.signal(reason),
                                }
                            }
                            POWER_TELEMETRY.sender().send(telemetry);
                        }
                        Err(_e) => {
                            common::log_error!(mod: "Power", "telemetry read failed");
                        }
                    }
                }
                Either::Second(contract) => {
                    last_contract = contract;
                }
            }
        }
    }
}
