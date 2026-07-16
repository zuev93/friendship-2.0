#![allow(dead_code)]

#[cfg(target_os = "none")]
use common::PlatformMutex;
#[cfg(target_os = "none")]
use embassy_stm32::{
    i2c::{mode as i2c_mode, I2c},
    mode,
};
use embassy_sync::mutex::Mutex;

#[cfg(target_os = "none")]
pub type PeripheralsI2C = I2c<'static, mode::Async, i2c_mode::Master>;
#[cfg(not(target_os = "none"))]
pub type PeripheralsI2C = crate::MockI2C;

#[cfg(target_os = "none")]
pub type PeripheralsI2cMutex = &'static Mutex<PlatformMutex, PeripheralsI2C>;
#[cfg(not(target_os = "none"))]
pub type PeripheralsI2cMutex = &'static Mutex<common::PlatformMutex, PeripheralsI2C>;

#[cfg(target_os = "none")]
pub type I2cError = embassy_stm32::i2c::Error;
#[cfg(not(target_os = "none"))]
pub type I2cError = crate::MockI2CError;
