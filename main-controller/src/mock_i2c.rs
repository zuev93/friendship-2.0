#[cfg(not(target_os = "none"))]
pub struct MockI2C;

#[cfg(not(target_os = "none"))]
#[derive(Debug)]
pub enum MockI2CError {
    Bus,
    ArbitrationLoss,
    Nack,
    Timeout,
}

#[cfg(not(target_os = "none"))]
impl defmt::Format for MockI2CError {
    fn format(&self, fmt: defmt::Formatter) {
        match self {
            MockI2CError::Bus => defmt::write!(fmt, "Bus"),
            MockI2CError::ArbitrationLoss => defmt::write!(fmt, "ArbitrationLoss"),
            MockI2CError::Nack => defmt::write!(fmt, "Nack"),
            MockI2CError::Timeout => defmt::write!(fmt, "Timeout"),
        }
    }
}

#[cfg(not(target_os = "none"))]
impl embedded_hal::i2c::Error for MockI2CError {
    fn kind(&self) -> embedded_hal::i2c::ErrorKind {
        match self {
            MockI2CError::Bus => embedded_hal::i2c::ErrorKind::Bus,
            MockI2CError::ArbitrationLoss => embedded_hal::i2c::ErrorKind::ArbitrationLoss,
            MockI2CError::Nack => embedded_hal::i2c::ErrorKind::NoAcknowledge(embedded_hal::i2c::NoAcknowledgeSource::Address),
            MockI2CError::Timeout => embedded_hal::i2c::ErrorKind::Other,
        }
    }
}

#[cfg(not(target_os = "none"))]
impl embedded_hal::i2c::ErrorType for MockI2C {
    type Error = MockI2CError;
}

#[cfg(not(target_os = "none"))]
impl embedded_hal_async::i2c::I2c for MockI2C {
    async fn read(&mut self, _addr: u8, _buf: &mut [u8]) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn write(&mut self, _addr: u8, _buf: &[u8]) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn write_read(&mut self, _addr: u8, _bytes: &[u8], _buf: &mut [u8]) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn transaction(&mut self, _addr: u8, _ops: &mut [embedded_hal_async::i2c::Operation<'_>]) -> Result<(), Self::Error> {
        Ok(())
    }
}
