#[cfg(target_os = "none")]
use common::PlatformMutex;
#[cfg(target_os = "none")]
use embassy_sync::mutex::Mutex;

use crate::app::cordic_math::{with_cordic, CordicMath, CordicMutex};
use crate::app::events::{
    ANF_ENABLED, COMPRESSION, NR_ENABLED, NR_LEVEL, RX_EQ_ENABLED, RX_EQ_HIGH, RX_EQ_LOW,
    RX_EQ_MID, SQUELCH, TRANSMIT_MODE, TX_EQ_ENABLED, TX_EQ_HIGH, TX_EQ_LOW, TX_EQ_MID, VOLUME,
    VOX_ANTI_TRIP, VOX_DELAY, VOX_ENABLED, VOX_GAIN,
};
use crate::app::mixer_pcm;
use crate::app::spectral_nr::SpectralNr;
use crate::app::types::{
    Compression, EqGain, NrLevel, Squelch, TransmitMode, Volume, VoxAntiTrip, VoxDelay, VoxGain,
};
use crate::app::vox::VoxProcessor;
use crate::consts::AUDIO_BUFFER_SIZE;
use crate::front_panel::events::HEADPHONES_CONNECTED;
use crate::main_board::events::CURRENT_RSSI2;
use crate::main_board::types::RssiDbm;


const ANF_TAPS: usize = 48;
const ANF_DELAY: usize = 8;
const SAMPLE_RATE: f32 = 48000.0;

#[derive(Copy, Clone)]
struct Gains {
    rx_to_fp: u8,
    gen_to_fp: u8,
    rx_to_spk: u8,
    gen_to_spk: u8,
    mic_to_tx: u8,
    gen_to_tx: u8,
}

const GAINS: Gains = Gains {
    rx_to_fp: 255,
    gen_to_fp: 255,
    rx_to_spk: 255,
    gen_to_spk: 255,
    mic_to_tx: 255,
    gen_to_tx: 255,
};

const ATTACK_COEFF: u32 = 128;
const RELEASE_COEFF: u32 = 8;
const NOISE_FLOOR: u32 = 400;

#[derive(Copy, Clone)]
struct BiquadState {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl BiquadState {
    const fn zero() -> Self {
        Self {
            b0: 0.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

#[derive(Debug, defmt::Format)]
pub enum MixerModuleError {}

#[druzhba_macros::module(error = MixerModuleError)]
pub struct MixerModule {
    headphones_connected: bool,
    squelch_open: bool,
    squelch_threshold_dbm: i8,
    gains: Gains,
    compression_level: i16,
    envelope: u32,
    gain_reduction: u8,
    nr_enabled: bool,
    spectral_nr: SpectralNr,
    usb_tx_active: bool,
    usb_tx_timeout: u16,
    anf_enabled: bool,
    anf_weights: [f32; ANF_TAPS],
    anf_history: [f32; ANF_TAPS + ANF_DELAY],
    anf_hist_idx: usize,
    tx_eq_enabled: bool,
    tx_eq_low_db: i8,
    tx_eq_mid_db: i8,
    tx_eq_high_db: i8,
    tx_eq_biquads: [BiquadState; 3],
    rx_eq_enabled: bool,
    rx_eq_low_db: i8,
    rx_eq_mid_db: i8,
    rx_eq_high_db: i8,
    rx_eq_biquads: [BiquadState; 3],
    cordic: &'static CordicMutex,
    vox: VoxProcessor,

    #[dep(VOLUME)]
    pub volume: Volume,
    #[dep(HEADPHONES_CONNECTED)]
    headphones_connected_dep: bool,
    #[dep(SQUELCH)]
    squelch: Squelch,
    #[dep(CURRENT_RSSI2)]
    rssi: RssiDbm,
    #[dep(COMPRESSION)]
    compression: Compression,
    #[dep(NR_ENABLED)]
    nr_enabled_dep: bool,
    #[dep(NR_LEVEL)]
    nr_level: NrLevel,
    #[dep(ANF_ENABLED)]
    anf_enabled_dep: bool,
    #[dep(TX_EQ_ENABLED)]
    tx_eq_enabled_dep: bool,
    #[dep(TX_EQ_LOW)]
    tx_eq_low: EqGain,
    #[dep(TX_EQ_MID)]
    tx_eq_mid: EqGain,
    #[dep(TX_EQ_HIGH)]
    tx_eq_high: EqGain,
    #[dep(RX_EQ_ENABLED)]
    rx_eq_enabled_dep: bool,
    #[dep(RX_EQ_LOW)]
    rx_eq_low: EqGain,
    #[dep(RX_EQ_MID)]
    rx_eq_mid: EqGain,
    #[dep(RX_EQ_HIGH)]
    rx_eq_high: EqGain,
    #[dep(VOX_ENABLED)]
    vox_enabled: bool,
    #[dep(VOX_GAIN)]
    vox_gain: VoxGain,
    #[dep(VOX_DELAY)]
    vox_delay: VoxDelay,
    #[dep(VOX_ANTI_TRIP)]
    vox_anti_trip: VoxAntiTrip,
    #[dep(TRANSMIT_MODE)]
    transmit_mode: TransmitMode,
}

impl MixerModule {
    pub fn new(cordic: &'static CordicMutex) -> Self {
        Self {
            headphones_connected: false,
            squelch_open: true,
            squelch_threshold_dbm: -120,
            gains: GAINS,
            compression_level: 0,
            envelope: 0,
            gain_reduction: 0,
            nr_enabled: false,
            spectral_nr: SpectralNr::new(cordic),
            usb_tx_active: false,
            usb_tx_timeout: 0,
            anf_enabled: false,
            anf_weights: [0.0; ANF_TAPS],
            anf_history: [0.0; ANF_TAPS + ANF_DELAY],
            anf_hist_idx: 0,
            tx_eq_enabled: false,
            tx_eq_low_db: 0,
            tx_eq_mid_db: 0,
            tx_eq_high_db: 0,
            tx_eq_biquads: [BiquadState::zero(); 3],
            rx_eq_enabled: false,
            rx_eq_low_db: 0,
            rx_eq_mid_db: 0,
            rx_eq_high_db: 0,
            rx_eq_biquads: [BiquadState::zero(); 3],
            cordic,
            vox: VoxProcessor::new(),
            volume: Volume::new(crate::app::tasks::arbiters::volume::DEFAULT_VOLUME_RAW),
            headphones_connected_dep: false,
            squelch: Squelch::new(0),
            rssi: RssiDbm { dbm: -120 },
            compression: Compression::new(0),
            nr_enabled_dep: false,
            nr_level: NrLevel::new(0),
            anf_enabled_dep: false,
            tx_eq_enabled_dep: false,
            tx_eq_low: EqGain::new(0),
            tx_eq_mid: EqGain::new(0),
            tx_eq_high: EqGain::new(0),
            rx_eq_enabled_dep: false,
            rx_eq_low: EqGain::new(0),
            rx_eq_mid: EqGain::new(0),
            rx_eq_high: EqGain::new(0),
            vox_enabled: false,
            vox_gain: VoxGain::new(500),
            vox_delay: VoxDelay::new(500),
            vox_anti_trip: VoxAntiTrip::new(500),
            transmit_mode: TransmitMode::Usb,
        }
    }

    pub fn buffer_front_panel(&self) -> &[u16; AUDIO_BUFFER_SIZE] {
        &mixer_pcm::pcm().out_front_panel
    }

    pub fn buffer_tx(&self) -> &[u16; AUDIO_BUFFER_SIZE] {
        &mixer_pcm::pcm().out_tx
    }

    pub fn buffer_speakers(&self) -> &[u16; AUDIO_BUFFER_SIZE] {
        &mixer_pcm::pcm().out_speakers
    }

    pub fn buffer_usb_rx(&self) -> &[u16; AUDIO_BUFFER_SIZE] {
        &mixer_pcm::pcm().out_usb_rx
    }

    pub fn get_buffer_front_panel(&self) -> &[u16; AUDIO_BUFFER_SIZE] {
        self.buffer_front_panel()
    }

    pub fn get_buffer_tx(&self) -> &[u16; AUDIO_BUFFER_SIZE] {
        self.buffer_tx()
    }

    pub fn get_buffer_speakers(&self) -> &[u16; AUDIO_BUFFER_SIZE] {
        self.buffer_speakers()
    }

    pub fn get_buffer_usb_rx(&self) -> &[u16; AUDIO_BUFFER_SIZE] {
        self.buffer_usb_rx()
    }

    pub fn set_buffer_rx(&mut self, buffer: &[u16; AUDIO_BUFFER_SIZE]) {
        mixer_pcm::pcm_mut().rx.copy_from_slice(buffer);
    }

    pub fn set_buffer_generator(&mut self, buffer: &[u16; AUDIO_BUFFER_SIZE]) {
        mixer_pcm::pcm_mut().generator.copy_from_slice(buffer);
    }

    pub fn set_buffer_mic(&mut self, buffer: &[u16; AUDIO_BUFFER_SIZE]) {
        mixer_pcm::pcm_mut().mic.copy_from_slice(buffer);
    }

    #[inline(always)]
    fn volume_gain(&self) -> u8 {
        crate::app::tasks::arbiters::volume::VolumeCmd::gain_u8()
    }

    pub fn set_headphones_connected(&mut self, connected: bool) {
        self.headphones_connected = connected;
    }

    pub fn set_squelch_threshold(&mut self, threshold_dbm: i8) {
        self.squelch_threshold_dbm = threshold_dbm;
    }

    pub fn update_squelch(&mut self, rssi_dbm: i8) {
        self.squelch_open = rssi_dbm >= self.squelch_threshold_dbm;
    }

    pub fn set_compression(&mut self, compression: Compression) {
        self.compression_level = compression.raw();
    }

    pub fn set_nr_enabled(&mut self, enabled: bool) {
        self.nr_enabled = enabled;
    }

    pub fn set_buffer_usb_tx(&mut self, buffer: &[u16; AUDIO_BUFFER_SIZE]) {
        mixer_pcm::pcm_mut().usb_tx.copy_from_slice(buffer);
        self.usb_tx_active = true;
        self.usb_tx_timeout = 0;
    }

    pub fn set_nr_level(&mut self, level: NrLevel) {
        self.spectral_nr.set_level(level.raw());
    }

    pub fn gain_reduction(&self) -> u8 {
        self.gain_reduction
    }

    pub fn set_anf_enabled(&mut self, enabled: bool) {
        self.anf_enabled = enabled;
        if !enabled {
            self.anf_weights = [0.0; ANF_TAPS];
            self.anf_history = [0.0; ANF_TAPS + ANF_DELAY];
            self.anf_hist_idx = 0;
        }
    }

    pub fn set_tx_eq_enabled(&mut self, enabled: bool) {
        self.tx_eq_enabled = enabled;
        if enabled {
            self.recompute_tx_eq();
        } else {
            for bq in &mut self.tx_eq_biquads {
                bq.reset();
            }
        }
    }

    pub fn set_tx_eq_low(&mut self, gain: EqGain) {
        self.tx_eq_low_db = gain.raw();
        if self.tx_eq_enabled {
            self.recompute_tx_eq();
        }
    }

    pub fn set_tx_eq_mid(&mut self, gain: EqGain) {
        self.tx_eq_mid_db = gain.raw();
        if self.tx_eq_enabled {
            self.recompute_tx_eq();
        }
    }

    pub fn set_tx_eq_high(&mut self, gain: EqGain) {
        self.tx_eq_high_db = gain.raw();
        if self.tx_eq_enabled {
            self.recompute_tx_eq();
        }
    }

    pub fn set_rx_eq_enabled(&mut self, enabled: bool) {
        self.rx_eq_enabled = enabled;
        if enabled {
            self.recompute_rx_eq();
        } else {
            for bq in &mut self.rx_eq_biquads {
                bq.reset();
            }
        }
    }

    pub fn set_rx_eq_low(&mut self, gain: EqGain) {
        self.rx_eq_low_db = gain.raw();
        if self.rx_eq_enabled {
            self.recompute_rx_eq();
        }
    }

    pub fn set_rx_eq_mid(&mut self, gain: EqGain) {
        self.rx_eq_mid_db = gain.raw();
        if self.rx_eq_enabled {
            self.recompute_rx_eq();
        }
    }

    pub fn set_rx_eq_high(&mut self, gain: EqGain) {
        self.rx_eq_high_db = gain.raw();
        if self.rx_eq_enabled {
            self.recompute_rx_eq();
        }
    }

    pub fn process_vox(&mut self) -> Option<bool> {
        let pcm = mixer_pcm::pcm_mut();
        let result = self.vox.process(&pcm.mic, &pcm.rx, self.usb_tx_active);
        if self.vox.is_active() {
            pcm.mic = result.delayed_mic;
        }
        result.transition
    }

    pub fn set_vox_enabled(&mut self, enabled: bool) {
        self.vox.set_enabled(enabled);
    }

    pub fn set_vox_gain(&mut self, raw: u16) {
        self.vox.set_gain(raw);
    }

    pub fn set_vox_delay(&mut self, ms: u16) {
        self.vox.set_delay(ms);
    }

    pub fn set_vox_anti_trip(&mut self, raw: u16) {
        self.vox.set_anti_trip(raw);
    }

    pub fn set_vox_voice_mode(&mut self, voice: bool) {
        self.vox.set_voice_mode(voice);
    }

    fn compute_low_shelf(&mut self, freq: f32, gain_db: f32, sr: f32) -> BiquadState {
        let pi = core::f32::consts::PI;
        let a = with_cordic(self.cordic, |c| c.db_to_amplitude(gain_db * 0.5));
        let w0 = 2.0 * pi * freq / sr;
        let (sin_w0, cos_w0) = with_cordic(self.cordic, |c| c.sin_cos(w0));
        let alpha = sin_w0 / 2.0 * CordicMath::sqrt_2();
        let sqrt_a = with_cordic(self.cordic, |c| c.sqrtf(a));
        let two_sqrt_a_alpha = 2.0 * sqrt_a * alpha;

        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha;

        BiquadState {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn compute_peak_eq(&mut self, freq: f32, gain_db: f32, q: f32, sr: f32) -> BiquadState {
        let pi = core::f32::consts::PI;
        let a = with_cordic(self.cordic, |c| c.db_to_amplitude(gain_db * 0.5));
        let w0 = 2.0 * pi * freq / sr;
        let (sin_w0, cos_w0) = with_cordic(self.cordic, |c| c.sin_cos(w0));
        let alpha = sin_w0 / (2.0 * q);

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        BiquadState {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn compute_high_shelf(&mut self, freq: f32, gain_db: f32, sr: f32) -> BiquadState {
        let pi = core::f32::consts::PI;
        let a = with_cordic(self.cordic, |c| c.db_to_amplitude(gain_db * 0.5));
        let w0 = 2.0 * pi * freq / sr;
        let (sin_w0, cos_w0) = with_cordic(self.cordic, |c| c.sin_cos(w0));
        let alpha = sin_w0 / 2.0 * CordicMath::sqrt_2();
        let sqrt_a = with_cordic(self.cordic, |c| c.sqrtf(a));
        let two_sqrt_a_alpha = 2.0 * sqrt_a * alpha;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha;

        BiquadState {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn recompute_tx_eq(&mut self) {
        self.tx_eq_biquads[0] =
            self.compute_low_shelf(300.0, self.tx_eq_low_db as f32, SAMPLE_RATE);
        self.tx_eq_biquads[1] =
            self.compute_peak_eq(1000.0, self.tx_eq_mid_db as f32, 1.0, SAMPLE_RATE);
        self.tx_eq_biquads[2] =
            self.compute_high_shelf(3000.0, self.tx_eq_high_db as f32, SAMPLE_RATE);
    }

    fn recompute_rx_eq(&mut self) {
        self.rx_eq_biquads[0] =
            self.compute_low_shelf(300.0, self.rx_eq_low_db as f32, SAMPLE_RATE);
        self.rx_eq_biquads[1] =
            self.compute_peak_eq(1000.0, self.rx_eq_mid_db as f32, 1.0, SAMPLE_RATE);
        self.rx_eq_biquads[2] =
            self.compute_high_shelf(3000.0, self.rx_eq_high_db as f32, SAMPLE_RATE);
    }

    fn denoise_rx(&mut self) {
        if !self.nr_enabled {
            return;
        }
        let pcm = mixer_pcm::pcm_mut();
        for (i, sample) in pcm.rx.iter().enumerate() {
            pcm.scratch_f32[i] = *sample as f32 / 32768.0 - 1.0;
        }

        self.spectral_nr.process(&mut pcm.scratch_f32);

        for (i, sample) in pcm.rx.iter_mut().enumerate() {
            *sample = ((pcm.scratch_f32[i] + 1.0) * 32768.0).clamp(0.0, 65535.0) as u16;
        }
    }

    fn denoise_notch(&mut self) {
        if !self.anf_enabled {
            return;
        }
        let mu = 0.003f32;
        let pcm = mixer_pcm::pcm_mut();
        for (i, sample) in pcm.rx.iter().enumerate() {
            pcm.scratch_f32[i] = *sample as f32 / 32768.0 - 1.0;
        }

        Self::lms_filter(
            &mut pcm.scratch_f32,
            &mut self.anf_weights,
            &mut self.anf_history,
            &mut self.anf_hist_idx,
            mu,
            ANF_TAPS,
            ANF_DELAY,
            false,
            0.0,
        );

        for (i, sample) in pcm.rx.iter_mut().enumerate() {
            *sample = ((pcm.scratch_f32[i] + 1.0) * 32768.0).clamp(0.0, 65535.0) as u16;
        }
    }

    fn apply_rx_eq(&mut self) {
        if !self.rx_eq_enabled {
            return;
        }
        let pcm = mixer_pcm::pcm_mut();
        for sample in &mut pcm.rx {
            let mut x = *sample as f32 / 32768.0 - 1.0;
            for bq in &mut self.rx_eq_biquads {
                x = bq.process(x);
            }
            *sample = ((x + 1.0) * 32768.0).clamp(0.0, 65535.0) as u16;
        }
    }

    fn apply_tx_eq(&mut self) {
        if !self.tx_eq_enabled {
            return;
        }
        let pcm = mixer_pcm::pcm_mut();
        for sample in &mut pcm.mic {
            let mut x = *sample as f32 / 32768.0 - 1.0;
            for bq in &mut self.tx_eq_biquads {
                x = bq.process(x);
            }
            *sample = ((x + 1.0) * 32768.0).clamp(0.0, 65535.0) as u16;
        }
    }

    fn compress_mic(&mut self) {
        if self.compression_level == 0 {
            self.gain_reduction = 0;
            return;
        }

        let pcm = mixer_pcm::pcm_mut();
        let mut peak: u32 = 0;
        for &sample in &pcm.mic {
            let signed = (sample as i32) - 32768;
            let abs = signed.unsigned_abs();
            if abs > peak {
                peak = abs;
            }
        }

        let peak_scaled = peak * 256;
        if peak_scaled > self.envelope {
            self.envelope += ATTACK_COEFF * (peak_scaled - self.envelope) / 256;
        } else {
            self.envelope -= RELEASE_COEFF * (self.envelope - peak_scaled) / 256;
        }

        if self.envelope < NOISE_FLOOR * 256 {
            self.gain_reduction = 0;
            return;
        }

        let level = self.compression_level as u32;
        let threshold = 16384 * 256 - (level * 15360 * 256 / 1000);
        let ratio = 2 + (level * 6 / 1000);

        let gain: u32;
        if self.envelope <= threshold {
            gain = 256;
            self.gain_reduction = 0;
        } else {
            let excess = self.envelope - threshold;
            let compressed_excess = excess / ratio;
            let output = threshold + compressed_excess;
            gain = output * 256 / self.envelope;
            self.gain_reduction = (256 - gain).min(255) as u8;
        }

        for sample in &mut pcm.mic {
            let signed = *sample as i32 - 32768;
            let compressed = signed * gain as i32 / 256;
            *sample = (compressed + 32768).clamp(0, 65535) as u16;
        }
    }

    fn lms_filter(
        buffer: &mut [f32],
        weights: &mut [f32],
        history: &mut [f32],
        hist_idx: &mut usize,
        mu: f32,
        taps: usize,
        delay: usize,
        output_prediction: bool,
        leakage: f32,
    ) {
        let hist_len = taps + delay;
        const NLMS_EPS: f32 = 1e-6;
        let decay = 1.0 - leakage;

        for sample in buffer.iter_mut() {
            let x = *sample;

            history[*hist_idx] = x;
            *hist_idx = (*hist_idx + 1) % hist_len;

            let mut y: f32 = 0.0;
            let mut norm: f32 = 0.0;
            for k in 0..taps {
                let delay_idx = (*hist_idx + hist_len - delay - 1 - k) % hist_len;
                let h = history[delay_idx];
                y += weights[k] * h;
                norm += h * h;
            }

            let error = x - y;
            let step = mu * error / (norm + NLMS_EPS);

            for k in 0..taps {
                let delay_idx = (*hist_idx + hist_len - delay - 1 - k) % hist_len;
                weights[k] = decay * weights[k] + step * history[delay_idx];
            }

            *sample = if output_prediction { y } else { error };
        }
    }

    #[inline(always)]
    fn scale_u8(sample: u16, gain: u8) -> u16 {
        let centered = sample as i32 - 32768;
        let scaled = centered * gain as i32 / 255;
        (scaled + 32768).clamp(0, u16::MAX as i32) as u16
    }

    #[inline(always)]
    fn sat_add(a: u16, b: u16) -> u16 {
        let sum = (a as i32 - 32768) + (b as i32 - 32768);
        (sum + 32768).clamp(0, 65535) as u16
    }

    pub fn mix(&mut self) {
        let raw = crate::app::tasks::arbiters::volume::VolumeCmd::current_raw();
        self.volume = Volume::new(raw);
        let gain = self.volume_gain();
        let pcm = mixer_pcm::pcm_mut();
        for i in 0..AUDIO_BUFFER_SIZE {
            let gen = Self::scale_u8(pcm.generator[i], gain);
            pcm.out_front_panel[i] = gen;
            pcm.out_speakers[i] = gen;
            pcm.out_usb_rx[i] = gen;
            pcm.out_tx[i] = 32768;
        }
    }

    pub fn mix_full(&mut self) {
        self.compress_mic();
        self.apply_tx_eq();

        self.denoise_rx();
        self.denoise_notch();
        self.apply_rx_eq();

        if self.usb_tx_active {
            self.usb_tx_timeout += 1;
            if self.usb_tx_timeout > 50 {
                self.usb_tx_active = false;
            }
        }

        let g = self.gains;
        let rx_gain = if self.squelch_open { 255 } else { 0u8 };
        let vol = self.volume_gain();
        let hp_conn = self.headphones_connected;
        let usb_tx_active = self.usb_tx_active;
        let pcm = mixer_pcm::pcm_mut();
        for i in 0..AUDIO_BUFFER_SIZE {
            let rx = Self::scale_u8(pcm.rx[i], rx_gain);
            let gen = pcm.generator[i];
            let mic_or_usb = if usb_tx_active {
                pcm.usb_tx[i]
            } else {
                pcm.mic[i]
            };

            let hp = Self::scale_u8(
                Self::sat_add(
                    Self::scale_u8(rx, g.rx_to_fp),
                    Self::scale_u8(gen, g.gen_to_fp),
                ),
                vol,
            );
            let spk = Self::scale_u8(
                Self::sat_add(
                    Self::scale_u8(rx, g.rx_to_spk),
                    Self::scale_u8(gen, g.gen_to_spk),
                ),
                vol,
            );
            let tx = Self::sat_add(
                Self::scale_u8(mic_or_usb, g.mic_to_tx),
                Self::scale_u8(gen, g.gen_to_tx),
            );

            let fp_test = Self::scale_u8(gen, 200);
            pcm.out_front_panel[i] = if hp_conn { fp_test } else { 32768 };
            pcm.out_speakers[i] = if !hp_conn { spk } else { 32768 };
            pcm.out_usb_rx[i] = hp;
            pcm.out_tx[i] = tx;
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        mutex: &'static Mutex<PlatformMutex, Self>,
        _spawner: embassy_executor::SendSpawner,
    ) {
        crate::app::audio_module::attach_mixer(mutex);
    }


    async fn update(&mut self, change: MixerModuleDepChange) -> Result<(), MixerModuleError> {
        match change {
            MixerModuleDepChange::volume { .. } => {}
            MixerModuleDepChange::headphones_connected_dep { to, .. } => {
                self.set_headphones_connected(to)
            }
            MixerModuleDepChange::squelch { to, .. } => {
                const DBM_MIN: i32 = -120;
                const DBM_MAX: i32 = -20;
                const RAW_MAX: i32 = 1000;
                let dbm = if to.raw() <= 0 {
                    -128
                } else {
                    (DBM_MIN + (to.raw() as i32 * (DBM_MAX - DBM_MIN) / RAW_MAX)) as i8
                };
                self.set_squelch_threshold(dbm);
            }
            MixerModuleDepChange::rssi { to, .. } => self.update_squelch(to.dbm),
            MixerModuleDepChange::compression { to, .. } => self.set_compression(to),
            MixerModuleDepChange::nr_enabled_dep { to, .. } => self.set_nr_enabled(to),
            MixerModuleDepChange::nr_level { to, .. } => self.set_nr_level(to),
            MixerModuleDepChange::anf_enabled_dep { to, .. } => self.set_anf_enabled(to),
            MixerModuleDepChange::tx_eq_enabled_dep { to, .. } => self.set_tx_eq_enabled(to),
            MixerModuleDepChange::tx_eq_low { to, .. } => self.set_tx_eq_low(to),
            MixerModuleDepChange::tx_eq_mid { to, .. } => self.set_tx_eq_mid(to),
            MixerModuleDepChange::tx_eq_high { to, .. } => self.set_tx_eq_high(to),
            MixerModuleDepChange::rx_eq_enabled_dep { to, .. } => self.set_rx_eq_enabled(to),
            MixerModuleDepChange::rx_eq_low { to, .. } => self.set_rx_eq_low(to),
            MixerModuleDepChange::rx_eq_mid { to, .. } => self.set_rx_eq_mid(to),
            MixerModuleDepChange::rx_eq_high { to, .. } => self.set_rx_eq_high(to),
            MixerModuleDepChange::vox_enabled { to, .. } => self.set_vox_enabled(to),
            MixerModuleDepChange::vox_gain { to, .. } => self.set_vox_gain(to.raw() as u16),
            MixerModuleDepChange::vox_delay { to, .. } => self.set_vox_delay(to.ms()),
            MixerModuleDepChange::vox_anti_trip { to, .. } => self.set_vox_anti_trip(to.raw() as u16),
            MixerModuleDepChange::transmit_mode { to, .. } => {
                let voice = matches!(to, TransmitMode::Usb | TransmitMode::Lsb);
                self.set_vox_voice_mode(voice);
            }
        }
        Ok(())
    }
}
