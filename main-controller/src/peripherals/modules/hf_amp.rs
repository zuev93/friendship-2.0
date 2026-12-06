#[cfg(target_os = "none")]
use crate::runtime_stats::TaskId;
#[cfg(target_os = "none")]
use embassy_time::Duration;
#[cfg(target_os = "none")]
use embassy_time::Timer;

use crate::app::cordic_math::{with_cordic, CordicMutex};
use crate::app::events::{HF_AMP_ENABLED, MODE, TX_DRIVE};
#[cfg(target_os = "none")]
use crate::app::events::PA_TEMPERATURES;
use crate::app::types::{Mode, PaTemperatures, TxDrive};
use crate::i2c_map::I2cAddress;
use crate::peripherals::types::{PeripheralsI2C, PeripheralsI2cMutex};
use common::drivers::ads1015::ADS1015;
use common::drivers::mcp4728::{ChannelConfig, PowerDown, MCP4728};

/// Power-on image stored in the DAC EEPROM: code 0, VDD reference, gain x1,
/// outputs enabled (same bytes the driver wrote before ChannelConfig existed).
const EEPROM_IMAGE: ChannelConfig = ChannelConfig {
    vref_internal: false,
    pd: PowerDown::Normal,
    gain_x2: false,
    code: 0,
};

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
    dac_on: bool,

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
            dac_on: false,
            mode: Mode::StandBy,
            amp_enabled: false,
            drive: TxDrive::default(),
        }
    }

    async fn init(&mut self) -> Result<(), HfAmpError> {
        match self.adc.init().await {
            Ok(()) => common::log_info!(mod: "HfAmp", "ADS1015 0x49 ack"),
            Err(e) => {
                common::log_error!(mod: "HfAmp", "ADS1015 0x49 {:?}", e);
                return Err(HfAmpError::AdcRead);
            }
        }
        match self.dac.write_eeprom(&[EEPROM_IMAGE; 4]).await {
            Ok(_) => common::log_info!(mod: "HfAmp", "MCP4728 0x60 ack"),
            Err(e) => {
                common::log_error!(mod: "HfAmp", "MCP4728 0x60 {:?}", e);
                return Err(HfAmpError::DacWrite);
            }
        }
        Ok(())
    }

    async fn update(&mut self, _change: HfAmpDepChange) -> Result<(), HfAmpError> {
        let want = self.mode == Mode::Tx && self.amp_enabled;
        if !want {
            if self.dac_on {
                self.dac_on = false;
                return self.zero_dac().await;
            }
            return Ok(());
        }
        self.dac_on = true;
        self.apply_amp().await
    }

    fn mv_to_code(mv: u16) -> u16 {
        ((mv as u32 * DAC_CODES) / DAC_FULL_MV).min(BIAS_MAX_CODE) as u16
    }

    async fn apply_amp(&mut self) -> Result<(), HfAmpError> {
        let final_code = Self::mv_to_code(self.drive.final_mv);
        let driver_code = Self::mv_to_code(self.drive.driver_mv);
        self.dac
            .fast_write([final_code, driver_code, 0, HF_AMP_ENABLE_CODE])
            .await
            .map_err(|_| HfAmpError::DacWrite)
    }

    async fn zero_dac(&mut self) -> Result<(), HfAmpError> {
        self.dac
            .fast_write([0, 0, 0, 0])
            .await
            .map_err(|_| HfAmpError::DacWrite)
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
        let driver_c = Self::celsius(driver_raw, self.cordic).ok_or(HfAmpError::AdcRead)?;
        let final_c = Self::celsius(final_raw, self.cordic).ok_or(HfAmpError::AdcRead)?;
        Ok(PaTemperatures { driver_c, final_c })
    }

    pub fn failed_temperatures(&self) -> PaTemperatures {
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

    const THERMAL_SAMPLE_PERIOD: Duration = Duration::from_millis(500);

    #[druzhba_macros::instrumented(TaskId::HfAmpThermal)]
    #[embassy_executor::task]
    async fn hf_amp_thermal_task(mutex: &'static Mutex<PlatformMutex, HfAmp>) {
        loop {
            Timer::after(THERMAL_SAMPLE_PERIOD).await;
            let mut hf = mutex.lock().await;
            if matches!(
                hf.mode,
                Mode::StandBy | Mode::CoolDown | Mode::Booting | Mode::Degraded
            ) {
                continue;
            }
            match hf.read_temperatures().await {
                Ok(temps) => {
                    PA_TEMPERATURES.sender().send(temps);
                }
                Err(_) => {
                    common::log_error!(mod: "HfAmp", "thermal read error");
                    PA_TEMPERATURES.sender().send(hf.failed_temperatures());
                }
            }
        }
    }
}
