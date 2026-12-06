use crate::PlatformMutex;
use core::future::Future;
use embassy_sync::mutex::{Mutex, MutexGuard};
use embassy_time::{with_timeout, Duration};
use embedded_hal_async::i2c::I2c;

pub const BUS_LOCK_TIMEOUT: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq, defmt::Format)]
pub enum I2cBusError<E> {
    Bus(E),
    LockTimeout,
}

pub trait I2cBusLock<I2C: I2c + 'static> {
    fn lock_bus(
        &self,
    ) -> impl Future<Output = Result<MutexGuard<'_, PlatformMutex, I2C>, I2cBusError<I2C::Error>>>;
}

impl<I2C: I2c + 'static> I2cBusLock<I2C> for Mutex<PlatformMutex, I2C> {
    async fn lock_bus(&self) -> Result<MutexGuard<'_, PlatformMutex, I2C>, I2cBusError<I2C::Error>> {
        with_timeout(BUS_LOCK_TIMEOUT, self.lock())
            .await
            .map_err(|_| I2cBusError::LockTimeout)
    }
}
