use common::protocol_types::Wm8940Command;
use embassy_stm32::interrupt::typelevel::Binding;
use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::sai::{
    self, Dma, FsPin, MasterClockDivider, MclkPin, Sai, SckPin, SdPin, TxRx,
};
use embassy_stm32::Peri;
use static_cell::ConstStaticCell;

use crate::app::events::{MICROPHONE, MODE, VOLUME};
use crate::app::types::{Microphone, Mode, Volume, WarmUpPhase};
use crate::consts::AUDIO_BUFFER_SIZE;
use crate::static_zst::leak_zst;
use crate::front_panel::types::ControlBusType;

pub const FP_SAI_STEREO_WORDS: usize = AUDIO_BUFFER_SIZE * 2;
pub const FP_SAI_DMA_WORDS: usize = FP_SAI_STEREO_WORDS * 2;

static TX_BUFFER: ConstStaticCell<[u16; FP_SAI_DMA_WORDS]> =
    ConstStaticCell::new([0u16; FP_SAI_DMA_WORDS]);
static RX_BUFFER: ConstStaticCell<[u16; FP_SAI_DMA_WORDS]> =
    ConstStaticCell::new([0u16; FP_SAI_DMA_WORDS]);

pub type FrontSai<'a> = Sai<'a, stm_peripherals::SAI1, u16>;

/// The SAI link to the front-panel codec, opened only while a stream runs.
///
/// The front codec rail is off in StandBy and any driven line back-feeds it,
/// so the link is not kept alive across StandBy: dropping both halves
/// disables the sub-blocks, stops their DMA and hands every pin back as
/// disconnected, and `open` configures everything again for the next stream.
pub trait FrontSaiBus: Send {
    /// Returns (TX master on sub-block A, RX synchronous on sub-block B).
    fn open<'a>(
        &'a mut self,
        tx_buf: &'a mut [u16],
        rx_buf: &'a mut [u16],
    ) -> (FrontSai<'a>, FrontSai<'a>);
}

/// Owns SAI1, its pins and both DMA channels for `FrontSaiBus`.
pub struct FrontSaiLink<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq>
where
    Sck: SckPin<stm_peripherals::SAI1, sai::A>,
    SdA: SdPin<stm_peripherals::SAI1, sai::A>,
    SdB: SdPin<stm_peripherals::SAI1, sai::B>,
    Fs: FsPin<stm_peripherals::SAI1, sai::A>,
    Mclk: MclkPin<stm_peripherals::SAI1, sai::A>,
    DA: Dma<stm_peripherals::SAI1, sai::A>,
    DB: Dma<stm_peripherals::SAI1, sai::B>,
{
    sai: Peri<'static, stm_peripherals::SAI1>,
    sck: Peri<'static, Sck>,
    sd_a: Peri<'static, SdA>,
    sd_b: Peri<'static, SdB>,
    fs: Peri<'static, Fs>,
    mclk: Peri<'static, Mclk>,
    dma_a: Peri<'static, DA>,
    dma_b: Peri<'static, DB>,
    irq: Irq,
}

impl<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq> FrontSaiLink<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq>
where
    Sck: SckPin<stm_peripherals::SAI1, sai::A>,
    SdA: SdPin<stm_peripherals::SAI1, sai::A>,
    SdB: SdPin<stm_peripherals::SAI1, sai::B>,
    Fs: FsPin<stm_peripherals::SAI1, sai::A>,
    Mclk: MclkPin<stm_peripherals::SAI1, sai::A>,
    DA: Dma<stm_peripherals::SAI1, sai::A>,
    DB: Dma<stm_peripherals::SAI1, sai::B>,
    Irq: Binding<DA::Interrupt, embassy_stm32::dma::InterruptHandler<DA>>
        + Binding<DB::Interrupt, embassy_stm32::dma::InterruptHandler<DB>>
        + Copy
        + Send
        + 'static,
{
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        sai: Peri<'static, stm_peripherals::SAI1>,
        sck: Peri<'static, Sck>,
        sd_a: Peri<'static, SdA>,
        sd_b: Peri<'static, SdB>,
        fs: Peri<'static, Fs>,
        mclk: Peri<'static, Mclk>,
        dma_a: Peri<'static, DA>,
        dma_b: Peri<'static, DB>,
        irq: Irq,
    ) -> Self {
        Self { sai, sck, sd_a, sd_b, fs, mclk, dma_a, dma_b, irq }
    }
}

impl<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq> FrontSaiBus
    for FrontSaiLink<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq>
where
    Sck: SckPin<stm_peripherals::SAI1, sai::A>,
    SdA: SdPin<stm_peripherals::SAI1, sai::A>,
    SdB: SdPin<stm_peripherals::SAI1, sai::B>,
    Fs: FsPin<stm_peripherals::SAI1, sai::A>,
    Mclk: MclkPin<stm_peripherals::SAI1, sai::A>,
    DA: Dma<stm_peripherals::SAI1, sai::A>,
    DB: Dma<stm_peripherals::SAI1, sai::B>,
    Irq: Binding<DA::Interrupt, embassy_stm32::dma::InterruptHandler<DA>>
        + Binding<DB::Interrupt, embassy_stm32::dma::InterruptHandler<DB>>
        + Copy
        + Send
        + 'static,
    Self: Send,
{
    fn open<'a>(
        &'a mut self,
        tx_buf: &'a mut [u16],
        rx_buf: &'a mut [u16],
    ) -> (FrontSai<'a>, FrontSai<'a>) {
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

        let (sub_a, sub_b) = sai::split_subblocks(self.sai.reborrow());
        let tx = Sai::new_asynchronous_with_mclk(
            sub_a,
            self.sck.reborrow(),
            self.sd_a.reborrow(),
            self.fs.reborrow(),
            self.mclk.reborrow(),
            self.dma_a.reborrow(),
            tx_buf,
            self.irq,
            tx_config,
        );
        let rx = Sai::new_synchronous(
            sub_b,
            self.sd_b.reborrow(),
            self.dma_b.reborrow(),
            rx_buf,
            self.irq,
            rx_config,
        );
        (tx, rx)
    }
}

#[derive(Debug, defmt::Format)]
pub enum AudioError {
    Codec,
}

#[druzhba_macros::module(error = AudioError)]
pub struct FrontPanelAudio {
    control_bus: ControlBusType,
    bus: Option<&'static mut dyn FrontSaiBus>,
    codec_ready: bool,

    #[dep(MODE)]
    mode: Mode,

    #[dep(MICROPHONE)]
    microphone: Microphone,

    #[dep(VOLUME)]
    volume: Volume,
}

impl FrontPanelAudio {
    #[allow(clippy::too_many_arguments)]
    pub fn new<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq>(
        control_bus: ControlBusType,
        sai: Peri<'static, stm_peripherals::SAI1>,
        sck: Peri<'static, Sck>,
        sd_a: Peri<'static, SdA>,
        sd_b: Peri<'static, SdB>,
        fs: Peri<'static, Fs>,
        mclk: Peri<'static, Mclk>,
        dma_a: Peri<'static, DA>,
        dma_b: Peri<'static, DB>,
        irq: Irq,
    ) -> Self
    where
    Sck: SckPin<stm_peripherals::SAI1, sai::A> + Send,
    SdA: SdPin<stm_peripherals::SAI1, sai::A> + Send,
    SdB: SdPin<stm_peripherals::SAI1, sai::B> + Send,
    Fs: FsPin<stm_peripherals::SAI1, sai::A> + Send,
    Mclk: MclkPin<stm_peripherals::SAI1, sai::A> + Send,
    DA: Dma<stm_peripherals::SAI1, sai::A> + Send,
    DB: Dma<stm_peripherals::SAI1, sai::B> + Send,
    Irq: Binding<DA::Interrupt, embassy_stm32::dma::InterruptHandler<DA>>
        + Binding<DB::Interrupt, embassy_stm32::dma::InterruptHandler<DB>>
        + Copy
        + Send
        + 'static,
    {
        let bus = leak_zst(FrontSaiLink::new(
            sai, sck, sd_a, sd_b, fs, mclk, dma_a, dma_b, irq,
        ));
        Self {
            control_bus,
            bus: Some(bus),
            codec_ready: false,
            mode: Mode::StandBy,
            microphone: Microphone::new(300),
            volume: Volume::new(500),
        }
    }

    /// Hands the SAI link to the task that opens and closes it.
    pub fn take_bus(&mut self) -> Option<&'static mut dyn FrontSaiBus> {
        self.bus.take()
    }

    /// The link runs from WarmUp through Rx/Tx and closes on CoolDown, as the
    /// displays do: the front codec is not needed for the shutdown melody.
    pub fn stream_enabled(&self) -> bool {
        Self::mode_needs_link(self.mode)
    }

    fn mode_needs_link(mode: Mode) -> bool {
        matches!(mode, Mode::WarmUp(WarmUpPhase::Init) | Mode::Rx | Mode::Tx)
    }

    fn codec_cmd(&self) -> Wm8940Command {
        let mic_gain = self.microphone.raw().max(0) as u16;
        let dac_volume = ((self.volume.raw().max(0) as u32 * 255) / 1000).min(255) as u8;
        Wm8940Command {
            mic_gain,
            dac_volume,
            enable: self.stream_enabled(),
        }
    }

    async fn update_codec(&self) -> Result<(), AudioError> {
        let wm8940_cmd = self.codec_cmd();

        let mut spi = crate::bus_lock!(self.control_bus);
        spi.send(&wm8940_cmd)
            .await
            .map(|_| ())
            .map_err(|_| AudioError::Codec)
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
                if Self::mode_needs_link(to) {
                    self.update_codec().await?;
                    self.codec_ready = true;
                } else {
                    self.codec_ready = false;
                    self.update_codec().await?;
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
        match crate::front_panel::tasks::audio_tasks::front_panel_audio_sai_task(
            mutex,
            TX_BUFFER.take(),
            RX_BUFFER.take(),
        ) {
            Ok(token) => spawner.spawn(token),
            Err(_) => common::log_error!(mod: "FpAudio", "spawn SAI task failed"),
        }
    }
}
