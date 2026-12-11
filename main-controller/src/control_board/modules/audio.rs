use crate::runtime_stats::TaskId;

use common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_stm32::i2s::{ClockPolarity, Config, Format, Mode as I2sMode, Standard, I2S};
use embassy_stm32::interrupt::typelevel::Binding;
use embassy_stm32::spi::{self, CkPin, I2sSdPin, MckPin, TxDma, WsPin};
use embassy_stm32::time::Hertz;
use embassy_stm32::Peri;
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Timer};
use static_cell::ConstStaticCell;

use crate::app::audio_path_stats::AudioPathStats;
use crate::app::events::{AUDIO_BUFFER_SPEAKERS, MODE};
use crate::app::pcm_i2s::{hold_sample_to_stereo, mono_to_stereo_i2s};
use crate::app::speaker_path::STEREO_CHUNK;
use crate::app::types::{Mode, WarmUpPhase};
use crate::consts::AUDIO_BUFFER_SIZE;
use crate::static_zst::leak_zst;
use druzhba_macros::instrumented;

const DMA_SAMPLES: usize = STEREO_CHUNK * 2;
const CODEC_RAIL_SETTLE_MS: u64 = 80;

static TX_BUFFER: ConstStaticCell<[u32; DMA_SAMPLES]> = ConstStaticCell::new([0u32; DMA_SAMPLES]);
static STEREO_BUF: ConstStaticCell<[u32; STEREO_CHUNK]> =
    ConstStaticCell::new([0u32; STEREO_CHUNK]);

pub struct I2sStats;

impl I2sStats {
    pub fn underrun_count() -> u32 {
        AudioPathStats::i2s_underrun()
    }
}

/// The speaker I2S, opened only while a stream runs.
///
/// While the codec rail is off nothing may drive its lines (they back-feed the
/// rail through the codec's ESD diodes), so the driver is not kept alive across
/// StandBy: dropping it switches SPI2 off and hands every pin back as
/// disconnected, and `open` configures both again for the next stream.
pub trait SpeakerBus: Send {
    fn open<'a>(&'a mut self, dma_buf: &'a mut [u32]) -> I2S<'a, u32>;
}

/// Owns the SPI instance, the I2S pins and the TX DMA channel for `SpeakerBus`.
pub struct SpeakerI2s<T, Sd, Ws, Ck, Mck, D, Irq>
where
    T: spi::Instance,
    Sd: I2sSdPin<T>,
    Ws: WsPin<T>,
    Ck: CkPin<T>,
    Mck: MckPin<T>,
    D: TxDma<T>,
{
    spi: Peri<'static, T>,
    sd: Peri<'static, Sd>,
    ws: Peri<'static, Ws>,
    ck: Peri<'static, Ck>,
    mck: Peri<'static, Mck>,
    dma: Peri<'static, D>,
    irq: Irq,
}

impl<T, Sd, Ws, Ck, Mck, D, Irq> SpeakerI2s<T, Sd, Ws, Ck, Mck, D, Irq>
where
    T: spi::Instance,
    Sd: I2sSdPin<T>,
    Ws: WsPin<T>,
    Ck: CkPin<T>,
    Mck: MckPin<T>,
    D: TxDma<T>,
    Irq: Binding<D::Interrupt, embassy_stm32::dma::InterruptHandler<D>> + Copy + Send + 'static,
{
    pub fn new(
        spi: Peri<'static, T>,
        sd: Peri<'static, Sd>,
        ws: Peri<'static, Ws>,
        ck: Peri<'static, Ck>,
        mck: Peri<'static, Mck>,
        dma: Peri<'static, D>,
        irq: Irq,
    ) -> Self {
        Self { spi, sd, ws, ck, mck, dma, irq }
    }
}

impl<T, Sd, Ws, Ck, Mck, D, Irq> SpeakerBus for SpeakerI2s<T, Sd, Ws, Ck, Mck, D, Irq>
where
    T: spi::Instance,
    Sd: I2sSdPin<T>,
    Ws: WsPin<T>,
    Ck: CkPin<T>,
    Mck: MckPin<T>,
    D: TxDma<T>,
    Irq: Binding<D::Interrupt, embassy_stm32::dma::InterruptHandler<D>> + Copy + Send + 'static,
    Self: Send,
{
    fn open<'a>(&'a mut self, dma_buf: &'a mut [u32]) -> I2S<'a, u32> {
        let mut config = Config::default();
        config.frequency = Hertz(48_000);
        config.mode = I2sMode::Master;
        config.standard = Standard::Philips;
        config.format = Format::Data24Channel32;
        config.clock_polarity = ClockPolarity::IdleLow;
        config.master_clock = true;

        I2S::new_txonly(
            self.spi.reborrow(),
            self.sd.reborrow(),
            self.ws.reborrow(),
            self.ck.reborrow(),
            self.mck.reborrow(),
            self.dma.reborrow(),
            dma_buf,
            self.irq,
            config,
        )
    }
}

#[derive(Debug, defmt::Format)]
pub enum AudioError {}

#[druzhba_macros::module(error = AudioError)]
pub struct ControlBoardAudio {
    bus: Option<&'static mut dyn SpeakerBus>,

    #[dep(MODE)]
    mode: Mode,
}

impl ControlBoardAudio {
    pub fn new<T, Sd, Ws, Ck, Mck, D, Irq>(
        spi: Peri<'static, T>,
        sd: Peri<'static, Sd>,
        ws: Peri<'static, Ws>,
        ck: Peri<'static, Ck>,
        mck: Peri<'static, Mck>,
        dma: Peri<'static, D>,
        irq: Irq,
    ) -> Self
    where
        T: spi::Instance + Send,
        Sd: I2sSdPin<T> + Send,
        Ws: WsPin<T> + Send,
        Ck: CkPin<T> + Send,
        Mck: MckPin<T> + Send,
        D: TxDma<T> + Send,
        Irq: Binding<D::Interrupt, embassy_stm32::dma::InterruptHandler<D>> + Copy + Send + 'static,
    {
        let bus = leak_zst(SpeakerI2s::new(spi, sd, ws, ck, mck, dma, irq));
        Self {
            bus: Some(bus),
            mode: Mode::Booting,
        }
    }

    fn stream_enabled(&self) -> bool {
        crate::app::sample_player::poll_error_chime();
        // The codec rail is off in StandBy and Booting: no queued sound may
        // keep the bus open there. The queue itself is left alone, since this
        // module can still see StandBy after WarmUp has already queued the
        // startup melody.
        if matches!(self.mode, Mode::StandBy | Mode::Booting) {
            return false;
        }
        matches!(
            self.mode,
            Mode::WarmUp(WarmUpPhase::Init) | Mode::Rx | Mode::Tx | Mode::CoolDown
        ) || crate::app::sample_player::stream_keepalive()
    }

    async fn update(&mut self, _change: ControlBoardAudioDepChange) -> Result<(), AudioError> {
        Ok(())
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(mutex: &'static Mutex<PlatformMutex, Self>, spawner: SendSpawner) {
        match audio_i2s_speakers_task(mutex, TX_BUFFER.take(), STEREO_BUF.take()) {
            Ok(token) => spawner.spawn(token),
            Err(_) => common::log_error!(mod: "SpkI2s", "spawn I2S task failed"),
        }
    }
}

/// Opens the bus when the mode needs sound and drops it when it no longer
/// does, the way the display init task wakes and sleeps the displays.
#[cfg(target_os = "none")]
#[instrumented(TaskId::AudioI2sSpeakers)]
#[embassy_executor::task]
async fn audio_i2s_speakers_task(
    audio: &'static Mutex<PlatformMutex, ControlBoardAudio>,
    dma_buf: &'static mut [u32; DMA_SAMPLES],
    stereo: &'static mut [u32; STEREO_CHUNK],
) {
    let Some(bus) = audio.lock().await.bus.take() else {
        common::log_error!(mod: "SpkI2s", "speaker bus unavailable");
        return;
    };
    common::log_info!(mod: "SpkI2s", "I2S closed (codec rail off in standby)");
    let mut last_sample = 32768u16;

    loop {
        while !audio.lock().await.stream_enabled() {
            Timer::after(Duration::from_millis(20)).await;
        }

        Timer::after(Duration::from_millis(CODEC_RAIL_SETTLE_MS)).await;
        if !audio.lock().await.stream_enabled() {
            continue;
        }

        hold_sample_to_stereo(last_sample, stereo);
        for half in dma_buf.chunks_exact_mut(STEREO_CHUNK) {
            half.copy_from_slice(stereo);
        }
        let mut i2s = bus.open(dma_buf);
        i2s.start();
        crate::app::sample_player::set_sink_live(true);
        common::log_info!(mod: "SpkI2s", "I2S open");

        while audio.lock().await.stream_enabled() {
            match AUDIO_BUFFER_SPEAKERS.try_receive() {
                Ok(b) => {
                    last_sample = b[AUDIO_BUFFER_SIZE - 1];
                    AudioPathStats::note_i2s_recv(&b);
                    mono_to_stereo_i2s(&b, stereo);
                }
                Err(_) => {
                    AudioPathStats::note_i2s_underrun();
                    hold_sample_to_stereo(last_sample, stereo);
                }
            }

            if i2s.write(stereo).await.is_err() {
                // Reopen from scratch rather than patching a broken stream.
                AudioPathStats::note_i2s_write_fail();
                AudioPathStats::note_i2s_restart();
                common::log_error!(mod: "SpkI2s", "write ERR, reopen");
                break;
            }
            AudioPathStats::note_i2s_write_ok();
        }

        crate::app::sample_player::set_sink_live(false);
        drop(i2s);
        if !crate::app::sample_player::stream_keepalive() {
            crate::app::sample_player::cancel();
        }
        common::log_info!(mod: "SpkI2s", "I2S closed");
    }
}
