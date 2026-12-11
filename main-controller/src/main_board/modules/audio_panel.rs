use core::sync::atomic::{AtomicBool, Ordering};

use common::drivers::cs4272::Cs4272;
use common::drivers::tca9537::{Pin, Tca9537};
use common::PlatformMutex;
use embassy_stm32::interrupt::typelevel::Binding;
use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::sai::{self, Dma, FsPin, MclkPin, Sai, SckPin, SdPin, TxRx};
use embassy_stm32::Peri;
use embassy_sync::signal::Signal;
use embassy_time::{with_timeout, Duration, Timer};
use static_cell::ConstStaticCell;

use crate::app::events::{MODE, VOLUME};
use crate::app::types::{Mode, Volume, WarmUpPhase};
use crate::consts::ADC_BUFFER_SIZE;
use crate::static_zst::leak_zst;
use crate::i2c_map::I2cAddress;
use crate::main_board::types::{I2cError, MainBoardI2C, MainBoardI2cMutex};

static TX_BUFFER: ConstStaticCell<[u32; ADC_BUFFER_SIZE]> =
    ConstStaticCell::new([0u32; ADC_BUFFER_SIZE]);
static RX_BUFFER: ConstStaticCell<[u32; ADC_BUFFER_SIZE]> =
    ConstStaticCell::new([0u32; ADC_BUFFER_SIZE]);

pub type PanelSai<'a> = Sai<'a, stm_peripherals::SAI2, u32>;

/// The SAI link to the CS4272, opened only while the radio runs.
///
/// The codec rail is off in StandBy and any driven line back-feeds it, so the
/// link is not kept alive across StandBy: dropping both halves disables the
/// sub-blocks, stops their DMA and hands every pin back as disconnected, and
/// `open` configures everything again for the next run.
pub trait PanelSaiBus: Send {
    /// Returns (TX master on sub-block B, RX synchronous on sub-block A).
    fn open<'a>(
        &'a mut self,
        tx_buf: &'a mut [u32],
        rx_buf: &'a mut [u32],
    ) -> (PanelSai<'a>, PanelSai<'a>);
}

/// Owns SAI2, its pins and both DMA channels for `PanelSaiBus`.
pub struct PanelSaiLink<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq>
where
    Sck: SckPin<stm_peripherals::SAI2, sai::B>,
    SdA: SdPin<stm_peripherals::SAI2, sai::A>,
    SdB: SdPin<stm_peripherals::SAI2, sai::B>,
    Fs: FsPin<stm_peripherals::SAI2, sai::B>,
    Mclk: MclkPin<stm_peripherals::SAI2, sai::B>,
    DA: Dma<stm_peripherals::SAI2, sai::A>,
    DB: Dma<stm_peripherals::SAI2, sai::B>,
{
    sai: Peri<'static, stm_peripherals::SAI2>,
    sck: Peri<'static, Sck>,
    sd_a: Peri<'static, SdA>,
    sd_b: Peri<'static, SdB>,
    fs: Peri<'static, Fs>,
    mclk: Peri<'static, Mclk>,
    dma_a: Peri<'static, DA>,
    dma_b: Peri<'static, DB>,
    irq: Irq,
}

impl<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq> PanelSaiLink<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq>
where
    Sck: SckPin<stm_peripherals::SAI2, sai::B>,
    SdA: SdPin<stm_peripherals::SAI2, sai::A>,
    SdB: SdPin<stm_peripherals::SAI2, sai::B>,
    Fs: FsPin<stm_peripherals::SAI2, sai::B>,
    Mclk: MclkPin<stm_peripherals::SAI2, sai::B>,
    DA: Dma<stm_peripherals::SAI2, sai::A>,
    DB: Dma<stm_peripherals::SAI2, sai::B>,
    Irq: Binding<DA::Interrupt, embassy_stm32::dma::InterruptHandler<DA>>
        + Binding<DB::Interrupt, embassy_stm32::dma::InterruptHandler<DB>>
        + Copy
        + Send
        + 'static,
{
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        sai: Peri<'static, stm_peripherals::SAI2>,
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

impl<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq> PanelSaiBus
    for PanelSaiLink<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq>
where
    Sck: SckPin<stm_peripherals::SAI2, sai::B>,
    SdA: SdPin<stm_peripherals::SAI2, sai::A>,
    SdB: SdPin<stm_peripherals::SAI2, sai::B>,
    Fs: FsPin<stm_peripherals::SAI2, sai::B>,
    Mclk: MclkPin<stm_peripherals::SAI2, sai::B>,
    DA: Dma<stm_peripherals::SAI2, sai::A>,
    DB: Dma<stm_peripherals::SAI2, sai::B>,
    Irq: Binding<DA::Interrupt, embassy_stm32::dma::InterruptHandler<DA>>
        + Binding<DB::Interrupt, embassy_stm32::dma::InterruptHandler<DB>>
        + Copy
        + Send
        + 'static,
    Self: Send,
{
    fn open<'a>(
        &'a mut self,
        tx_buf: &'a mut [u32],
        rx_buf: &'a mut [u32],
    ) -> (PanelSai<'a>, PanelSai<'a>) {
        let mut tx_config = sai::Config::new();
        tx_config.mode = sai::Mode::Master;
        tx_config.tx_rx = TxRx::Transmitter;
        tx_config.sync_output = true;
        tx_config.data_size = sai::DataSize::Data24;
        tx_config.stereo_mono = sai::StereoMono::Stereo;
        tx_config.frame_sync_offset = sai::FrameSyncOffset::BeforeFirstBit;
        tx_config.frame_sync_polarity = sai::FrameSyncPolarity::ActiveLow;
        tx_config.frame_sync_active_level_length = sai::word::U7(32);
        tx_config.frame_sync_definition = sai::FrameSyncDefinition::ChannelIdentification;
        tx_config.frame_length = 64;
        tx_config.slot_size = sai::SlotSize::Channel32;
        tx_config.slot_count = sai::word::U4(2);
        tx_config.slot_enable = 0b11;
        tx_config.bit_order = sai::BitOrder::MsbFirst;
        tx_config.clock_strobe = sai::ClockStrobe::Falling;
        tx_config.output_drive = sai::OutputDrive::Immediately;
        tx_config.fifo_threshold = sai::FifoThreshold::ThreeQuarters;

        let mut rx_config = sai::Config::new();
        rx_config.tx_rx = TxRx::Receiver;
        rx_config.sync_input = sai::SyncInput::Internal;
        rx_config.data_size = sai::DataSize::Data24;
        rx_config.stereo_mono = sai::StereoMono::Stereo;
        rx_config.frame_sync_offset = sai::FrameSyncOffset::BeforeFirstBit;
        rx_config.frame_sync_polarity = sai::FrameSyncPolarity::ActiveLow;
        rx_config.frame_sync_active_level_length = sai::word::U7(32);
        rx_config.frame_sync_definition = sai::FrameSyncDefinition::ChannelIdentification;
        rx_config.frame_length = 64;
        rx_config.slot_size = sai::SlotSize::Channel32;
        rx_config.slot_count = sai::word::U4(2);
        rx_config.slot_enable = 0b11;
        rx_config.bit_order = sai::BitOrder::MsbFirst;
        rx_config.clock_strobe = sai::ClockStrobe::Falling;
        rx_config.fifo_threshold = sai::FifoThreshold::ThreeQuarters;

        let (sub_a, sub_b) = sai::split_subblocks(self.sai.reborrow());
        let tx = Sai::new_asynchronous_with_mclk(
            sub_b,
            self.sck.reborrow(),
            self.sd_b.reborrow(),
            self.fs.reborrow(),
            self.mclk.reborrow(),
            self.dma_b.reborrow(),
            tx_buf,
            self.irq,
            tx_config,
        );
        let rx = Sai::new_synchronous(
            sub_a,
            self.sd_a.reborrow(),
            self.dma_a.reborrow(),
            rx_buf,
            self.irq,
            rx_config,
        );
        (tx, rx)
    }
}

/// Whether the module wants the link open; the SAI task follows it.
static LINK_WANTED: AtomicBool = AtomicBool::new(false);
static LINK_WANTED_SIG: Signal<PlatformMutex, ()> = Signal::new();
static LINK_OPEN: AtomicBool = AtomicBool::new(false);

const LINK_OPEN_TIMEOUT_MS: u64 = 300;

pub fn link_wanted() -> bool {
    LINK_WANTED.load(Ordering::Acquire)
}

pub async fn wait_link_wanted() {
    while !link_wanted() {
        LINK_WANTED_SIG.wait().await;
    }
}

pub fn set_link_open(open: bool) {
    LINK_OPEN.store(open, Ordering::Release);
}

async fn wait_link_open() {
    while !LINK_OPEN.load(Ordering::Acquire) {
        Timer::after_millis(5).await;
    }
}

fn set_link_wanted(wanted: bool) {
    LINK_WANTED.store(wanted, Ordering::Release);
    LINK_WANTED_SIG.signal(());
}

const PIN_SLCT: Pin = Pin::Pin0;
const PIN_RST: Pin = Pin::Pin1;
const PIN_VA_EN: Pin = Pin::Pin2;
const VA_RAIL_PRE_MS: u64 = 200;
const VA_RAIL_SETTLE_MS: u64 = 80;

#[derive(Debug, defmt::Format)]
pub enum AudioPanelError {
    IoInit(I2cError),
    IoConfig(I2cError),
    CodecInit(I2cError),
    CodecSet(I2cError),
    SaiLinkTimeout,
}


#[druzhba_macros::module(error = AudioPanelError)]
pub struct AudioPanel {
    audio_codec: Cs4272<MainBoardI2C>,
    io: Tca9537<MainBoardI2C>,
    bus: Option<&'static mut dyn PanelSaiBus>,

    #[dep(MODE)]
    mode: Mode,

    #[dep(VOLUME)]
    volume: Volume,
}

impl AudioPanel {
    #[allow(clippy::too_many_arguments)]
    pub fn new<Sck, SdA, SdB, Fs, Mclk, DA, DB, Irq>(
        i2c: MainBoardI2cMutex,
        cs4272_addr: I2cAddress,
        tca9537_addr: I2cAddress,
        sai: Peri<'static, stm_peripherals::SAI2>,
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
        Sck: SckPin<stm_peripherals::SAI2, sai::B> + Send,
        SdA: SdPin<stm_peripherals::SAI2, sai::A> + Send,
        SdB: SdPin<stm_peripherals::SAI2, sai::B> + Send,
        Fs: FsPin<stm_peripherals::SAI2, sai::B> + Send,
        Mclk: MclkPin<stm_peripherals::SAI2, sai::B> + Send,
        DA: Dma<stm_peripherals::SAI2, sai::A> + Send,
        DB: Dma<stm_peripherals::SAI2, sai::B> + Send,
        Irq: Binding<DA::Interrupt, embassy_stm32::dma::InterruptHandler<DA>>
            + Binding<DB::Interrupt, embassy_stm32::dma::InterruptHandler<DB>>
            + Copy
            + Send
            + 'static,
    {
        let bus = leak_zst(PanelSaiLink::new(
            sai, sck, sd_a, sd_b, fs, mclk, dma_a, dma_b, irq,
        ));
        let cs4272 = Cs4272::new(cs4272_addr.into(), i2c);
        let tca9537 = Tca9537::new(tca9537_addr.into(), i2c);

        Self {
            audio_codec: cs4272,
            io: tca9537,
            bus: Some(bus),
            mode: Mode::StandBy,
            volume: Volume::new(0),
        }
    }

    pub fn take_bus(&mut self) -> Option<&'static mut dyn PanelSaiBus> {
        self.bus.take()
    }

    fn mode_needs_link(mode: Mode) -> bool {
        matches!(mode, Mode::WarmUp(WarmUpPhase::Init) | Mode::Rx | Mode::Tx)
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, Self>,
        spawner: embassy_executor::SendSpawner,
    ) {
        match crate::main_board::tasks::audio::audio_panel_task::audio_panel_sai_task(
            mutex,
            TX_BUFFER.take(),
            RX_BUFFER.take(),
        ) {
            Ok(token) => spawner.spawn(token),
            Err(_) => common::log_error!(mod: "ApSai", "spawn SAI task failed"),
        }
    }

    async fn update(&mut self, _change: AudioPanelDepChange) -> Result<(), AudioPanelError> {
        let needs_link = Self::mode_needs_link(self.mode);
        if needs_link {
            set_link_wanted(true);
        }
        let result = match self.mode {
            Mode::Rx => {
                self.set_mute(false).await?;
                self.set_signal_detector_to_adc().await?;
                let atten = Self::volume_to_attenuation(self.volume.raw());
                self.set_dac_volume(atten).await
            }
            Mode::Tx => {
                self.set_signal_detector_to_dac().await?;
                let atten = Self::volume_to_attenuation(self.volume.raw());
                self.set_dac_volume(atten).await
            }
            Mode::CoolDown | Mode::Degraded => self.set_mute(true).await,
            Mode::WarmUp(_) | Mode::Booting | Mode::StandBy => Ok(()),
        };
        if !needs_link {
            set_link_wanted(false);
        }
        result
    }

    async fn init(&mut self) -> Result<(), AudioPanelError> {
        self.io
            .init()
            .await
            .map_err(AudioPanelError::IoInit)?;

        self.enable_va_rail().await?;

        self.io
            .set_pin_direction(PIN_SLCT, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;

        self.io
            .set_pin_direction(PIN_RST, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;

        // The codec is reset and configured with MCLK running.
        set_link_wanted(true);
        with_timeout(Duration::from_millis(LINK_OPEN_TIMEOUT_MS), wait_link_open())
            .await
            .map_err(|_| AudioPanelError::SaiLinkTimeout)?;
        self.reset_codec().await?;

        self.audio_codec
            .init()
            .await
            .map_err(AudioPanelError::CodecInit)?;

        self.set_hpf(false).await?;

        Ok(())
    }



    async fn enable_va_rail(&mut self) -> Result<(), AudioPanelError> {
        embassy_time::Timer::after_millis(VA_RAIL_PRE_MS).await;
        self.io
            .write_pin(PIN_VA_EN, true)
            .await
            .map_err(AudioPanelError::IoConfig)?;
        self.io
            .set_pin_direction(PIN_VA_EN, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;
        embassy_time::Timer::after_millis(VA_RAIL_SETTLE_MS).await;
        Ok(())
    }

    async fn reset_codec(&mut self) -> Result<(), AudioPanelError> {
        self.io
            .write_pin(PIN_RST, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;

        embassy_time::Timer::after_millis(10).await;

        self.io
            .write_pin(PIN_RST, true)
            .await
            .map_err(AudioPanelError::IoConfig)?;

        embassy_time::Timer::after_millis(1).await;

        Ok(())
    }

    pub async fn set_dac_volume(&mut self, attenuation_half_db: u8) -> Result<(), AudioPanelError> {
        self.audio_codec
            .set_dac_volume(attenuation_half_db)
            .await
            .map_err(AudioPanelError::CodecSet)
    }

    async fn set_mute(&mut self, mute: bool) -> Result<(), AudioPanelError> {
        self.audio_codec
            .set_mute(mute)
            .await
            .map_err(AudioPanelError::CodecSet)
    }

    async fn set_hpf(&mut self, enabled: bool) -> Result<(), AudioPanelError> {
        self.audio_codec
            .set_hpf(enabled)
            .await
            .map_err(AudioPanelError::CodecSet)
    }

    async fn set_signal_detector_to_adc(&mut self) -> Result<(), AudioPanelError> {
        self.io
            .write_pin(PIN_SLCT, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;
        Ok(())
    }

    async fn set_signal_detector_to_dac(&mut self) -> Result<(), AudioPanelError> {
        self.io
            .write_pin(PIN_SLCT, true)
            .await
            .map_err(AudioPanelError::IoConfig)?;
        Ok(())
    }

    fn volume_to_attenuation(raw: i16) -> u8 {
        let pct = ((raw.max(0) as u32 * 100) / 1000).min(100);
        if pct == 0 {
            return 0xFF;
        }
        let atten_half_db = ((100 - pct) * 255) / 100;
        atten_half_db as u8
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn test_volume_to_attenuation_min() {
        assert_eq!(AudioPanel::volume_to_attenuation(0), 0xFF);
    }

    #[test]
    fn test_volume_to_attenuation_max() {
        assert_eq!(AudioPanel::volume_to_attenuation(1000), 0);
    }

    #[test]
    fn test_volume_to_attenuation_mid() {
        let atten = AudioPanel::volume_to_attenuation(500);
        assert!(atten > 100 && atten < 150);
    }

    #[test]
    fn test_volume_to_attenuation_quarter() {
        let atten = AudioPanel::volume_to_attenuation(250);
        assert!(atten > 170 && atten < 210);
    }

    #[test]
    fn test_volume_to_attenuation_negative() {
        assert_eq!(AudioPanel::volume_to_attenuation(-100), 0xFF);
    }

    #[test]
    fn test_volume_to_attenuation_over_max() {
        assert_eq!(AudioPanel::volume_to_attenuation(1500), 0);
    }
}
