
use embassy_time::Duration;
use embassy_time::{Instant, Timer};

use crate::app::cordic_math::{with_cordic, CordicMutex};
use crate::app::events::{ALC_CONSTRAINT, COUPLER_METRICS, MODE, MODE_CMD, TX_THERMAL_CONSTRAINT};
use crate::app::tasks::arbiters::mode::ModeCommand;
use crate::app::types::PaTemperatures;
use crate::app::types::{CouplerMetrics, Mode};
use crate::control_board::events::{
    EmergencyReason, PdContract, PowerTelemetry, EMERGENCY_SHUTDOWN, PA_CURRENT_READING,
    PA_CURRENT_REQUEST, PA_FAST_MODE, PD_CONTRACT, POWER_TELEMETRY, RAIL_13V8_READY,
};
use crate::i2c_map::I2cAddress;
use crate::peripherals::types::{PeripheralsI2C, PeripheralsI2cMutex};
use crate::runtime_stats::TaskId;
use common::drivers::ads1015::ADS1015;
use common::drivers::mcp4728::{Channel, MCP4728};

const FINAL_TARGET_IDQ_MA: i32 = 150;
const FINAL_TOLERANCE_MA: i32 = 20;
const DRIVER_TARGET_IDQ_MA: i32 = 100;
const DRIVER_TOLERANCE_MA: i32 = 20;
const CALIBRATION_STALE_MS: u64 = 60_000;
const DAC_COARSE_STEP: u16 = 8;
const DAC_FINE_STEP: u16 = 2;

const THERMAL_DERATING_START_C: i16 = 50;
const THERMAL_AD8367_ZERO_C: i16 = 70;
const THERMAL_EMERGENCY_C: i16 = 80;

const NTC_R0: f32 = 10000.0;
const NTC_T0: f32 = 298.15;
const NTC_B: f32 = 3455.0;
const PULL_UP_R: f32 = 10000.0;
const VCC: f32 = 3.3;
const ADC_FSR: f32 = 4.096;
const ADC_MAX: f32 = 2048.0;

const CALIBRATION_TEMP_DRIFT_C: i16 = 15;

const TX_RELAY_DAC_CODE: u16 = 4095;

const VBUS_UNDERVOLTAGE_MV: u32 = 4500;
const PA_OVERCURRENT_TX_MA: i32 = 4000;
const VSWR_SHUTDOWN: f32 = 4.0;

const RAIL_13V8_TIMEOUT: Duration = Duration::from_millis(500);

struct CalibrationState {
    driver_dac_code: u16,
    final_dac_code: u16,
    calibrated_at: Option<Instant>,
    calibration_temp: i16,
    valid: bool,
}

impl CalibrationState {
    fn new() -> Self {
        Self {
            driver_dac_code: 0,
            final_dac_code: 0,
            calibrated_at: None,
            calibration_temp: 0,
            valid: false,
        }
    }
}

#[derive(Debug, Clone, Copy, defmt::Format)]
pub enum HfAmpError {
    DacWrite,
    AdcRead,
    Calibration,
    RailNotReady,
    IdqVerification,
    VswrCritical,
    VbusUndervoltage,
    PaOvercurrent,
}

impl From<&'static str> for HfAmpError {
    fn from(_: &'static str) -> Self {
        HfAmpError::DacWrite
    }
}

#[druzhba_macros::module(task_id = TaskId::HfAmpControl, error = HfAmpError, skip_spawnable)]
pub struct HfAmp {
    dac: MCP4728<PeripheralsI2C>,
    adc: ADS1015<PeripheralsI2C>,
    cal: CalibrationState,
    budget_cp: i32,
    thermal_cp: i32,
    alc_cp: i32,
    last_contract: PdContract,
    tx_entered: bool,
    tx_faulted: bool,
    cordic: &'static CordicMutex,

    #[dep(MODE)]
    mode: Mode,

    #[dep(POWER_TELEMETRY)]
    power_telemetry: PowerTelemetry,

    #[dep(PD_CONTRACT)]
    pd_contract: PdContract,

    #[dep(TX_THERMAL_CONSTRAINT)]
    thermal_constraint: i32,

    #[dep(ALC_CONSTRAINT)]
    alc_constraint: i32,

    #[dep(COUPLER_METRICS)]
    coupler_metrics: CouplerMetrics,
}

impl HfAmp {
    pub fn new(
        i2c: PeripheralsI2cMutex,
        dac_addr: I2cAddress,
        adc_addr: I2cAddress,
        cordic: &'static CordicMutex,
    ) -> Self {
        Self {
            dac: MCP4728::new(dac_addr.into(), i2c),
            adc: ADS1015::new(adc_addr.into(), i2c),
            mode: Mode::StandBy,
            cal: CalibrationState::new(),
            budget_cp: 10000,
            thermal_cp: 10000,
            alc_cp: 10000,
            last_contract: PdContract::default(),
            tx_entered: false,
            tx_faulted: false,
            cordic,
            power_telemetry: PowerTelemetry::default(),
            pd_contract: PdContract::default(),
            thermal_constraint: 10000,
            alc_constraint: 10000,
            coupler_metrics: CouplerMetrics {
                forward_w: 0.0,
                reflected_w: 0.0,
                vswr: 1.0,
            },
        }
    }

    fn is_off(mode: Mode) -> bool {
        matches!(mode, Mode::Booting | Mode::StandBy)
    }

    async fn init(&mut self) -> Result<(), HfAmpError> {
        common::log_info!(mod: "HfAmp", "I2C probe start");

        let result = async {
            self.adc.init().await.map_err(|_| {
                common::log_error!(mod: "HfAmp", "ADS1015 init failed");
                HfAmpError::AdcRead
            })?;

            let driver_raw = self.adc.read_ain0().await.map_err(|_| {
                common::log_error!(mod: "HfAmp", "ADS1015 AIN0 read failed");
                HfAmpError::AdcRead
            })?;
            let final_raw = self.adc.read_ain1().await.map_err(|_| {
                common::log_error!(mod: "HfAmp", "ADS1015 AIN1 read failed");
                HfAmpError::AdcRead
            })?;

            self.dac.fast_write([0, 0, 0, 0]).await.map_err(|_| {
                common::log_error!(mod: "HfAmp", "MCP4728 write failed");
                HfAmpError::DacWrite
            })?;

            let (driver_c, driver_v, driver_r) =
                Self::raw_to_celsius_detail(driver_raw, self.cordic);
            let (final_c, final_v, final_r) = Self::raw_to_celsius_detail(final_raw, self.cordic);
            common::log_info!(
                mod: "HfAmp",
                "I2C OK DAC+ADC driver={}C ({}mV {}ohm) final={}C ({}mV {}ohm) raw={}/{}",
                driver_c,
                (driver_v * 1000.0) as i32,
                driver_r as i32,
                final_c,
                (final_v * 1000.0) as i32,
                final_r as i32,
                driver_raw,
                final_raw
            );
            Ok(())
        }
        .await;

        Self::signal_ready();
        result
    }

    async fn update(&mut self, change: HfAmpDepChange) -> Result<(), HfAmpError> {
        self.budget_cp = self.power_telemetry.power_budget(&self.pd_contract);
        self.thermal_cp = self.thermal_constraint;
        self.alc_cp = self.alc_constraint;

        if let HfAmpDepChange::mode { from, to } = change {
            if Self::is_off(from) && !Self::is_off(to) {
                self.init().await?;
            }
            if matches!(from, Mode::Tx) && !matches!(to, Mode::Tx) {
                self.tx_entered = false;
                self.tx_faulted = false;
                let _ = self.dac.fast_write([0, 0, 0, 0]).await;
            }
        }

        match self.mode {
            Mode::StandBy | Mode::Booting => {
                self.tx_entered = false;
                self.tx_faulted = false;
                Ok(())
            }
            Mode::WarmUp | Mode::Rx => {
                self.tx_faulted = false;
                Ok(())
            }
            Mode::Tx => self.handle_tx().await,
        }
    }

    async fn abort_tx(&mut self, err: HfAmpError) {
        let _ = self.dac.fast_write([0, 0, 0, 0]).await;
        self.tx_entered = false;
        self.tx_faulted = true;
        self.cal.valid = false;
        common::log_error!(mod: "HfAmp", "TX abort: {:?}", err);
        MODE_CMD.signal(ModeCommand::SetRx);
    }

    async fn handle_tx(&mut self) -> Result<(), HfAmpError> {
        if self.tx_faulted {
            return Ok(());
        }

        if !self.tx_entered {
            match self.enter_tx().await {
                Ok(()) => {
                    self.tx_entered = true;
                    self.last_contract = self.pd_contract;
                    Ok(())
                }
                Err(e) => {
                    self.abort_tx(e).await;
                    Err(e)
                }
            }
        } else {
            match self.check_safety() {
                Ok(()) => {
                    if self.pd_contract != self.last_contract {
                        self.last_contract = self.pd_contract;
                    }
                    self.update_idq().await
                }
                Err(e) => {
                    self.emergency_off().await;
                    match e {
                        HfAmpError::VswrCritical => {
                            EMERGENCY_SHUTDOWN
                                .sender()
                                .send(EmergencyReason::VswrCritical);
                            MODE_CMD.signal(ModeCommand::SetRx);
                        }
                        HfAmpError::VbusUndervoltage => {
                            EMERGENCY_SHUTDOWN
                                .sender()
                                .send(EmergencyReason::VbusUndervoltage);
                            MODE_CMD.signal(ModeCommand::SetRx);
                        }
                        HfAmpError::PaOvercurrent => {
                            EMERGENCY_SHUTDOWN
                                .sender()
                                .send(EmergencyReason::PaOvercurrent);
                            MODE_CMD.signal(ModeCommand::SetRx);
                        }
                        other => {
                            self.abort_tx(other).await;
                        }
                    }
                    Err(e)
                }
            }
        }
    }

    fn check_safety(&self) -> Result<(), HfAmpError> {
        if self.coupler_metrics.vswr >= VSWR_SHUTDOWN {
            return Err(HfAmpError::VswrCritical);
        }

        if self.power_telemetry.vbus_voltage_mv > 0
            && self.power_telemetry.vbus_voltage_mv < VBUS_UNDERVOLTAGE_MV
        {
            return Err(HfAmpError::VbusUndervoltage);
        }

        if self.power_telemetry.pa_current_ma > PA_OVERCURRENT_TX_MA {
            return Err(HfAmpError::PaOvercurrent);
        }

        Ok(())
    }

    pub fn check_safety_during_tx(&self) -> Option<EmergencyReason> {
        if self.coupler_metrics.vswr >= VSWR_SHUTDOWN {
            return Some(EmergencyReason::VswrCritical);
        }

        if self.power_telemetry.vbus_voltage_mv > 0
            && self.power_telemetry.vbus_voltage_mv < VBUS_UNDERVOLTAGE_MV
        {
            return Some(EmergencyReason::VbusUndervoltage);
        }

        if self.power_telemetry.pa_current_ma > PA_OVERCURRENT_TX_MA {
            return Some(EmergencyReason::PaOvercurrent);
        }

        None
    }

    async fn enter_tx(&mut self) -> Result<(), HfAmpError> {
        let mut rail_rcv = RAIL_13V8_READY.receiver().unwrap();
        match embassy_time::with_timeout(RAIL_13V8_TIMEOUT, rail_rcv.changed()).await {
            Ok(true) => {}
            Ok(false) => return Err(HfAmpError::RailNotReady),
            Err(_) => return Err(HfAmpError::RailNotReady),
        }

        self.dac
            .single_write(Channel::D, TX_RELAY_DAC_CODE)
            .await
            .map_err(|_| HfAmpError::DacWrite)?;
        Timer::after_millis(10).await;

        if self.needs_calibration() {
            self.calibrate().await?;
        }

        self.update_idq().await?;

        Timer::after_millis(50).await;

        let mut pa_reading_rcv = PA_CURRENT_READING.receiver().unwrap();
        PA_CURRENT_REQUEST.sender().send(());
        let total_idq = pa_reading_rcv.changed().await;
        if total_idq < 50 || total_idq > 500 {
            self.dac
                .fast_write([0, 0, 0, 0])
                .await
                .map_err(|_| HfAmpError::DacWrite)?;
            self.cal.valid = false;
            return Err(HfAmpError::IdqVerification);
        }

        Ok(())
    }

    fn needs_calibration(&self) -> bool {
        if !self.cal.valid {
            return true;
        }
        match self.cal.calibrated_at {
            None => true,
            Some(t) => t.elapsed().as_millis() > CALIBRATION_STALE_MS,
        }
    }

    async fn calibrate(&mut self) -> Result<(), HfAmpError> {
        self.dac
            .single_write(Channel::A, 0)
            .await
            .map_err(|_| HfAmpError::DacWrite)?;
        self.dac
            .single_write(Channel::B, 0)
            .await
            .map_err(|_| HfAmpError::DacWrite)?;
        self.dac
            .single_write(Channel::C, 0)
            .await
            .map_err(|_| HfAmpError::DacWrite)?;
        Timer::after_millis(10).await;

        PA_FAST_MODE.sender().send(true);
        Timer::after_millis(5).await;

        let final_code = self
            .ramp_calibrate_stage(false, FINAL_TARGET_IDQ_MA, FINAL_TOLERANCE_MA)
            .await?;

        self.dac
            .single_write(Channel::A, 0)
            .await
            .map_err(|_| HfAmpError::DacWrite)?;
        Timer::after_millis(5).await;

        let driver_code = self
            .ramp_calibrate_stage(true, DRIVER_TARGET_IDQ_MA, DRIVER_TOLERANCE_MA)
            .await?;

        self.dac
            .single_write(Channel::B, driver_code)
            .await
            .map_err(|_| HfAmpError::DacWrite)?;
        self.dac
            .single_write(Channel::A, final_code)
            .await
            .map_err(|_| HfAmpError::DacWrite)?;

        PA_FAST_MODE.sender().send(false);

        self.cal.driver_dac_code = driver_code;
        self.cal.final_dac_code = final_code;
        self.cal.calibrated_at = Some(Instant::now());
        self.cal.valid = true;

        if let Ok(raw) = self.adc.read_ain0().await {
            self.cal.calibration_temp = Self::raw_to_celsius_value(raw, self.cordic);
        }

        Ok(())
    }

    async fn ramp_calibrate_stage(
        &mut self,
        is_driver: bool,
        target_ma: i32,
        tolerance_ma: i32,
    ) -> Result<u16, HfAmpError> {
        let mut dac_code: u16 = 0;
        let mut step = DAC_COARSE_STEP;
        let mut overshot = false;
        let channel = if is_driver { Channel::B } else { Channel::A };

        loop {
            dac_code = dac_code.saturating_add(step);
            if dac_code > 4095 {
                self.dac
                    .single_write(channel, 0)
                    .await
                    .map_err(|_| HfAmpError::DacWrite)?;
                return Err(HfAmpError::Calibration);
            }

            self.dac
                .single_write(channel, dac_code)
                .await
                .map_err(|_| HfAmpError::DacWrite)?;

            Timer::after_millis(5).await;

            let mut pa_reading_rcv = PA_CURRENT_READING.receiver().unwrap();
            PA_CURRENT_REQUEST.sender().send(());
            let current = pa_reading_rcv.changed().await;

            let diff = current - target_ma;

            if diff.abs() <= tolerance_ma {
                return Ok(dac_code);
            }

            if diff > 0 {
                if !overshot {
                    overshot = true;
                    dac_code = dac_code.saturating_sub(step);
                    step = DAC_FINE_STEP;
                } else {
                    dac_code = dac_code.saturating_sub(step);
                    return Ok(dac_code);
                }
            }
        }
    }

    fn idq_scale(&self) -> u16 {
        let constraint = self.budget_cp.min(self.thermal_cp).min(self.alc_cp);
        if constraint >= 0 {
            10000
        } else {
            (10000 + constraint).max(0) as u16
        }
    }

    async fn update_idq(&mut self) -> Result<(), HfAmpError> {
        if self.mode != Mode::Tx {
            return Ok(());
        }

        let scale = self.idq_scale().min(10000) as u32;
        let driver_bias = (scale * self.cal.driver_dac_code as u32 / 10000) as u16;
        let final_bias = (scale * self.cal.final_dac_code as u32 / 10000) as u16;

        self.dac
            .single_write(Channel::B, driver_bias)
            .await
            .map_err(|_| HfAmpError::DacWrite)?;
        self.dac
            .single_write(Channel::A, final_bias)
            .await
            .map_err(|_| HfAmpError::DacWrite)?;

        Ok(())
    }

    pub async fn read_temperatures(&mut self) -> Result<PaTemperatures, HfAmpError> {
        let driver_raw = self
            .adc
            .read_ain0()
            .await
            .map_err(|_| HfAmpError::AdcRead)?;
        let final_raw = self
            .adc
            .read_ain1()
            .await
            .map_err(|_| HfAmpError::AdcRead)?;

        let driver_c = Self::raw_to_celsius_value(driver_raw, self.cordic);
        let final_c = Self::raw_to_celsius_value(final_raw, self.cordic);

        let worst_c = driver_c.max(final_c);
        if self.cal.valid && self.cal.calibration_temp != 0 {
            let drift = (worst_c - self.cal.calibration_temp).abs();
            if drift > CALIBRATION_TEMP_DRIFT_C {
                self.cal.valid = false;
            }
        }

        Ok(PaTemperatures { driver_c, final_c })
    }

    pub async fn emergency_off(&mut self) {
        let _ = self.dac.fast_write([0, 0, 0, 0]).await;
        self.cal.valid = false;
        self.tx_entered = false;
        self.tx_faulted = true;
    }

    fn raw_to_celsius_detail(raw: i16, cordic: &'static CordicMutex) -> (i16, f32, f32) {
        if raw <= 0 {
            return (150, 0.0, 0.0);
        }
        let voltage = raw as f32 * ADC_FSR / ADC_MAX;
        if voltage >= VCC {
            return (150, voltage, 0.0);
        }
        let r_ntc = PULL_UP_R * voltage / (VCC - voltage);
        if r_ntc <= 0.0 {
            return (150, voltage, r_ntc);
        }
        let ln_r_ratio = with_cordic(cordic, |c| c.lnf(r_ntc / NTC_R0));
        let t_kelvin = 1.0 / (1.0 / NTC_T0 + ln_r_ratio / NTC_B);
        ((t_kelvin - 273.15) as i16, voltage, r_ntc)
    }

    fn raw_to_celsius_value(raw: i16, cordic: &'static CordicMutex) -> i16 {
        Self::raw_to_celsius_detail(raw, cordic).0
    }

    pub fn is_thermal_emergency(temps: &PaTemperatures) -> bool {
        temps.driver_c >= THERMAL_EMERGENCY_C || temps.final_c >= THERMAL_EMERGENCY_C
    }

    pub fn compute_thermal_constraint(temps: &PaTemperatures) -> i32 {
        let worst = temps.driver_c.max(temps.final_c);
        if worst >= THERMAL_EMERGENCY_C {
            -10000
        } else if worst >= THERMAL_AD8367_ZERO_C {
            let range = (THERMAL_EMERGENCY_C - THERMAL_AD8367_ZERO_C) as i32;
            let above = (worst - THERMAL_AD8367_ZERO_C) as i32;
            -(above * 10000 / range)
        } else if worst > THERMAL_DERATING_START_C {
            let range = (THERMAL_AD8367_ZERO_C - THERMAL_DERATING_START_C) as i32;
            let above = (worst - THERMAL_DERATING_START_C) as i32;
            (range - above) * 10000 / range
        } else {
            10000
        }
    }
}

#[cfg(target_os = "none")]
mod firmware {
    use super::*;
    use crate::app::events::PA_TEMPERATURES;
    use common::module::Spawnable;
    use common::PlatformMutex;
    use embassy_executor::SendSpawner;
    use embassy_sync::mutex::Mutex;
    use static_cell::StaticCell;

    impl Spawnable for HfAmp {
        fn spawn_tasks(self, spawner: SendSpawner) {
            static HF_AMP: StaticCell<Mutex<PlatformMutex, HfAmp>> = StaticCell::new();
            let mutex = HF_AMP.init(Mutex::new(self));
            Self::spawn_primary_task(mutex, spawner);
            spawner.spawn(hf_amp_thermal_task(mutex).unwrap());
            spawner.spawn(hf_amp_emergency_task(mutex).unwrap());
        }
    }

    const THERMAL_SAMPLE_PERIOD: Duration = Duration::from_millis(500);

    #[druzhba_macros::instrumented(TaskId::HfAmpThermal)]
    #[embassy_executor::task]
    async fn hf_amp_thermal_task(mutex: &'static Mutex<PlatformMutex, HfAmp>) {
        loop {
            Timer::after(THERMAL_SAMPLE_PERIOD).await;
            let mut hf = mutex.lock().await;
            if hf.mode == Mode::StandBy || hf.mode == Mode::Booting {
                continue;
            }
            match hf.read_temperatures().await {
                Ok(temps) => {
                    if HfAmp::is_thermal_emergency(&temps) {
                        EMERGENCY_SHUTDOWN.sender().send(EmergencyReason::Thermal);
                    }
                    TX_THERMAL_CONSTRAINT
                        .sender()
                        .send(HfAmp::compute_thermal_constraint(&temps));
                    PA_TEMPERATURES.sender().send(temps);
                }
                Err(_e) => common::log_error!(mod: "HfAmp", "thermal read error"),
            }

            if hf.mode == Mode::Tx {
                if let Some(reason) = hf.check_safety_during_tx() {
                    EMERGENCY_SHUTDOWN.sender().send(reason);
                }
            }
        }
    }

    #[druzhba_macros::instrumented(TaskId::HfAmpControl)]
    #[embassy_executor::task]
    async fn hf_amp_emergency_task(mutex: &'static Mutex<PlatformMutex, HfAmp>) {
        let mut emergency_rcv = EMERGENCY_SHUTDOWN.receiver().unwrap();
        loop {
            let reason = emergency_rcv.changed().await;
            mutex.lock().await.emergency_off().await;
            match reason {
                EmergencyReason::VbusOvercurrent => {
                    common::log_error!(mod: "HfAmp", "emergency off - VBUS overcurrent");
                }
                EmergencyReason::PaOvercurrent => {
                    common::log_error!(mod: "HfAmp", "emergency off - PA overcurrent");
                }
                EmergencyReason::Thermal => {
                    common::log_error!(mod: "HfAmp", "emergency off - thermal");
                }
                EmergencyReason::VswrCritical => {
                    common::log_error!(mod: "HfAmp", "emergency off - VSWR critical");
                }
                EmergencyReason::VbusUndervoltage => {
                    common::log_error!(mod: "HfAmp", "emergency off - VBUS undervoltage");
                }
            }
            MODE_CMD.signal(ModeCommand::SetRx);
        }
    }
}
