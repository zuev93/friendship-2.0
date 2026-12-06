use crate::PlatformMutex;
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Instant, Timer};
use crate::drivers::i2c_bus::{I2cBusError, I2cBusLock};
use embedded_hal_async::i2c::I2c;

const CMD_MULTI_WRITE: u8 = 0x40;
const CMD_SEQUENTIAL_WRITE: u8 = 0x50;
/// Datasheet (DS22187E, table 1-1): EEPROM write cycle is 25 ms typical,
/// 50 ms max. The RDY/BSY poll is bounded with margin over that maximum.
const EEPROM_WRITE_TIMEOUT: Duration = Duration::from_millis(100);
/// Poll cadence for RDY/BSY; each poll is a 24-byte bus read (~0.6 ms at 400 kHz).
const EEPROM_POLL_INTERVAL: Duration = Duration::from_millis(2);
/// Read-back length: per channel 3 bytes DAC register + 3 bytes EEPROM.
pub const READ_LEN: usize = 24;

#[derive(Clone, Copy, PartialEq)]
pub enum Channel {
    A = 0,
    B = 1,
    C = 2,
    D = 3,
}

/// Power-down select (PD1:PD0).
#[derive(Clone, Copy, PartialEq, Eq, Debug, defmt::Format)]
pub enum PowerDown {
    Normal = 0,
    Gnd1k = 1,
    Gnd100k = 2,
    Gnd500k = 3,
}

/// One channel's configuration as held in the DAC input register or EEPROM.
#[derive(Clone, Copy, PartialEq, Eq, Debug, defmt::Format)]
pub struct ChannelConfig {
    /// true = internal 2.048 V reference, false = VDD.
    pub vref_internal: bool,
    pub pd: PowerDown,
    /// true = gain x2 (internal reference only).
    pub gain_x2: bool,
    pub code: u16,
}

impl ChannelConfig {
    /// Code 0, VDD reference, gain x1, output pulled to GND through 1 kOhm.
    pub const SAFE: Self = Self {
        vref_internal: false,
        pd: PowerDown::Gnd1k,
        gain_x2: false,
        code: 0,
    };

    /// Register word as on the wire: VREF PD1 PD0 Gx D11..D0.
    pub fn word(self) -> u16 {
        u16::from_be_bytes(self.encode())
    }

    fn encode(self) -> [u8; 2] {
        let code = self.code & 0x0FFF;
        [
            ((self.vref_internal as u8) << 7)
                | ((self.pd as u8) << 5)
                | ((self.gain_x2 as u8) << 4)
                | (code >> 8) as u8,
            code as u8,
        ]
    }

    fn decode(hi: u8, lo: u8) -> Self {
        let pd = match (hi >> 5) & 0x03 {
            0 => PowerDown::Normal,
            1 => PowerDown::Gnd1k,
            2 => PowerDown::Gnd100k,
            _ => PowerDown::Gnd500k,
        };
        Self {
            vref_internal: hi & 0x80 != 0,
            pd,
            gain_x2: hi & 0x10 != 0,
            code: (((hi & 0x0F) as u16) << 8) | lo as u16,
        }
    }
}

/// Full device read-back (datasheet figure 5-15).
#[derive(Clone, Copy, PartialEq, Eq, Debug, defmt::Format)]
pub struct Readback {
    pub dac: [ChannelConfig; 4],
    pub eeprom: [ChannelConfig; 4],
    /// RDY/BSY: false while an EEPROM write cycle is in progress.
    pub ready: bool,
    /// Every channel header carried its own channel id (frame sanity).
    pub frame_ok: bool,
    /// The bytes as read, for diagnostics.
    pub raw: [u8; READ_LEN],
}

impl Readback {
    fn parse(buf: &[u8; READ_LEN]) -> Self {
        let mut dac = [ChannelConfig::SAFE; 4];
        let mut eeprom = [ChannelConfig::SAFE; 4];
        let mut ready = true;
        let mut frame_ok = true;
        for ch in 0..4 {
            let d = &buf[ch * 6..ch * 6 + 3];
            let e = &buf[ch * 6 + 3..ch * 6 + 6];
            for hdr in [d[0], e[0]] {
                if (hdr >> 4) & 0x03 != ch as u8 {
                    frame_ok = false;
                }
                if hdr & 0x80 == 0 {
                    ready = false;
                }
            }
            dac[ch] = ChannelConfig::decode(d[1], d[2]);
            eeprom[ch] = ChannelConfig::decode(e[1], e[2]);
        }
        Self {
            dac,
            eeprom,
            ready,
            frame_ok,
            raw: *buf,
        }
    }

    pub fn dac_is(&self, image: &[ChannelConfig; 4]) -> bool {
        self.frame_ok && self.dac == *image
    }

    pub fn eeprom_is(&self, image: &[ChannelConfig; 4]) -> bool {
        self.frame_ok && self.eeprom == *image
    }
}

#[derive(Debug)]
pub enum Error<E> {
    I2c(E),
    /// RDY/BSY did not return within the bound after an EEPROM write.
    EepromBusy,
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

    pub async fn fast_write(&self, values: [u16; 4]) -> Result<(), I2cBusError<I2C::Error>> {
        let mut buf = [0u8; 8];
        for (i, &val) in values.iter().enumerate() {
            let v = val & 0x0FFF;
            buf[i * 2] = (v >> 8) as u8;
            buf[i * 2 + 1] = (v & 0xFF) as u8;
        }
        self.i2c.lock_bus().await?.write(self.address, &buf).await.map_err(I2cBusError::Bus)
    }

    pub async fn single_write(&self, channel: Channel, value: u16) -> Result<(), I2cBusError<I2C::Error>> {
        let v = value & 0x0FFF;
        let cmd = CMD_MULTI_WRITE | ((channel as u8) << 1);
        let buf = [cmd, (v >> 8) as u8, (v & 0xFF) as u8];
        self.i2c.lock_bus().await?.write(self.address, &buf).await.map_err(I2cBusError::Bus)
    }

    /// Multi-write all four input registers (outputs update, UDAC=0); EEPROM untouched.
    pub async fn write_outputs(&self, image: &[ChannelConfig; 4]) -> Result<(), I2cBusError<I2C::Error>> {
        let mut buf = [0u8; 12];
        for (ch, cfg) in image.iter().enumerate() {
            let [hi, lo] = cfg.encode();
            buf[ch * 3] = CMD_MULTI_WRITE | ((ch as u8) << 1);
            buf[ch * 3 + 1] = hi;
            buf[ch * 3 + 2] = lo;
        }
        self.i2c.lock_bus().await?.write(self.address, &buf).await.map_err(I2cBusError::Bus)
    }

    pub async fn read(&self) -> Result<Readback, I2cBusError<I2C::Error>> {
        let mut buf = [0u8; READ_LEN];
        self.i2c.lock_bus().await?.read(self.address, &mut buf).await.map_err(I2cBusError::Bus)?;
        Ok(Readback::parse(&buf))
    }

    /// Sequential write A..D into input registers and EEPROM, then wait for
    /// RDY/BSY instead of a fixed sleep. Returns the post-write read-back.
    pub async fn write_eeprom(
        &self,
        image: &[ChannelConfig; 4],
    ) -> Result<Readback, Error<I2cBusError<I2C::Error>>> {
        let mut buf = [0u8; 9];
        buf[0] = CMD_SEQUENTIAL_WRITE;
        for (ch, cfg) in image.iter().enumerate() {
            let [hi, lo] = cfg.encode();
            buf[1 + ch * 2] = hi;
            buf[2 + ch * 2] = lo;
        }
        self.i2c
            .lock_bus()
            .await
            .map_err(Error::I2c)?
            .write(self.address, &buf)
            .await
            .map_err(|e| Error::I2c(I2cBusError::Bus(e)))?;
        let deadline = Instant::now() + EEPROM_WRITE_TIMEOUT;
        loop {
            // A NACK during the write cycle is tolerated until the deadline.
            if let Ok(rb) = self.read().await {
                if rb.ready {
                    return Ok(rb);
                }
            }
            if Instant::now() >= deadline {
                return Err(Error::EepromBusy);
            }
            Timer::after(EEPROM_POLL_INTERVAL).await;
        }
    }
}
