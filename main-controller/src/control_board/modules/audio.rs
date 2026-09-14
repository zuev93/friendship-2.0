use crate::runtime_stats::TaskId;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

use common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_stm32::i2s::{ClockPolarity, Config, Format, Mode as I2sMode, Standard, I2S};
use embassy_stm32::spi::{self, CkPin, I2sSdPin, MckPin, TxDma, WsPin};
use embassy_stm32::time::Hertz;
use embassy_stm32::Peri;
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Timer};
use static_cell::ConstStaticCell;
use static_cell::StaticCell;

use crate::app::audio_path_stats::AudioPathStats;
use crate::app::events::{AUDIO_BUFFER_SPEAKERS, MODE};
use crate::app::pcm_i2s::{hold_sample_to_stereo, mono_to_stereo_i2s};
use crate::app::speaker_path::STEREO_CHUNK;
use crate::app::types::Mode;
use crate::consts::AUDIO_BUFFER_SIZE;
use druzhba_macros::instrumented;

const DMA_SAMPLES: usize = STEREO_CHUNK * 2;
const CODEC_RAIL_SETTLE_MS: u64 = 80;
const I2S_DMA_CH: usize = 0;

static TX_BUFFER: ConstStaticCell<[u32; DMA_SAMPLES]> = ConstStaticCell::new([0u32; DMA_SAMPLES]);
static STEREO_BUF: ConstStaticCell<[u32; STEREO_CHUNK]> =
    ConstStaticCell::new([0u32; STEREO_CHUNK]);
static AUDIO_I2S: StaticCell<Mutex<PlatformMutex, I2S<'static, u32>>> = StaticCell::new();
static I2S_BUS_PTR: AtomicPtr<Mutex<PlatformMutex, I2S<'static, u32>>> =
    AtomicPtr::new(core::ptr::null_mut());
static STAT_TICK: AtomicU32 = AtomicU32::new(0);

pub struct I2sStats;

impl I2sStats {
    pub fn underrun_count() -> u32 {
        AudioPathStats::i2s_underrun()
    }
}

#[derive(Debug, defmt::Format)]
pub enum AudioError {}

#[druzhba_macros::module(error = AudioError)]
pub struct ControlBoardAudio {
    #[dep(MODE)]
    mode: Mode,
}

impl ControlBoardAudio {
    pub fn new<T: spi::Instance, D1: TxDma<T>>(
        spi_peri: Peri<'static, T>,
        txsd: Peri<'static, impl I2sSdPin<T>>,
        ws: Peri<'static, impl WsPin<T>>,
        ck: Peri<'static, impl CkPin<T>>,
        mck: Peri<'static, impl MckPin<T>>,
        txdma: Peri<'static, D1>,
        txdma_irq: impl embassy_stm32::interrupt::typelevel::Binding<
                D1::Interrupt,
                embassy_stm32::dma::InterruptHandler<D1>,
            > + 'static,
    ) -> Self {
        let mut config = Config::default();
        config.frequency = Hertz(48_000);
        config.mode = I2sMode::Master;
        config.standard = Standard::Philips;
        config.format = Format::Data24Channel32;
        config.clock_polarity = ClockPolarity::IdleLow;
        config.master_clock = true;

        let tx_buffer = TX_BUFFER.take();
        let i2s = I2S::new_txonly(
            spi_peri, txsd, ws, ck, mck, txdma, tx_buffer, txdma_irq, config,
        );
        let i2s = AUDIO_I2S.init(Mutex::new(i2s));
        I2S_BUS_PTR.store(
            i2s as *const Mutex<PlatformMutex, I2S<'static, u32>> as *mut _,
            Ordering::Release,
        );

        Self {
            mode: Mode::Booting,
        }
    }

    fn i2s_bus() -> &'static Mutex<PlatformMutex, I2S<'static, u32>> {
        let p = I2S_BUS_PTR.load(Ordering::Acquire);
        if p.is_null() {
            panic!("I2S bus null");
        }
        unsafe { &*p }
    }

    fn stream_enabled(&self) -> bool {
        crate::app::sample_player::poll_error_chime();
        matches!(
            self.mode,
            Mode::WarmUp | Mode::Rx | Mode::Tx | Mode::CoolDown
        ) || crate::app::sample_player::stream_keepalive()
    }


    async fn update(&mut self, _change: ControlBoardAudioDepChange) -> Result<(), AudioError> {
        Ok(())
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(mutex: &'static Mutex<PlatformMutex, Self>, spawner: SendSpawner) {
        let i2s = Self::i2s_bus();
        let stereo = STEREO_BUF.take();
        match audio_i2s_speakers_task(mutex, i2s, stereo) {
            Ok(token) => spawner.spawn(token),
            Err(_) => common::log_error!(mod: "SpkI2s", "spawn I2S task failed"),
        }
    }

    #[cfg(target_os = "none")]
    fn force_hw_stop() {
        let dma_ch = embassy_stm32::pac::GPDMA2.ch(I2S_DMA_CH);
        dma_ch.cr().modify(|w| w.set_susp(true));
        for _ in 0..10_000 {
            let sr = dma_ch.sr().read();
            if sr.suspf() || sr.idlef() {
                break;
            }
            cortex_m::asm::nop();
        }
        dma_ch.cr().modify(|w| {
            w.set_en(false);
            w.set_susp(false);
        });

        let spi = embassy_stm32::pac::SPI2;
        spi.cfg1().modify(|w| w.set_txdmaen(false));
        spi.cr1().modify(|w| w.set_csusp(true));
        for _ in 0..10_000 {
            if !spi.cr1().read().cstart() {
                break;
            }
            cortex_m::asm::nop();
        }
        spi.cr1().modify(|w| {
            w.set_spe(false);
            w.set_csusp(false);
        });
        spi.i2scfgr().modify(|w| w.set_mckoe(false));
    }

    #[cfg(target_os = "none")]
    fn enable_mck() {
        embassy_stm32::pac::SPI2
            .i2scfgr()
            .modify(|w| w.set_mckoe(true));
    }

    #[cfg(target_os = "none")]
    fn stop_bus(bus: &mut I2S<'static, u32>) {
        Self::force_hw_stop();
        bus.clear();
        crate::app::sample_player::set_sink_live(false);
    }

    #[cfg(target_os = "none")]
    async fn start_bus(
        bus: &mut I2S<'static, u32>,
        stereo: &mut [u32; STEREO_CHUNK],
        last_sample: u16,
    ) -> bool {
        Self::enable_mck();
        bus.start();
        hold_sample_to_stereo(last_sample, stereo);
        match bus.write(stereo).await {
            Ok(()) => true,
            Err(_) => {
                Self::stop_bus(bus);
                false
            }
        }
    }

    #[cfg(target_os = "none")]
    async fn recover_bus(
        bus: &mut I2S<'static, u32>,
        stereo: &mut [u32; STEREO_CHUNK],
        last_sample: u16,
    ) -> bool {
        Self::stop_bus(bus);
        let ok = Self::start_bus(bus, stereo, last_sample).await;
        if ok {
            crate::app::sample_player::set_sink_live(true);
            AudioPathStats::note_i2s_restart();
        }
        ok
    }
}

#[cfg(target_os = "none")]
#[instrumented(TaskId::AudioI2sSpeakers)]
#[embassy_executor::task]
async fn audio_i2s_speakers_task(
    audio: &'static Mutex<PlatformMutex, ControlBoardAudio>,
    i2s: &'static Mutex<PlatformMutex, I2S<'static, u32>>,
    stereo: &'static mut [u32; STEREO_CHUNK],
) {
    common::log_info!(mod: "SpkI2s", "I2S task idle (codec rail off in standby)");
    let mut last_sample = 32768u16;

    loop {
        loop {
            if audio.lock().await.stream_enabled() {
                break;
            }
            Timer::after(Duration::from_millis(20)).await;
        }

        common::log_info!(mod: "SpkI2s", "stream armed — settle codec rail");
        Timer::after(Duration::from_millis(CODEC_RAIL_SETTLE_MS)).await;
        if !audio.lock().await.stream_enabled() {
            continue;
        }

        {
            let mut bus = i2s.lock().await;
            if !ControlBoardAudio::start_bus(&mut bus, stereo, last_sample).await {
                common::log_error!(mod: "SpkI2s", "I2S start failed");
                crate::app::sample_player::set_sink_live(false);
                Timer::after(Duration::from_millis(50)).await;
                continue;
            }
        }
        crate::app::sample_player::set_sink_live(true);
        common::log_info!(mod: "SpkI2s", "I2S start");

        loop {
            if !audio.lock().await.stream_enabled() {
                break;
            }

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

            let write_ok = {
                let mut bus = i2s.lock().await;
                match bus.write(stereo).await {
                    Ok(()) => true,
                    Err(_) => {
                        AudioPathStats::note_i2s_write_fail();
                        common::log_error!(mod: "SpkI2s", "write ERR — recover");
                        ControlBoardAudio::recover_bus(&mut bus, stereo, last_sample).await
                    }
                }
            };

            if !write_ok {
                common::log_error!(mod: "SpkI2s", "I2S recover failed — resettle");
                break;
            }

            AudioPathStats::note_i2s_write_ok();
            let n = STAT_TICK.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            if n <= 8 || n % 94 == 0 {
                common::log_info!(
                    mod: "AudioPath",
                    "n={} sent={} recv={} underrun={} drop={} rest={}",
                    n,
                    AudioPathStats::spk_sent(),
                    AudioPathStats::i2s_recv(),
                    AudioPathStats::i2s_underrun(),
                    AudioPathStats::spk_drop(),
                    AudioPathStats::i2s_restart()
                );
            }
        }

        crate::app::sample_player::set_sink_live(false);
        common::log_info!(mod: "SpkI2s", "I2S stop (SPE=0 MCKOE=0)");
        {
            let mut bus = i2s.lock().await;
            ControlBoardAudio::stop_bus(&mut bus);
        }
        if !crate::app::sample_player::stream_keepalive() {
            crate::app::sample_player::cancel();
        }
        common::log_info!(mod: "SpkI2s", "I2S stopped");
    }
}
