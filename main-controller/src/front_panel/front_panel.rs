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
use crate::front_panel::tasks::fw_ui_sender::fw_ui_sender_task;
use crate::front_panel::tasks::menu_sender::menu_sender_task;
use crate::front_panel::tasks::power_menu_sender::power_menu_sender_task;
use crate::front_panel::tasks::radio_state::radio_state_task;
use crate::front_panel::tasks::spi_receiver::{front_event_task, spi_receiver_task};
use crate::front_panel::tasks::waterfall_sender::waterfall_sender_task;
use crate::front_panel::tasks::{
    agc_mode_led_task, mode_led_task, rf_gain_mode_led_task, rit_mode_led_task, tone_led_task,
    transmit_led_task, transmit_mode_led_task,
};

#[derive(Debug, defmt::Format)]
pub enum FrontPanelError {}

#[druzhba_macros::module(error = FrontPanelError)]
pub struct FrontPanel {
    #[submodule]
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
        Sck: SckPin<stm_peripherals::SAI1, sai::A> + Send,
        SdA: SdPin<stm_peripherals::SAI1, sai::A> + Send,
        SdB: SdPin<stm_peripherals::SAI1, sai::B> + Send,
        Fs: FsPin<stm_peripherals::SAI1, sai::A> + Send,
        Mclk: MclkPin<stm_peripherals::SAI1, sai::A> + Send,
        DA: Dma<stm_peripherals::SAI1, sai::A> + Send,
        DB: Dma<stm_peripherals::SAI1, sai::B> + Send,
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
            + Binding<DA::Interrupt, embassy_stm32::dma::InterruptHandler<DA>>
            + Binding<DB::Interrupt, embassy_stm32::dma::InterruptHandler<DB>>
            + Send
            + 'static,
        sai: Peri<'static, stm_peripherals::SAI1>,
        sai_sck: Peri<'static, Sck>,
        sai_sd_a: Peri<'static, SdA>,
        sai_sd_b: Peri<'static, SdB>,
        sai_fs: Peri<'static, Fs>,
        sai_mclk: Peri<'static, Mclk>,
        sai_dma_a: Peri<'static, DA>,
        sai_dma_b: Peri<'static, DB>,
    ) -> Self {
        static SPI_LINK: StaticCell<Mutex<PlatformMutex, ControlBus>> = StaticCell::new();

        let control_bus_instance = ControlBus::new(
            spi_bus, bus_mosi, bus_miso, bus_sck, bus_dma_tx, bus_dma_rx, bus_cs_pin, irqs,
        );
        let bus = SPI_LINK.init(Mutex::new(control_bus_instance));
        crate::front_panel::fw_proxy::FrontProxy::register_bus(bus);

        let alert_input = ExtiInput::new(alert_pin, alert_channel, Pull::Down, irqs);
        common::log::init_source(common::log::Source::Main);
        crate::log_task::load_and_spawn(spawner, bus).await;
        spawner.spawn(front_event_task().unwrap());
        spawner.spawn(spi_receiver_task(bus, alert_input).unwrap());
        spawner.spawn(crate::front_panel::fw_proxy::front_fw_watchdog_task().unwrap());
        spawner.spawn(crate::front_panel::fw_proxy::fw_proxy_task().unwrap());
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
        spawner.spawn(fw_ui_sender_task(bus).unwrap());
        spawner.spawn(power_menu_sender_task(bus).unwrap());
        spawner.spawn(cursor_task().unwrap());
        spawner.spawn(crash_info_sender_task(bus).unwrap());

        FRONT_PANEL_LINK_READY.signal(());

        let audio = FrontPanelAudio::new(
            bus, sai, sai_sck, sai_sd_a, sai_sd_b, sai_fs, sai_mclk, sai_dma_a, sai_dma_b, irqs,
        );

        Self { audio }
    }
}
