#[cfg(target_os = "none")]
use common::PlatformMutex;
#[cfg(target_os = "none")]
use embassy_stm32::{
    i2c::{mode as i2c_mode, I2c},
    mode::{self},
};
use embassy_sync::mutex::Mutex;

#[cfg(target_os = "none")]
pub type MainBoardI2C = I2c<'static, mode::Async, i2c_mode::Master>;
#[cfg(not(target_os = "none"))]
pub type MainBoardI2C = crate::MockI2C;

#[cfg(target_os = "none")]
pub type MainBoardI2cMutex = &'static Mutex<PlatformMutex, MainBoardI2C>;
#[cfg(not(target_os = "none"))]
pub type MainBoardI2cMutex = &'static Mutex<common::PlatformMutex, MainBoardI2C>;

#[cfg(target_os = "none")]
pub type I2cError = embassy_stm32::i2c::Error;
#[cfg(not(target_os = "none"))]
pub type I2cError = crate::MockI2CError;

/// RSSI value in dBm (decibels relative to 1 milliwatt)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RssiDbm {
    pub dbm: i8,
}

impl RssiDbm {
    pub fn from_adc_raw(raw: i16) -> Self {
        const ADC_MAX: i32 = 1656;
        const DBM_MIN: i32 = -120;
        const DBM_MAX: i32 = -20;
        const DBM_RANGE: i32 = DBM_MAX - DBM_MIN;

        let raw_clamped = raw.max(0) as i32;
        let dbm = DBM_MIN + (raw_clamped * DBM_RANGE / ADC_MAX);

        Self {
            dbm: dbm.clamp(-120, 0) as i8,
        }
    }
}
