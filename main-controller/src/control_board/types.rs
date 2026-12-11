#[cfg(target_os = "none")]
use common::PlatformMutex;
use embassy_sync::mutex::Mutex;

#[cfg(target_os = "none")]
pub type ControlBoardI2C = crate::recovering_i2c::RecoveringI2c;
#[cfg(not(target_os = "none"))]
pub type ControlBoardI2C = crate::MockI2C;

#[cfg(target_os = "none")]
pub type ControlBoardI2cMutex = &'static Mutex<PlatformMutex, ControlBoardI2C>;
#[cfg(not(target_os = "none"))]
pub type ControlBoardI2cMutex = &'static Mutex<common::PlatformMutex, ControlBoardI2C>;

#[cfg(target_os = "none")]
pub type I2cError = embassy_stm32::i2c::Error;
#[cfg(not(target_os = "none"))]
pub type I2cError = crate::MockI2CError;
