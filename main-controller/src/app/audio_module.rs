use crate::runtime_stats::TaskId;
use core::sync::atomic::{AtomicPtr, Ordering};

use crate::app::audio_frames::{AdcFrame, AudioFrames, PcmFrame};
use crate::app::cordic_math::CordicMutex;
use crate::app::dsp_module::DspModule;
use crate::app::events::{
    AUDIO_BUFFER_SPEAKERS, COMPRESSION_METER, FRONT_PANEL_PCM_OUT, MODE, MODE_CMD, SWEEP_DATA,
    USB_AUDIO_RX, WATERFALL_LINE, WATERFALL_SPAN,
};
use crate::app::mixer_module::MixerModule;
use crate::app::tasks::arbiters::{
    mode::ModeCommand,
    scan::{ScanCommand, SCAN_CMD},
};
use crate::app::tone_module::ToneModule;
use crate::app::types::{Mode, WaterfallLine, WATERFALL_BINS};
use crate::consts::{ADC_BUFFER_SIZE, AUDIO_BUFFER_SIZE};
use crate::dsp::types::FftResult;
use crate::main_board::events::CURRENT_RSSI2;
use crate::main_board::types::RssiDbm;
use common::PlatformMutex;
use druzhba_macros::instrumented;
use embassy_stm32::peripherals::FMAC;
use embassy_stm32::Peri;
use embassy_sync::mutex::Mutex;

const DEFAULT_SPAN_HZ: u32 = 100_000;
const IF_BW_HZ: u32 = 50_000;
static SILENCE_AUDIO: [u16; AUDIO_BUFFER_SIZE] = [32768; AUDIO_BUFFER_SIZE];
static SILENCE_ADC: AdcFrame = [0u32; crate::consts::ADC_BUFFER_SIZE];

#[cfg(target_os = "none")]
static TONE_MTX: AtomicPtr<Mutex<PlatformMutex, ToneModule>> =
    AtomicPtr::new(core::ptr::null_mut());
#[cfg(target_os = "none")]
static MIXER_MTX: AtomicPtr<Mutex<PlatformMutex, MixerModule>> =
    AtomicPtr::new(core::ptr::null_mut());
#[cfg(target_os = "none")]
static DSP_MTX: AtomicPtr<Mutex<PlatformMutex, DspModule>> =
    AtomicPtr::new(core::ptr::null_mut());

#[cfg(target_os = "none")]
pub(crate) fn attach_tone(mutex: &'static Mutex<PlatformMutex, ToneModule>) {
    TONE_MTX.store(mutex as *const _ as *mut _, Ordering::Release);
}

#[cfg(target_os = "none")]
pub(crate) fn attach_mixer(mutex: &'static Mutex<PlatformMutex, MixerModule>) {
    MIXER_MTX.store(mutex as *const _ as *mut _, Ordering::Release);
}

#[cfg(target_os = "none")]
pub(crate) fn attach_dsp(mutex: &'static Mutex<PlatformMutex, DspModule>) {
    DSP_MTX.store(mutex as *const _ as *mut _, Ordering::Release);
}

#[cfg(target_os = "none")]
fn tone_mtx() -> &'static Mutex<PlatformMutex, ToneModule> {
    let p = TONE_MTX.load(Ordering::Acquire);
    if p.is_null() {
        panic!("tone not attached");
    }
    unsafe { &*p }
}

#[cfg(target_os = "none")]
fn mixer_mtx() -> &'static Mutex<PlatformMutex, MixerModule> {
    let p = MIXER_MTX.load(Ordering::Acquire);
    if p.is_null() {
        panic!("mixer not attached");
    }
    unsafe { &*p }
}

#[cfg(target_os = "none")]
fn dsp_mtx() -> &'static Mutex<PlatformMutex, DspModule> {
    let p = DSP_MTX.load(Ordering::Acquire);
    if p.is_null() {
        panic!("dsp not attached");
    }
    unsafe { &*p }
}

#[derive(Debug, defmt::Format)]
pub enum AudioError {}

pub struct AudioBlockOut {
    pub vox_transition: Option<bool>,
    pub speakers: [u16; AUDIO_BUFFER_SIZE],
}

#[druzhba_macros::module(error = AudioError)]
pub struct Audio {
    #[submodule]
    pub tone: ToneModule,
    #[submodule]
    pub mixer: MixerModule,
    #[submodule]
    pub dsp: DspModule,

    #[dep(MODE)]
    pub mode: Mode,
    #[dep(WATERFALL_SPAN)]
    pub waterfall_span: u32,
    #[dep(SWEEP_DATA)]
    pub sweep_data: WaterfallLine,

    fft_div: u8,
}

impl Audio {
    pub fn new(cordic: &'static CordicMutex, fmac_peri: Peri<'static, FMAC>) -> Self {
        Self {
            tone: Some(ToneModule::new(cordic)),
            mixer: Some(MixerModule::new(cordic)),
            dsp: Some(DspModule::new(cordic, fmac_peri)),
            mode: Mode::Booting,
            waterfall_span: DEFAULT_SPAN_HZ,
            sweep_data: WaterfallLine::new(),
            fft_div: 0,
        }
    }

    fn span_hz(&self) -> u32 {
        if self.waterfall_span == 0 {
            DEFAULT_SPAN_HZ.max(IF_BW_HZ)
        } else {
            self.waterfall_span.max(IF_BW_HZ)
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        mutex: &'static Mutex<PlatformMutex, Self>,
        spawner: embassy_executor::SendSpawner,
    ) {
        match audio_pipeline_task(mutex) {
            Ok(token) => {
                spawner.spawn(token);
                common::log_info!(mod: "DspMix", "pipeline spawned");
            }
            Err(_) => common::log_error!(mod: "DspMix", "pipeline spawn FAILED"),
        }
    }


    async fn update(&mut self, _change: AudioDepChange) -> Result<(), AudioError> {
        Ok(())
    }

    #[cfg(target_os = "none")]
    pub async fn process_block(
        this: &'static Mutex<PlatformMutex, Self>,
        adc: &AdcFrame,
        mic: &PcmFrame,
        usb_tx: Option<&PcmFrame>,
    ) -> AudioBlockOut {
        let (transmitting, span, sweep_bins, do_fft) = {
            let mut a = this.lock().await;
            a.fft_div = a.fft_div.wrapping_add(1);
            let do_fft = a.fft_div & 0x07 == 0;
            (
                a.mode == Mode::Tx,
                a.span_hz(),
                a.sweep_data.bins,
                do_fft,
            )
        };

        let mut generator = [32768u16; AUDIO_BUFFER_SIZE];
        if !crate::app::sample_player::drive(&mut generator) {
            let mut tone = tone_mtx().lock().await;
            generator = tone.next_buffer();
        }

        {
            let silent = Self::adc_is_silent(adc);
            if silent {
                CURRENT_RSSI2.sender().send(RssiDbm { dbm: -120 });
                let mut mixer = mixer_mtx().lock().await;
                mixer.set_buffer_rx(&SILENCE_AUDIO);
                mixer.set_buffer_generator(&generator);
                mixer.set_buffer_mic(mic);
                if let Some(usb) = usb_tx {
                    mixer.set_buffer_usb_tx(usb);
                }
            } else {
                let mut rx = [0u16; AUDIO_BUFFER_SIZE];
                {
                    let mut dsp = dsp_mtx().lock().await;
                    if do_fft {
                        let fft_result = dsp.process_rx_with_fft(adc, &mut rx);
                        Self::emit_composite_waterfall(&fft_result, &sweep_bins, span);
                    } else {
                        dsp.process_rx(adc, &mut rx);
                    }
                    let peak_dbfs = Self::adc_peak_dbfs(adc);
                    let _agc = dsp.process_adc_peak(peak_dbfs);
                    let dbm = dsp.smeter_dbm();
                    CURRENT_RSSI2.sender().send(RssiDbm { dbm: dbm as i8 });
                }
                let mut mixer = mixer_mtx().lock().await;
                mixer.set_buffer_rx(&rx);
                mixer.set_buffer_generator(&generator);
                mixer.set_buffer_mic(mic);
                if let Some(usb) = usb_tx {
                    mixer.set_buffer_usb_tx(usb);
                }
            }
        }

        // The RX DSP stage (DDC, selectivity FIR, demod, FFT) and the mixer stage
        // (NR, notch, EQ) are each several ms; one poll for both held the app
        // executor long enough to overrun the speaker I2S ring and time out I2C
        // transfers waiting behind it. Let them run between the stages.
        embassy_futures::yield_now().await;

        let (vox_transition, speakers, tx_pcm) = {
            let mut mixer = mixer_mtx().lock().await;
            let vox_transition = mixer.process_vox();
            mixer.mix_full();
            COMPRESSION_METER.sender().send(mixer.gain_reduction());
            Self::push_audio(&FRONT_PANEL_PCM_OUT, mixer.buffer_front_panel());
            Self::push_audio(&USB_AUDIO_RX, mixer.buffer_usb_rx());
            let speakers = *mixer.buffer_speakers();
            let tx_pcm = if transmitting {
                Some(*mixer.buffer_tx())
            } else {
                None
            };
            (vox_transition, speakers, tx_pcm)
        };

        if let Some(tx_pcm) = tx_pcm {
            if let Some(mut tx_slot) = AudioFrames::adc_tx_sender().try_send() {
                tx_slot.fill(0);
                {
                    let mut dsp = dsp_mtx().lock().await;
                    dsp.process_tx(&tx_pcm, &mut *tx_slot);
                }
                tx_slot.send_done();
            }
        }

        AudioBlockOut {
            vox_transition,
            speakers,
        }
    }

    fn push_audio<const N: usize>(
        ch: &embassy_sync::channel::Channel<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], N>,
        buf: &[u16; AUDIO_BUFFER_SIZE],
    ) {
        if ch.try_send(*buf).is_err() {
            match ch.try_receive() {
                Ok(_) => {
                    let _ = ch.try_send(*buf);
                }
                Err(_) => {
                    let _ = ch.try_send(*buf);
                }
            }
        }
    }

    async fn push_speakers(buf: &[u16; AUDIO_BUFFER_SIZE]) {
        use embassy_futures::select::{select, Either};
        use embassy_time::{Duration, Timer};

        if AUDIO_BUFFER_SPEAKERS.try_send(*buf).is_ok() {
            crate::app::audio_path_stats::AudioPathStats::note_spk_sent(buf);
            return;
        }

        if !crate::app::sample_player::sink_live() {
            match AUDIO_BUFFER_SPEAKERS.try_receive() {
                Ok(_) => {
                    if AUDIO_BUFFER_SPEAKERS.try_send(*buf).is_ok() {
                        crate::app::audio_path_stats::AudioPathStats::note_spk_sent(buf);
                    } else {
                        crate::app::audio_path_stats::AudioPathStats::note_spk_drop(buf);
                    }
                }
                Err(_) => crate::app::audio_path_stats::AudioPathStats::note_spk_drop(buf),
            }
            return;
        }

        match select(
            AUDIO_BUFFER_SPEAKERS.send(*buf),
            Timer::after(Duration::from_millis(30)),
        )
        .await
        {
            Either::First(()) => {
                crate::app::audio_path_stats::AudioPathStats::note_spk_sent(buf);
            }
            Either::Second(_) => {
                let _ = AUDIO_BUFFER_SPEAKERS.try_receive();
                if AUDIO_BUFFER_SPEAKERS.try_send(*buf).is_ok() {
                    crate::app::audio_path_stats::AudioPathStats::note_spk_sent(buf);
                } else {
                    crate::app::audio_path_stats::AudioPathStats::note_spk_drop(buf);
                }
            }
        }
    }

    fn adc_is_silent(adc_buffer: &[u32; ADC_BUFFER_SIZE]) -> bool {
        const THRESHOLD: i32 = 48;
        let mono_samples = ADC_BUFFER_SIZE / 2;
        let mut i = 0;
        while i < mono_samples {
            let raw = adc_buffer[i * 2];
            let signed_24 = ((raw << 8) as i32) >> 8;
            if signed_24.unsigned_abs() > THRESHOLD as u32 {
                return false;
            }
            i += 1;
        }
        true
    }

    fn adc_peak_dbfs(adc_buffer: &[u32; ADC_BUFFER_SIZE]) -> f32 {
        let mut max_abs: i32 = 0;
        let mono_samples = ADC_BUFFER_SIZE / 2;
        for frame in 0..mono_samples {
            let raw = adc_buffer[frame * 2];
            let signed_24 = ((raw << 8) as i32) >> 8;
            let abs = if signed_24 < 0 { -signed_24 } else { signed_24 };
            if abs > max_abs {
                max_abs = abs;
            }
        }
        if max_abs == 0 {
            return -120.0;
        }
        let normalized = max_abs as f32 / 8_388_607.0;
        20.0 * libm::log10f(normalized)
    }

    fn emit_composite_waterfall(
        fft: &FftResult,
        sweep_cache: &[i8; WATERFALL_BINS],
        span_hz: u32,
    ) {
        const IF_LOW_BIN: usize = 133;
        const IF_HIGH_BIN: usize = 400;
        const IF_FFT_SPAN: usize = IF_HIGH_BIN - IF_LOW_BIN;

        let live_width = if span_hz <= IF_BW_HZ {
            WATERFALL_BINS
        } else {
            ((IF_BW_HZ as usize * WATERFALL_BINS) / span_hz as usize).max(1)
        };
        let live_start = (WATERFALL_BINS - live_width) / 2;
        let live_end = live_start + live_width;

        let mut line = WaterfallLine::new();
        for i in 0..WATERFALL_BINS {
            line.bins[i] = sweep_cache[i];
        }
        for i in live_start..live_end {
            let fft_pos = i - live_start;
            let src_bin = IF_LOW_BIN + (fft_pos * IF_FFT_SPAN) / live_width;
            if src_bin < IF_HIGH_BIN {
                line.bins[i] = fft.bins[src_bin].clamp(-127.0, 127.0) as i8;
            }
        }
        line.live_start = live_start as u8;
        line.live_end = live_end as u8;
        line.complete = true;
        WATERFALL_LINE.sender().send(line);
    }
}

#[cfg(target_os = "none")]
#[instrumented(TaskId::Audio)]
#[embassy_executor::task]
async fn audio_pipeline_task(audio: &'static Mutex<PlatformMutex, Audio>) {
    use embassy_futures::select::{select, Either};

    let adc_rx = AudioFrames::adc_rx_receiver();
    let mic_rx = AudioFrames::mic_receiver();
    let usb_tx_rx = AudioFrames::usb_tx_receiver();

    loop {
        if !crate::app::sample_player::sink_live() {
            match select(
                adc_rx.receive(),
                crate::app::sample_player::wait_sink_live(),
            )
            .await
            {
                Either::First(slot) => {
                    let mic_slot = mic_rx.try_receive();
                    let usb_slot = usb_tx_rx.try_receive();
                    let mic_ref = mic_slot.as_ref().map(|s| &**s).unwrap_or(&SILENCE_AUDIO);
                    let usb_ref = usb_slot.as_ref().map(|s| &**s);
                    let out = Audio::process_block(audio, &*slot, mic_ref, usb_ref).await;
                    slot.receive_done();
                    if let Some(s) = mic_slot {
                        s.receive_done();
                    }
                    if let Some(s) = usb_slot {
                        s.receive_done();
                    }
                    Audio::push_speakers(&out.speakers).await;
                    if let Some(activate) = out.vox_transition {
                        if activate {
                            MODE_CMD.signal(ModeCommand::VoxActivate);
                            SCAN_CMD.signal(ScanCommand::Stop);
                        } else {
                            MODE_CMD.signal(ModeCommand::VoxDeactivate);
                        }
                    }
                }
                Either::Second(()) => {}
            }
            continue;
        }

        let adc_slot = adc_rx.try_receive();
        let mic_slot = mic_rx.try_receive();
        let usb_slot = usb_tx_rx.try_receive();
        let adc_ref = adc_slot.as_ref().map(|s| &**s).unwrap_or(&SILENCE_ADC);
        let mic_ref = mic_slot.as_ref().map(|s| &**s).unwrap_or(&SILENCE_AUDIO);
        let usb_ref = usb_slot.as_ref().map(|s| &**s);

        let out = Audio::process_block(audio, adc_ref, mic_ref, usb_ref).await;
        if let Some(s) = adc_slot {
            s.receive_done();
        }
        if let Some(s) = mic_slot {
            s.receive_done();
        }
        if let Some(s) = usb_slot {
            s.receive_done();
        }

        Audio::push_speakers(&out.speakers).await;

        if let Some(activate) = out.vox_transition {
            if activate {
                MODE_CMD.signal(ModeCommand::VoxActivate);
                SCAN_CMD.signal(ScanCommand::Stop);
            } else {
                MODE_CMD.signal(ModeCommand::VoxDeactivate);
            }
        }
    }
}
