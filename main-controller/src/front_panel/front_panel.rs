use embassy_executor::SendSpawner;
use embassy_stm32::exti::{self, Channel, ExtiInput};
use embassy_stm32::gpio::{ExtiPin, Pin, Pull};
use embassy_stm32::interrupt::typelevel::Binding;
use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::sai::{self, Dma, FsPin, MclkPin, SckPin, SdPin};
use embassy_stm32::spi::{self, MisoPin, MosiPin, RxDma, SckPin as SpiSckPin, TxDma};
use embassy_stm32::Peri;
use embassy_sync::mutex::Mutex;
use static_cell::StaticCell;

use common::PlatformMutex;

use crate::app::events::FRONT_PANEL_LINK_READY;
use crate::front_panel::modules::audio::FrontPanelAudio;
use crate::front_panel::modules::control_bus::ControlBus;
use crate::front_panel::tasks::crash_info_sender::crash_info_sender_task;
use crate::front_panel::tasks::cursor::cursor_task;
use crate::front_panel::tasks::menu_sender::menu_sender_task;
use crate::front_panel::tasks::power_menu_sender::power_menu_sender_task;
use crate::front_panel::tasks::radio_state::radio_state_task;
use crate::front_panel::tasks::spi_receiver::spi_receiver_task;
use crate::front_panel::tasks::waterfall_sender::waterfall_sender_task;
use crate::front_panel::tasks::{
    agc_mode_led_task, mode_led_task, rf_gain_mode_led_task, rit_mode_led_task, tone_led_task,
    transmit_led_task, transmit_mode_led_task,
};

#[derive(Debug, defmt::Format)]
pub enum FrontPanelError {}

#[druzhba_macros::module(error = FrontPanelError)]
pub struct FrontPanel {
    #[submodule(enabled = false)]
    pub audio: FrontPanelAudio,
}

impl FrontPanel {
    #[cfg(target_os = "none")]
    fn spawn_workers(_spawner: SendSpawner) {}

    pub async fn new<
        P: ExtiPin + Pin,
        T: spi::Instance,
        D1: TxDma<T>,
        D2: RxDma<T>,
        SaiDma1: Dma<stm_peripherals::SAI1, sai::A>,
        SaiDma2: Dma<stm_peripherals::SAI1, sai::B>,
    >(
        spawner: SendSpawner,
        spi_bus: Peri<'static, T>,
        bus_mosi: Peri<'static, impl MosiPin<T>>,
        bus_miso: Peri<'static, impl MisoPin<T>>,
        bus_sck: Peri<'static, impl SpiSckPin<T>>,
        bus_dma_tx: Peri<'static, D1>,
        bus_dma_rx: Peri<'static, D2>,
        bus_cs_pin: Peri<'static, impl Pin>,
        alert_pin: Peri<'static, P>,
        alert_channel: Peri<'static, P::ExtiChannel>,
        irqs: impl Binding<
                <P::ExtiChannel as Channel>::IRQ,
                exti::InterruptHandler<<P::ExtiChannel as Channel>::IRQ>,
            > + Binding<D1::Interrupt, embassy_stm32::dma::InterruptHandler<D1>>
            + Binding<D2::Interrupt, embassy_stm32::dma::InterruptHandler<D2>>
            + Binding<SaiDma1::Interrupt, embassy_stm32::dma::InterruptHandler<SaiDma1>>
            + Binding<SaiDma2::Interrupt, embassy_stm32::dma::InterruptHandler<SaiDma2>>
            + 'static,
        sai_peri: Peri<'static, stm_peripherals::SAI1>,
        sai_sck: Peri<'static, impl SckPin<stm_peripherals::SAI1, sai::A>>,
        sai_sd_a: Peri<'static, impl SdPin<stm_peripherals::SAI1, sai::A>>,
        sai_sd_b: Peri<'static, impl SdPin<stm_peripherals::SAI1, sai::B>>,
        sai_fs: Peri<'static, impl FsPin<stm_peripherals::SAI1, sai::A>>,
        sai_mclk: Peri<'static, impl MclkPin<stm_peripherals::SAI1, sai::A>>,
        sai_dma_a: Peri<'static, SaiDma1>,
        sai_dma_b: Peri<'static, SaiDma2>,
    ) -> Self {
        static SPI_LINK: StaticCell<Mutex<PlatformMutex, ControlBus>> = StaticCell::new();

        let control_bus_instance = ControlBus::new(
            spi_bus, bus_mosi, bus_miso, bus_sck, bus_dma_tx, bus_dma_rx, bus_cs_pin, irqs,
        );
        let bus = SPI_LINK.init(Mutex::new(control_bus_instance));
        crate::front_panel::fw_proxy::register_bus(bus);

        let alert_input = ExtiInput::new(alert_pin, alert_channel, Pull::Down, irqs);
        common::log::init_source(common::log::Source::Main);
        crate::log_task::load_and_spawn(spawner, bus).await;
        spawner.spawn(spi_receiver_task(bus, alert_input).unwrap());
        spawner.spawn(mode_led_task(bus).unwrap());
        spawner.spawn(transmit_led_task(bus).unwrap());
        spawner.spawn(agc_mode_led_task(bus).unwrap());
        spawner.spawn(rf_gain_mode_led_task(bus).unwrap());
        spawner.spawn(rit_mode_led_task(bus).unwrap());
        spawner.spawn(tone_led_task(bus).unwrap());
        spawner.spawn(transmit_mode_led_task(bus).unwrap());
        spawner.spawn(radio_state_task(bus).unwrap());
        spawner.spawn(waterfall_sender_task(bus).unwrap());
        spawner.spawn(menu_sender_task(bus).unwrap());
        spawner.spawn(power_menu_sender_task(bus).unwrap());
        spawner.spawn(cursor_task().unwrap());
        spawner.spawn(crash_info_sender_task(bus).unwrap());

        FRONT_PANEL_LINK_READY.signal(());

        let (sai_a, sai_b) = sai::split_subblocks(sai_peri);
        let audio = FrontPanelAudio::new(
            bus, sai_b, sai_a, sai_sck, sai_sd_b, sai_sd_a, sai_fs, sai_mclk, sai_dma_b, sai_dma_a,
            irqs,
        );

        Self { audio }
    }
}
