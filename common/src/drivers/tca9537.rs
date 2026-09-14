use crate::PlatformMutex;
use embassy_sync::mutex::Mutex;
use embassy_time::Timer;
use embedded_hal_async::i2c::I2c;

const REG_OUTPUT: u8 = 0x01;
const REG_POLARITY: u8 = 0x02;
const REG_CONFIG: u8 = 0x03;

const PORT_MASK: u8 = 0x0F;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pin {
    Pin0 = 0,
    Pin1 = 1,
    Pin2 = 2,
    Pin3 = 3,
}

impl Pin {
    pub fn mask(self) -> u8 {
        1 << (self as u8)
    }
}

pub struct Tca9537<I2C>
where
    I2C: I2c + 'static,
{
    address: u8,
i2c: &'static Mutex<PlatformMutex, I2C>,
}

impl<I2C> Tca9537<I2C>
where
    I2C: I2c + 'static,
{
    pub fn new(address: u8, i2c: &'static Mutex<PlatformMutex, I2C>) -> Self {
        Self { address, i2c }
    }

    pub async fn init(&mut self) -> Result<(), I2C::Error> {
        Timer::after_millis(10).await;
        self.write_register(REG_CONFIG, PORT_MASK).await?;
        self.write_register(REG_POLARITY, 0x00).await?;
        self.write_register(REG_OUTPUT, 0x00).await?;
        Ok(())
    }

    pub async fn write_pin(&mut self, pin: Pin, state: bool) -> Result<(), I2C::Error> {
        let mut value = self.read_register(REG_OUTPUT).await?;
        if state {
            value |= pin.mask();
        } else {
            value &= !pin.mask();
        }
        self.write_register(REG_OUTPUT, value & PORT_MASK).await
    }

    pub async fn set_pin_direction(&mut self, pin: Pin, is_input: bool) -> Result<(), I2C::Error> {
        let mut config = self.read_register(REG_CONFIG).await?;
        if is_input {
            config |= pin.mask();
        } else {
            config &= !pin.mask();
        }
        self.write_register(REG_CONFIG, config & PORT_MASK).await
    }

    async fn write_register(&self, reg: u8, value: u8) -> Result<(), I2C::Error> {
        self.i2c
            .lock()
            .await
            .write(self.address, &[reg, value])
            .await
    }

    async fn read_register(&self, reg: u8) -> Result<u8, I2C::Error> {
        let mut lock = self.i2c.lock().await;
        lock.write(self.address, &[reg]).await?;
        let mut buffer = [0u8; 1];
        lock.read(self.address, &mut buffer).await?;
        Ok(buffer[0] & PORT_MASK)
    }
}
