use crate::PlatformMutex;
use embassy_sync::mutex::Mutex;
use embassy_time::Timer;
use embedded_hal_async::i2c::I2c;

const CMD_MULTI_WRITE: u8 = 0x40;
const CMD_SEQUENTIAL_WRITE: u8 = 0x50;
const EEPROM_WRITE_MS: u64 = 50;

#[derive(Clone, Copy, PartialEq)]
pub enum Channel {
    A = 0,
    B = 1,
    C = 2,
    D = 3,
}

pub struct MCP4728<I2C>
where
    I2C: I2c + 'static,
{
    address: u8,
    i2c: &'static Mutex<PlatformMutex, I2C>,
}

impl<I2C> MCP4728<I2C>
where
    I2C: I2c + 'static,
{
    pub fn new(address: u8, i2c: &'static Mutex<PlatformMutex, I2C>) -> Self {
        Self { address, i2c }
    }

    pub async fn fast_write(&self, values: [u16; 4]) -> Result<(), I2C::Error> {
        let mut buf = [0u8; 8];
        for (i, &val) in values.iter().enumerate() {
            let v = val & 0x0FFF;
            buf[i * 2] = (v >> 8) as u8;
            buf[i * 2 + 1] = (v & 0xFF) as u8;
        }
        self.i2c.lock().await.write(self.address, &buf).await
    }

    pub async fn single_write(&self, channel: Channel, value: u16) -> Result<(), I2C::Error> {
        let v = value & 0x0FFF;
        let cmd = CMD_MULTI_WRITE | ((channel as u8) << 1);
        let buf = [cmd, (v >> 8) as u8, (v & 0xFF) as u8];
        self.i2c.lock().await.write(self.address, &buf).await
    }

    pub async fn write_eeprom(&self, values: [u16; 4]) -> Result<(), I2C::Error> {
        let mut buf = [0u8; 9];
        buf[0] = CMD_SEQUENTIAL_WRITE;
        for (i, &val) in values.iter().enumerate() {
            let v = val & 0x0FFF;
            buf[1 + i * 2] = (v >> 8) as u8;
            buf[2 + i * 2] = (v & 0xFF) as u8;
        }
        self.i2c.lock().await.write(self.address, &buf).await?;
        Timer::after_millis(EEPROM_WRITE_MS).await;
        Ok(())
    }
}
