#![allow(dead_code)]

#[cfg(target_os = "none")]
use common::PlatformMutex;
use embassy_sync::mutex::Mutex;

#[cfg(target_os = "none")]
pub type PeripheralsI2C = crate::recovering_i2c::RecoveringI2c;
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
