use druzhba_common::spi_protocol::PACKET_SIZE;
use embassy_stm32::{
    gpio::{Level, Output, Pin, Speed},
    interrupt,
    spi::{self, CsPin, MisoPin, MosiPin, RxDma, SckPin, Spi, TxDma},
    time::Hertz,
};

pub type SpiSlaveInstance = Spi<'static, embassy_stm32::mode::Async, spi::mode::Slave>;

pub struct SpiLink {
    pub spi: SpiSlaveInstance,
    pub link_alert: Output<'static>,
}

impl SpiLink {
    pub fn new<T: spi::Instance, D1: TxDma<T>, D2: RxDma<T>>(
        spi_peri: embassy_stm32::Peri<'static, T>,
        sck: embassy_stm32::Peri<'static, impl SckPin<T>>,
        mosi: embassy_stm32::Peri<'static, impl MosiPin<T>>,
        miso: embassy_stm32::Peri<'static, impl MisoPin<T>>,
        nss: embassy_stm32::Peri<'static, impl CsPin<T>>,
        tx_dma: embassy_stm32::Peri<'static, D1>,
        rx_dma: embassy_stm32::Peri<'static, D2>,
        link_alert: Output<'static>,
        irqs: impl interrupt::typelevel::Binding<D1::Interrupt, embassy_stm32::dma::InterruptHandler<D1>>
            + interrupt::typelevel::Binding<D2::Interrupt, embassy_stm32::dma::InterruptHandler<D2>>
            + 'static,
    ) -> Self {
        let mut spi_config = spi::Config::default();
        spi_config.frequency = Hertz(4_000_000);
        spi_config.mode = spi::MODE_3;
        spi_config.nss_polarity = spi::SlaveSelectPolarity::ActiveHigh;
        spi_config.crc_enabled = true;
        spi_config.crc_polynomial = 0x8005;
        spi_config.crc_size = 15;

        let spi = Spi::new_slave(
            spi_peri, sck, mosi, miso, nss, tx_dma, rx_dma, irqs, spi_config,
        );

        Self { spi, link_alert }
    }
}
