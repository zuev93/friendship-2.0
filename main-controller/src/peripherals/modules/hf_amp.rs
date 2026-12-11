#[cfg(target_os = "none")]
use crate::runtime_stats::TaskId;
use embassy_time::{Duration, Timer};

use crate::app::cordic_math::{with_cordic, CordicMutex};
#[cfg(target_os = "none")]
use crate::app::events::PA_TEMPERATURES;
use crate::app::events::{HF_AMP_ENABLED, MODE, TX_DRIVE};
use crate::app::types::{Mode, PaTemperatures, TxDrive};
use crate::i2c_map::I2cAddress;
use crate::peripherals::types::{PeripheralsI2C, PeripheralsI2cMutex};
use common::drivers::ads1015::ADS1015;
use common::drivers::mcp4728::{self, ChannelConfig, MCP4728};

/// All channels code 0 with outputs pulled to GND through 1 kOhm (PD=01):
/// bias off and amp-enable (channel D) held low.
const DAC_SAFE_IMAGE: [ChannelConfig; 4] = [ChannelConfig::SAFE; 4];
/// HF amp board supply settle time before its DAC and ADC answer on I2C.
const POWER_UP_DELAY: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, defmt::Format)]
pub enum DacFault {
    Write,
    Read,
    OutputMismatch,
    EepromBusy,
    EepromMismatch,
}

const DAC_FULL_MV: u32 = 3300;
const DAC_CODES: u32 = 4096;
const BIAS_MAX_CODE: u32 = 2500 * DAC_CODES / DAC_FULL_MV;
const HF_AMP_ENABLE_CODE: u16 = 4095;

const NTC_R0: f32 = 10000.0;
const NTC_T0: f32 = 298.15;
const NTC_B: f32 = 3455.0;
const PULL_UP_R: f32 = 10000.0;
const VCC: f32 = 3.3;
const ADC_FSR: f32 = 4.096;
const ADC_MAX: f32 = 2048.0;
const SENSOR_FAULT_C: i16 = 150;

#[derive(Debug, Clone, Copy, defmt::Format)]
pub enum HfAmpError {
    DacWrite,
    DacUnverified,
    AdcRead,
}

impl From<&'static str> for HfAmpError {
    fn from(_: &'static str) -> Self {
        HfAmpError::DacWrite
    }
}

#[druzhba_macros::module(error = HfAmpError)]
pub struct HfAmp {
    dac: MCP4728<PeripheralsI2C>,
    adc: ADS1015<PeripheralsI2C>,
    cordic: &'static CordicMutex,

    #[dep(MODE)]
    mode: Mode,

    #[dep(HF_AMP_ENABLED)]
    amp_enabled: bool,

    #[dep(TX_DRIVE)]
    drive: TxDrive,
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
            cordic,
            mode: Mode::StandBy,
            amp_enabled: false,
            drive: TxDrive::default(),
        }
    }

    /// Warm-up: Ok only after the safe image was read back from the DAC;
    /// otherwise the module fails init and TX is not reachable.
    async fn init(&mut self) -> Result<(), HfAmpError> {
        Timer::after(POWER_UP_DELAY).await;
        let dac = self.warm_up_dac().await;
        match dac {
            Ok(()) => common::log_info!(mod: "HfAmp", "MCP4728 safe image verified"),
            Err(f) => common::log_error!(mod: "HfAmp", "MCP4728 {:?}", f),
        }
        let adc = self.adc.init().await;
        match &adc {
            Ok(()) => common::log_info!(mod: "HfAmp", "ADS1015 0x49 ack"),
            Err(e) => common::log_error!(mod: "HfAmp", "ADS1015 0x49 {:?}", e),
        }
        dac.map_err(|_| HfAmpError::DacUnverified)?;
        adc.map_err(|_| HfAmpError::AdcRead)
    }

    /// Write the safe image, read it back, and repair the EEPROM if it holds
    /// anything else. One pass; a failure fails the module init.
    async fn warm_up_dac(&mut self) -> Result<(), DacFault> {
        self.dac
            .write_outputs(&DAC_SAFE_IMAGE)
            .await
            .map_err(|_| DacFault::Write)?;
        let readback = self.dac.read().await.map_err(|_| DacFault::Read)?;
        if !readback.dac_is(&DAC_SAFE_IMAGE) {
            return Err(DacFault::OutputMismatch);
        }
        if readback.eeprom_is(&DAC_SAFE_IMAGE) {
            return Ok(());
        }
        common::log_info!(mod: "HfAmp", "MCP4728 EEPROM rewritten");
        let readback = self
            .dac
            .write_eeprom(&DAC_SAFE_IMAGE)
            .await
            .map_err(|e| match e {
                mcp4728::Error::I2c(_) => DacFault::Write,
                mcp4728::Error::EepromBusy => DacFault::EepromBusy,
            })?;
        if !readback.dac_is(&DAC_SAFE_IMAGE) || !readback.eeprom_is(&DAC_SAFE_IMAGE) {
            return Err(DacFault::EepromMismatch);
        }
        Ok(())
    }

    /// The only DAC write after warm-up: `TX_DRIVE` bias while `amp_enabled`,
    /// otherwise the safe image (code 0, outputs 1 kOhm to GND). While the amp is
    /// off the DAC already holds the safe image and the HF amp board may be
    /// unpowered, so it writes only when the amp switches off or while it is on.
    async fn update(&mut self, change: HfAmpDepChange) -> Result<(), HfAmpError> {
        let result = if self.amp_enabled {
            let final_code = Self::mv_to_code(self.drive.final_mv);
            let driver_code = Self::mv_to_code(self.drive.driver_mv);
            self.dac
                .fast_write([final_code, driver_code, 0, HF_AMP_ENABLE_CODE])
                .await
                .map_err(|_| ())
        } else if matches!(change, HfAmpDepChange::amp_enabled { from: true, .. }) {
            self.dac.write_outputs(&DAC_SAFE_IMAGE).await.map_err(|_| ())
        } else {
            return Ok(());
        };
        result.map_err(|()| {
            common::log_error!(mod: "HfAmp", "DAC write failed on={}", self.amp_enabled);
            HfAmpError::DacWrite
        })
    }

    fn mv_to_code(mv: u16) -> u16 {
        ((mv as u32 * DAC_CODES) / DAC_FULL_MV).min(BIAS_MAX_CODE) as u16
    }

    /// PA NTC temperatures, or None while the HF amp board is unpowered.
    /// A failed read reports `failed_temperatures`.
    pub async fn read_temperatures(&mut self) -> Option<PaTemperatures> {
        if matches!(
            self.mode,
            Mode::StandBy | Mode::CoolDown | Mode::Booting | Mode::Degraded | Mode::WarmUp(_)
        ) {
            return None;
        }
        match self.read_ntc().await {
            Ok(temps) => Some(temps),
            Err(_) => {
                common::log_error!(mod: "HfAmp", "thermal read error");
                Some(self.failed_temperatures())
            }
        }
    }

    async fn read_ntc(&mut self) -> Result<PaTemperatures, HfAmpError> {
        let driver_raw = self.adc.read_ain0().await.map_err(|_| HfAmpError::AdcRead)?;
        let final_raw = self.adc.read_ain1().await.map_err(|_| HfAmpError::AdcRead)?;        let driver_c = Self::celsius(driver_raw, self.cordic).ok_or(HfAmpError::AdcRead)?;
        let final_c = Self::celsius(final_raw, self.cordic).ok_or(HfAmpError::AdcRead)?;
        Ok(PaTemperatures { driver_c, final_c })
    }

    fn failed_temperatures(&self) -> PaTemperatures {
        let c = if self.amp_enabled { SENSOR_FAULT_C } else { 0 };
        PaTemperatures {
            driver_c: c,
            final_c: c,
        }
    }

    fn celsius(raw: i16, cordic: &'static CordicMutex) -> Option<i16> {
        if raw <= 0 {
            return None;
        }
        let voltage = raw as f32 * ADC_FSR / ADC_MAX;
        if voltage >= VCC {
            return None;
        }
        let r_ntc = PULL_UP_R * voltage / (VCC - voltage);
        if r_ntc <= 0.0 {
            return None;
        }
        let ln_r_ratio = with_cordic(cordic, |c| c.lnf(r_ntc / NTC_R0));
        let t_kelvin = 1.0 / (1.0 / NTC_T0 + ln_r_ratio / NTC_B);
        Some((t_kelvin - 273.15) as i16)
    }
}

#[cfg(target_os = "none")]
mod firmware {
    use super::*;
    use common::PlatformMutex;
    use embassy_executor::SendSpawner;
    use embassy_sync::mutex::Mutex;

    impl HfAmp {
        pub(super) fn spawn_workers(
            mutex: &'static Mutex<PlatformMutex, HfAmp>,
            spawner: SendSpawner,
        ) {
            spawner.spawn(hf_amp_thermal_task(mutex).unwrap());
        }
    }

    // PA NTC sample rate; heatsink temperature moves far slower than 2 Hz.
    const THERMAL_SAMPLE_PERIOD: Duration = Duration::from_millis(500);

    #[druzhba_macros::instrumented(TaskId::HfAmpThermal)]
    #[embassy_executor::task]
    async fn hf_amp_thermal_task(mutex: &'static Mutex<PlatformMutex, HfAmp>) {
        loop {
            Timer::after(THERMAL_SAMPLE_PERIOD).await;
            if let Some(temps) = mutex.lock().await.read_temperatures().await {
                PA_TEMPERATURES.sender().send(temps);
            }
        }
    }
}
