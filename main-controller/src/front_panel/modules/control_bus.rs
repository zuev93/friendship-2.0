use common::spi_protocol::{Packet, PacketSerializable, PacketType};
use embassy_stm32::{
    gpio::{Level, Output, Pin, Speed},
    interrupt,
    spi::{self, MisoPin, MosiPin, RxDma, SckPin, Spi, TxDma},
    time::Hertz,
};

pub struct ControlBus {
    spi: Spi<'static, embassy_stm32::mode::Async, spi::mode::Master>,
    cs: Output<'static>,
    idle_packet: Packet,
    tx_buf: Packet,
    rx_buf: Packet,
}

impl ControlBus {
    pub fn new<T: spi::Instance, D1: TxDma<T>, D2: RxDma<T>>(
        spi_bus: embassy_stm32::Peri<'static, T>,
        bus_mosi: embassy_stm32::Peri<'static, impl MosiPin<T>>,
        bus_miso: embassy_stm32::Peri<'static, impl MisoPin<T>>,
        bus_sck: embassy_stm32::Peri<'static, impl SckPin<T>>,
        bus_dma_tx: embassy_stm32::Peri<'static, D1>,
        bus_dma_rx: embassy_stm32::Peri<'static, D2>,
        bus_cs_pin: embassy_stm32::Peri<'static, impl Pin>,
        _irqs: impl interrupt::typelevel::Binding<D1::Interrupt, embassy_stm32::dma::InterruptHandler<D1>>
            + interrupt::typelevel::Binding<D2::Interrupt, embassy_stm32::dma::InterruptHandler<D2>>
            + 'static,
    ) -> Self {
        let mut spi_config = spi::Config::default();
        spi_config.frequency = Hertz(4_000_000);
        spi_config.mode = spi::MODE_3;
        spi_config.crc_enabled = true;
        spi_config.crc_polynomial = 0x8005;
        spi_config.crc_size = 15;

        let spi = Spi::new(
            spi_bus, bus_sck, bus_mosi, bus_miso, bus_dma_tx, bus_dma_rx, _irqs, spi_config,
        );

        let cs = Output::new(bus_cs_pin, Level::Low, Speed::VeryHigh);

        let mut idle_packet = Packet::new();
        idle_packet.set_type(PacketType::Idle);

        Self {
            spi,
            cs,
            idle_packet,
            tx_buf: Packet::new(),
            rx_buf: Packet::new(),
        }
    }

    pub async fn send<Msg: PacketSerializable>(&mut self, msg: &Msg) -> Result<Packet, ()> {
        self.tx_buf = Packet::new();
        msg.serialize(&mut self.tx_buf);
        self.exchange_owned().await
    }

    pub async fn receive_packet(&mut self) -> Result<Packet, ()> {
        self.tx_buf = self.idle_packet;
        self.exchange_owned().await
    }

    async fn exchange_owned(&mut self) -> Result<Packet, ()> {
        self.rx_buf = Packet::new();
        self.cs.set_high();

        let result = self
            .spi
            .transfer::<u8>(&mut self.rx_buf.data, &self.tx_buf.data)
            .await;

        self.cs.set_low();

        match result {
            Ok(()) => Ok(self.rx_buf),
            Err(e) => {
                common::log_error!(mod: "SPI", "bus error");
                let _ = e;
                Err(())
            }
        }
    }
}
