use druzhba_common::drivers::wm8940::Wm8940;
use embassy_stm32::{
    i2c::{self, I2c, Master},
    mode,
    peripherals::*,
    Peri,
};

use crate::hardware::Irqs;

pub struct MicCodec {
    codec: Wm8940<I2c<'static, mode::Async, Master>>,
}

impl MicCodec {
    pub fn new(
        i2c1: Peri<'static, I2C1>,
        scl: Peri<'static, PB6>,
        sda: Peri<'static, PB7>,
        i2c_tx_dma: Peri<'static, GPDMA1_CH0>,
        i2c_rx_dma: Peri<'static, GPDMA1_CH1>,
    ) -> Self {
        let mut i2c_config = i2c::Config::default();
        i2c_config.sda_pullup = true;
        i2c_config.scl_pullup = true;

        let i2c = I2c::new(i2c1, scl, sda, i2c_tx_dma, i2c_rx_dma, Irqs, i2c_config);

        Self {
            codec: Wm8940::new(i2c),
        }
    }

    pub async fn power_up(&mut self) -> Result<(), embassy_stm32::i2c::Error> {
        druzhba_common::log_info!(mod: "XXXX", "power_up");
        self.codec.init().await
    }

    pub async fn power_down(&mut self) -> Result<(), embassy_stm32::i2c::Error> {
        druzhba_common::log_info!(mod: "XXXX", "power_down");
        self.codec.power_down().await
    }

    pub async fn set_gains(
        &mut self,
        mic_gain_0_1000: u16,
        dac_volume: u8,
    ) -> Result<(), embassy_stm32::i2c::Error> {
        let g = mic_gain_0_1000.min(1000) as u32;

        let pga_boost = g >= 250;
        let pga_vol = (16 + (g * 24) / 1000).min(63) as u8;
        let adc_vol = (48 + (g * 160) / 1000).min(255).max(1) as u8;

        druzhba_common::log_info!(mod: "XXXX", "set_gains {} {} {} {}", pga_vol, pga_boost, adc_vol, dac_volume);

        self.codec.set_pga_volume(pga_vol).await?;
        self.codec.set_pga_boost(pga_boost).await?;
        self.codec.set_adc_volume(adc_vol).await?;
        self.codec.set_dac_volume(dac_volume).await
    }
}
