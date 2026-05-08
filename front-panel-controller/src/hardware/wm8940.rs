use druzhba_common::drivers::wm8940::Wm8940;
use embassy_stm32::{
    i2c::{self, I2c, Master},
    mode,
    peripherals::*,
    Peri,
};

use crate::hardware::Irqs;

pub fn new_wm8940(
    i2c1: Peri<'static, I2C1>,
    scl: Peri<'static, PB6>,
    sda: Peri<'static, PB7>,
    i2c_tx_dma: Peri<'static, GPDMA1_CH0>,
    i2c_rx_dma: Peri<'static, GPDMA1_CH1>,
) -> Wm8940<I2c<'static, mode::Async, Master>> {
    let mut i2c_config = i2c::Config::default();
    i2c_config.sda_pullup = true;
    i2c_config.scl_pullup = true;

    let i2c = I2c::new(i2c1, scl, sda, i2c_tx_dma, i2c_rx_dma, Irqs, i2c_config);

    Wm8940::new(i2c)
}
