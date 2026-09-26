use common::protocol_types::Wm8940Command;
use embassy_stm32::interrupt::typelevel::Binding;
use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::sai::{
    self, Dma, FsPin, MasterClockDivider, MclkPin, Sai, SckPin, SdPin, SubBlockInstance, TxRx,
};
use embassy_stm32::Peri;
use static_cell::StaticCell;

use crate::app::events::{MICROPHONE, MODE, VOLUME};
use crate::app::types::{Microphone, Mode, Volume};
use crate::consts::AUDIO_BUFFER_SIZE;
use crate::front_panel::types::ControlBusType;

pub const FP_SAI_STEREO_WORDS: usize = AUDIO_BUFFER_SIZE * 2;
pub const FP_SAI_DMA_WORDS: usize = FP_SAI_STEREO_WORDS * 2;

static TX_BUFFER: StaticCell<[u16; FP_SAI_DMA_WORDS]> = StaticCell::new();
static RX_BUFFER: StaticCell<[u16; FP_SAI_DMA_WORDS]> = StaticCell::new();
static SAI_TX: StaticCell<Sai<'static, stm_peripherals::SAI1, u16>> = StaticCell::new();
static SAI_RX: StaticCell<Sai<'static, stm_peripherals::SAI1, u16>> = StaticCell::new();

#[derive(Debug, defmt::Format)]
pub enum AudioError {
    Codec,
}

#[druzhba_macros::module(error = AudioError)]
pub struct FrontPanelAudio {
    control_bus: ControlBusType,
    sai_tx: Option<&'static mut Sai<'static, stm_peripherals::SAI1, u16>>,
    sai_rx: Option<&'static mut Sai<'static, stm_peripherals::SAI1, u16>>,
    codec_ready: bool,

    #[dep(MODE)]
    mode: Mode,

    #[dep(MICROPHONE)]
    microphone: Microphone,

    #[dep(VOLUME)]
    volume: Volume,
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
        tx_config.master_clock_divider = MasterClockDivider::Div5;
        tx_config.nodiv = false;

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
        rx_config.master_clock_divider = MasterClockDivider::Div5;
        rx_config.nodiv = false;

        let tx_buffer = TX_BUFFER.init([0u16; FP_SAI_DMA_WORDS]);
        let rx_buffer = RX_BUFFER.init([0u16; FP_SAI_DMA_WORDS]);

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
            microphone: Microphone::new(300),
            volume: Volume::new(500),
        }
    }

    fn codec_cmd(&self) -> Wm8940Command {
        let mic_gain = self.microphone.raw().max(0) as u16;
        let dac_volume = ((self.volume.raw().max(0) as u32 * 255) / 1000).min(255) as u8;
        Wm8940Command {
            mic_gain,
            dac_volume,
            enable: true,
        }
    }

    async fn update_codec(&self) -> Result<(), AudioError> {
        let wm8940_cmd = self.codec_cmd();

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

    pub async fn push_codec_config(&self) -> Result<(), AudioError> {
        self.update_codec().await
    }

    async fn init(&mut self) -> Result<(), AudioError> {
        Ok(())
    }

    async fn update(&mut self, change: FrontPanelAudioDepChange) -> Result<(), AudioError> {
        match change {
            FrontPanelAudioDepChange::mode { to, .. } => {
                if matches!(
                    to,
                    Mode::WarmUp | Mode::Rx | Mode::Tx | Mode::CoolDown
                ) {
                    self.update_codec().await?;
                    self.codec_ready = true;
                } else {
                    self.codec_ready = false;
                }
                Ok(())
            }
            FrontPanelAudioDepChange::microphone { .. }
            | FrontPanelAudioDepChange::volume { .. } => {
                if self.codec_ready {
                    self.update_codec().await
                } else {
                    Ok(())
                }
            }
        }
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
