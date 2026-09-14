use embassy_time::Timer;
use embedded_hal_async::i2c::I2c;

const WM8940_I2C_ADDR: u8 = 0x1A;

const VOLUME_UPDATE_FLAG: u16 = 0x100;

const POWER1_ANALOG: u16 = 0x009D;
const POWER2_ADC_MIC: u16 = 0x0015;
const POWER3_DAC_SPK: u16 = 0x0065;
const IFACE_I2S_16BIT_LOUTR: u16 = 0x0210;
const CLOCK_SLAVE_MCLK: u16 = 0x0000;
const INPUTCTL_MICP_MICN: u16 = 0x0003;
const PGAGAIN_0DB_UNMUTE: u16 = 0x0010;
const SPKMIX_PCM: u16 = 0x0001;
const SPKVOL_MAX_UNMUTE: u16 = 0x003F;
const DAC_UNMUTE: u16 = 0x0000;
const OUTPUTCTL_DEFAULT: u16 = 0x0002;

#[repr(u8)]
pub enum Register {
    SoftwareReset = 0x00,
    Power1 = 0x01,
    Power2 = 0x02,
    Power3 = 0x03,
    Iface = 0x04,
    Clock = 0x06,
    Dac = 0x0A,
    DacVolume = 0x0B,
    AdcVolume = 0x0F,
    InputCtl = 0x2C,
    PgaGain = 0x2D,
    AdcBoost = 0x2F,
    OutputCtl = 0x31,
    SpkMix = 0x32,
    SpkVol = 0x36,
}

pub struct Wm8940Config {
    pub dac_volume: u8,
    pub adc_volume: u8,
    pub pga_vol: u8,
    pub pga_boost: bool,
}

pub struct Wm8940<I2C> {
    i2c: I2C,
}

impl<I2C> Wm8940<I2C>
where
    I2C: I2c,
{
    pub fn new(i2c: I2C) -> Self {
        Self { i2c }
    }

    pub async fn write_register(&mut self, reg: Register, value: u16) -> Result<(), I2C::Error> {
        let data = [reg as u8, (value >> 8) as u8, value as u8];
        self.i2c.write(WM8940_I2C_ADDR, &data).await
    }

    pub async fn read_register(&mut self, reg: Register) -> Result<u16, I2C::Error> {
        let mut buf = [0u8; 2];
        self.i2c
            .write_read(WM8940_I2C_ADDR, &[reg as u8], &mut buf)
            .await?;
        Ok(u16::from_be_bytes(buf))
    }

    pub async fn reset(&mut self) -> Result<(), I2C::Error> {
        self.write_register(Register::SoftwareReset, 0).await
    }

    pub async fn set_volume(&mut self, reg: Register, value: u8) -> Result<(), I2C::Error> {
        self.write_register(reg, value as u16 | VOLUME_UPDATE_FLAG)
            .await
    }

    pub async fn set_pga(&mut self, vol_0_63: u8, boost_20db: bool) -> Result<(), I2C::Error> {
        let vol = (vol_0_63 & 0x3F) as u16;
        self.write_register(Register::PgaGain, vol).await?;
        let boost = if boost_20db { 0x0100 } else { 0x0000 };
        self.write_register(Register::AdcBoost, boost).await
    }

    pub async fn apply_config(&mut self, cfg: &Wm8940Config) -> Result<(), I2C::Error> {
        self.set_pga(cfg.pga_vol, cfg.pga_boost).await?;
        self.set_volume(Register::DacVolume, cfg.dac_volume).await?;
        self.set_volume(Register::AdcVolume, cfg.adc_volume).await
    }

    pub async fn init(&mut self) -> Result<(), I2C::Error> {
        Timer::after_millis(20).await;
        self.reset().await?;

        self.write_register(Register::Clock, CLOCK_SLAVE_MCLK).await?;
        self.write_register(Register::Iface, IFACE_I2S_16BIT_LOUTR)
            .await?;

        self.write_register(Register::Power1, POWER1_ANALOG).await?;
        Timer::after_millis(50).await;

        self.write_register(Register::InputCtl, INPUTCTL_MICP_MICN)
            .await?;
        self.write_register(Register::PgaGain, PGAGAIN_0DB_UNMUTE)
            .await?;
        self.write_register(Register::AdcBoost, 0x0000).await?;

        self.write_register(Register::SpkMix, SPKMIX_PCM).await?;
        self.write_register(Register::OutputCtl, OUTPUTCTL_DEFAULT)
            .await?;
        self.write_register(Register::Dac, DAC_UNMUTE).await?;
        self.write_register(Register::SpkVol, SPKVOL_MAX_UNMUTE | VOLUME_UPDATE_FLAG)
            .await?;

        self.write_register(Register::Power2, POWER2_ADC_MIC).await?;
        self.write_register(Register::Power3, POWER3_DAC_SPK).await?;

        self.set_volume(Register::DacVolume, 0).await?;
        self.set_volume(Register::AdcVolume, 0).await?;
        Ok(())
    }

    pub async fn power_down(&mut self) -> Result<(), I2C::Error> {
        self.write_register(Register::Power1, 0).await?;
        self.write_register(Register::Power2, 0).await?;
        self.write_register(Register::Power3, 0).await
    }
}
