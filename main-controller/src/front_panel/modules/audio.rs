use common::protocol_types::Wm8940Command;
use embassy_stm32::interrupt::typelevel::Binding;
use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::sai::{self, Dma, FsPin, MclkPin, Sai, SckPin, SdPin, SubBlockInstance, TxRx};
use embassy_stm32::Peri;
use static_cell::StaticCell;

use crate::app::events::{MICROPHONE, MODE, VOLUME};
use crate::app::types::{Microphone, Mode, Volume};
use crate::consts::AUDIO_BUFFER_SIZE;
use crate::front_panel::events::FRONT_PANEL_AUDIO_SAI_GO;
use crate::front_panel::types::ControlBusType;

static TX_BUFFER: StaticCell<[u16; AUDIO_BUFFER_SIZE]> = StaticCell::new();
static RX_BUFFER: StaticCell<[u16; AUDIO_BUFFER_SIZE]> = StaticCell::new();
static SAI_TX: StaticCell<Sai<'static, stm_peripherals::SAI1, u16>> = StaticCell::new();
static SAI_RX: StaticCell<Sai<'static, stm_peripherals::SAI1, u16>> = StaticCell::new();

#[derive(Debug, defmt::Format)]
pub enum AudioError {
    Codec,
    SaiStart,
}

#[druzhba_macros::module(error = AudioError)]
pub struct FrontPanelAudio {
    control_bus: ControlBusType,
    sai_tx: Option<&'static mut Sai<'static, stm_peripherals::SAI1, u16>>,
    sai_rx: Option<&'static mut Sai<'static, stm_peripherals::SAI1, u16>>,
    codec_ready: bool,

    #[dep(MODE)]
    mode: Mode,

    #[dep(VOLUME)]
    volume: Volume,

    #[dep(MICROPHONE)]
    microphone: Microphone,
}

impl FrontPanelAudio {
    pub fn new<
        S1: SubBlockInstance,
        S2: SubBlockInstance,
        D1: Dma<stm_peripherals::SAI1, S1>,
        D2: Dma<stm_peripherals::SAI1, S2>,
    >(
        control_bus: ControlBusType,
        sub_block_b: sai::SubBlock<'static, stm_peripherals::SAI1, S2>,
        sub_block_a: sai::SubBlock<'static, stm_peripherals::SAI1, S1>,
        sck: Peri<'static, impl SckPin<stm_peripherals::SAI1, S1>>,
        sd_b: Peri<'static, impl SdPin<stm_peripherals::SAI1, S2>>,
        sd_a: Peri<'static, impl SdPin<stm_peripherals::SAI1, S1>>,
        fs: Peri<'static, impl FsPin<stm_peripherals::SAI1, S1>>,
        mclk: Peri<'static, impl MclkPin<stm_peripherals::SAI1, S1>>,
        dma_b: Peri<'static, D2>,
        dma_a: Peri<'static, D1>,
        irqs: impl Binding<D1::Interrupt, embassy_stm32::dma::InterruptHandler<D1>>
            + Binding<D2::Interrupt, embassy_stm32::dma::InterruptHandler<D2>>
            + 'static,
    ) -> Self {
        let mut tx_config = sai::Config::new();
        tx_config.mode = sai::Mode::Master;
        tx_config.tx_rx = TxRx::Transmitter;
        tx_config.sync_output = true;
        tx_config.data_size = sai::DataSize::Data16;
        tx_config.stereo_mono = sai::StereoMono::Stereo;
        tx_config.frame_sync_offset = sai::FrameSyncOffset::BeforeFirstBit;
        tx_config.frame_sync_polarity = sai::FrameSyncPolarity::ActiveLow;
        tx_config.frame_sync_active_level_length = sai::word::U7(16);
        tx_config.frame_sync_definition = sai::FrameSyncDefinition::ChannelIdentification;
        tx_config.frame_length = 32;
        tx_config.slot_size = sai::SlotSize::DataSize;
        tx_config.slot_count = sai::word::U4(2);
        tx_config.slot_enable = 0b11;
        tx_config.bit_order = sai::BitOrder::MsbFirst;
        tx_config.clock_strobe = sai::ClockStrobe::Falling;
        tx_config.output_drive = sai::OutputDrive::Immediately;
        tx_config.fifo_threshold = sai::FifoThreshold::ThreeQuarters;

        let mut rx_config = sai::Config::new();
        rx_config.tx_rx = TxRx::Receiver;
        rx_config.data_size = sai::DataSize::Data16;
        rx_config.stereo_mono = sai::StereoMono::Stereo;
        rx_config.frame_sync_offset = sai::FrameSyncOffset::BeforeFirstBit;
        rx_config.frame_sync_polarity = sai::FrameSyncPolarity::ActiveLow;
        rx_config.frame_sync_active_level_length = sai::word::U7(16);
        rx_config.frame_sync_definition = sai::FrameSyncDefinition::ChannelIdentification;
        rx_config.frame_length = 32;
        rx_config.sync_input = sai::SyncInput::Internal;
        rx_config.slot_size = sai::SlotSize::DataSize;
        rx_config.slot_count = sai::word::U4(2);
        rx_config.slot_enable = 0b11;
        rx_config.bit_order = sai::BitOrder::MsbFirst;
        rx_config.clock_strobe = sai::ClockStrobe::Falling;
        rx_config.fifo_threshold = sai::FifoThreshold::ThreeQuarters;

        let tx_buffer = TX_BUFFER.init([0u16; AUDIO_BUFFER_SIZE]);
        let rx_buffer = RX_BUFFER.init([0u16; AUDIO_BUFFER_SIZE]);

        let sai_tx = Sai::new_asynchronous_with_mclk(
            sub_block_a,
            sck,
            sd_a,
            fs,
            mclk,
            dma_a,
            tx_buffer,
            irqs,
            tx_config,
        );
        let sai_rx = Sai::new_synchronous(sub_block_b, sd_b, dma_b, rx_buffer, irqs, rx_config);

        let sai_tx = SAI_TX.init(sai_tx);
        let sai_rx = SAI_RX.init(sai_rx);

        Self {
            control_bus,
            sai_tx: Some(sai_tx),
            sai_rx: Some(sai_rx),
            codec_ready: false,
            mode: Mode::StandBy,
            volume: Volume::new(0),
            microphone: Microphone::new(0),
        }
    }

    fn volume_percent(&self) -> u8 {
        ((self.volume.raw().max(0) as u32 * 100) / 1000) as u8
    }

    fn mic_gain_percent(&self) -> u8 {
        ((self.microphone.raw().max(0) as u32 * 100) / 1000) as u8
    }

    async fn update_codec(&self) -> Result<(), AudioError> {
        let wm8940_cmd = Wm8940Command {
            dac_volume: self.volume_percent(),
            adc_volume: self.mic_gain_percent(),
            enable: true,
        };

        let mut spi = self.control_bus.lock().await;
        spi.send(&wm8940_cmd)
            .await
            .map(|_| ())
            .map_err(|_| AudioError::Codec)
    }

    pub fn split_sai(
        &mut self,
    ) -> (
        &'static mut Sai<'static, stm_peripherals::SAI1, u16>,
        &'static mut Sai<'static, stm_peripherals::SAI1, u16>,
    ) {
        let tx = self.sai_tx.take().expect("SAI TX already split");
        let rx = self.sai_rx.take().expect("SAI RX already split");
        (tx, rx)
    }

    async fn init(&mut self) -> Result<(), AudioError> {
        self.update_codec().await?;

        self.sai_rx
            .as_mut()
            .ok_or(AudioError::SaiStart)?
            .start()
            .map_err(|_| AudioError::SaiStart)?;

        self.codec_ready = true;
        FRONT_PANEL_AUDIO_SAI_GO.signal(());
        Ok(())
    }



    async fn update(&mut self, _change: FrontPanelAudioDepChange) -> Result<(), AudioError> {
        if !self.codec_ready {
            return Ok(());
        }
        self.update_codec().await
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, Self>,
        spawner: embassy_executor::SendSpawner,
    ) {
        spawner.spawn(
            crate::front_panel::tasks::audio_tasks::front_panel_audio_sai_bootstrap(mutex, spawner)
                .unwrap(),
        );
    }
}
