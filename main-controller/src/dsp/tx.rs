use super::fir::{SoftwareFir, MAX_FIR_TAPS};
use super::nco_lut::{PhaseNco, SinCosLut};
use super::types::{DemodMode, FM_DEVIATION_HZ, FM_PREEMPH_A, FM_PREEMPH_G1K, DSP_BLOCK_SIZE};
use crate::consts::{ADC_BUFFER_SIZE, ADC_SAMPLE_RATE, DSP_SAMPLE_RATE};
use crate::cordic_math::CordicMutex;

const TX_INTERP_TAPS: usize = 63;
const CW_ENVELOPE_MS: f32 = 5.0;
const TX_IF_HZ: f32 = 50_000.0;
const TX_HPF_ALPHA: f32 = 0.984;
const TX_COMP_THRESHOLD: f32 = 0.25;
const TX_COMP_RATIO: f32 = 0.25;
const TX_COMP_ATTACK: f32 = 0.004;
const TX_COMP_RELEASE: f32 = 0.0004;
const TX_LIMITER_CEIL: f32 = 0.95;
const HILBERT_TAPS: usize = 255;
const HILBERT_DELAY: usize = (HILBERT_TAPS - 1) / 2;
const HILBERT_DELAY_LEN: usize = 256;
const HILBERT_KAISER_BETA: f32 = 6.0;

pub struct TxModulator {
    mode: DemodMode,
    hilbert_fir: SoftwareFir,
    delay_line: [f32; HILBERT_DELAY_LEN],
    delay_idx: usize,
    interp_fir_i: SoftwareFir,
    interp_fir_q: SoftwareFir,
    cordic: &'static CordicMutex,
    lut: SinCosLut,
    nco: PhaseNco,
    cw_envelope: f32,
    cw_target_envelope: f32,
    cw_ramp_step: f32,
    hpf_prev_in: f32,
    hpf_prev_out: f32,
    comp_envelope: f32,
    compressor_enabled: bool,
    fm_nco: PhaseNco,
    fm_pre_x: f32,
}

impl TxModulator {
    pub fn new(cordic: &'static CordicMutex) -> Self {
        let ramp_samples = CW_ENVELOPE_MS * DSP_SAMPLE_RATE as f32 / 1000.0;
        let mut nco = PhaseNco::new();
        nco.set_freq_hz(TX_IF_HZ, ADC_SAMPLE_RATE as f32);
        let mut fm_nco = PhaseNco::new();
        fm_nco.set_freq_hz(TX_IF_HZ, ADC_SAMPLE_RATE as f32);
        let mut tx = Self {
            mode: DemodMode::Usb,
            hilbert_fir: SoftwareFir::new(),
            delay_line: [0.0; HILBERT_DELAY_LEN],
            delay_idx: 0,
            interp_fir_i: SoftwareFir::new(),
            interp_fir_q: SoftwareFir::new(),
            cordic,
            lut: SinCosLut::new(cordic),
            nco,
            cw_envelope: 0.0,
            cw_target_envelope: 0.0,
            cw_ramp_step: 1.0 / ramp_samples,
            hpf_prev_in: 0.0,
            hpf_prev_out: 0.0,
            comp_envelope: 0.0,
            compressor_enabled: true,
            fm_nco,
            fm_pre_x: 0.0,
        };
        tx.init_hilbert();
        tx.init_interp_filters();
        tx
    }

    pub fn set_mode(&mut self, mode: DemodMode) {
        self.mode = mode;
        self.hpf_prev_in = 0.0;
        self.hpf_prev_out = 0.0;
        self.comp_envelope = 0.0;
        self.fm_nco = PhaseNco::new();
        self.fm_nco.set_freq_hz(TX_IF_HZ, ADC_SAMPLE_RATE as f32);
        self.fm_pre_x = 0.0;
        self.delay_line = [0.0; HILBERT_DELAY_LEN];
        self.delay_idx = 0;
        self.hilbert_fir.reset();
    }

    pub fn set_cw_pitch(&mut self, _pitch_hz: u16) {}

    pub fn set_cw_key(&mut self, down: bool) {
        self.cw_target_envelope = if down { 1.0 } else { 0.0 };
    }

    pub fn set_compressor_enabled(&mut self, enabled: bool) {
        self.compressor_enabled = enabled;
    }

    pub fn process(
        &mut self,
        audio_in: &[f32; DSP_BLOCK_SIZE],
        dac_out: &mut [u32; ADC_BUFFER_SIZE],
    ) {
        match self.mode {
            DemodMode::Usb => self.modulate_ssb(audio_in, dac_out, false),
            DemodMode::Sam => self.modulate_am(audio_in, dac_out),
            DemodMode::Lsb => self.modulate_ssb(audio_in, dac_out, true),
            DemodMode::Cw => self.modulate_cw(dac_out),
            DemodMode::Am => self.modulate_am(audio_in, dac_out),
            DemodMode::Fm => self.modulate_fm(audio_in, dac_out),
        }
    }

    fn apply_tx_processing(&mut self, sample: f32) -> f32 {
        let hpf_out = TX_HPF_ALPHA * (self.hpf_prev_out + sample - self.hpf_prev_in);
        self.hpf_prev_in = sample;
        self.hpf_prev_out = hpf_out;

        if !self.compressor_enabled {
            return hpf_out;
        }

        let abs_val = if hpf_out < 0.0 { -hpf_out } else { hpf_out };
        let coeff = if abs_val > self.comp_envelope {
            TX_COMP_ATTACK
        } else {
            TX_COMP_RELEASE
        };
        self.comp_envelope += coeff * (abs_val - self.comp_envelope);

        let gain = if self.comp_envelope > TX_COMP_THRESHOLD {
            (TX_COMP_THRESHOLD + (self.comp_envelope - TX_COMP_THRESHOLD) * TX_COMP_RATIO)
                / self.comp_envelope
        } else {
            1.0
        };

        (hpf_out * gain).clamp(-TX_LIMITER_CEIL, TX_LIMITER_CEIL)
    }

    fn modulate_ssb(
        &mut self,
        audio: &[f32; DSP_BLOCK_SIZE],
        dac_out: &mut [u32; ADC_BUFFER_SIZE],
        invert_q: bool,
    ) {
        let mut i_buf = [0.0f32; DSP_BLOCK_SIZE];
        let mut q_buf = [0.0f32; DSP_BLOCK_SIZE];

        for idx in 0..DSP_BLOCK_SIZE {
            let processed = self.apply_tx_processing(audio[idx]);

            self.delay_line[self.delay_idx] = processed;
            self.delay_idx = (self.delay_idx + 1) % HILBERT_DELAY_LEN;
            let delay_read =
                (self.delay_idx + HILBERT_DELAY_LEN - (HILBERT_DELAY + 1)) % HILBERT_DELAY_LEN;
            i_buf[idx] = self.delay_line[delay_read];
            q_buf[idx] = self.hilbert_fir.process_sample(processed);
        }

        if invert_q {
            for s in q_buf.iter_mut() {
                *s = -*s;
            }
        }

        self.upsample_iq(&i_buf, &q_buf, dac_out);
    }

    fn modulate_cw(&mut self, dac_out: &mut [u32; ADC_BUFFER_SIZE]) {
        let stereo_frames = ADC_BUFFER_SIZE / 2;
        let ramp = self.cw_ramp_step * (DSP_SAMPLE_RATE as f32 / ADC_SAMPLE_RATE as f32);

        for frame in 0..stereo_frames {
            if (self.cw_envelope - self.cw_target_envelope).abs() > ramp * 0.5 {
                if self.cw_target_envelope > self.cw_envelope {
                    self.cw_envelope = (self.cw_envelope + ramp).min(1.0);
                } else {
                    self.cw_envelope = (self.cw_envelope - ramp).max(0.0);
                }
            } else {
                self.cw_envelope = self.cw_target_envelope;
            }

            let e = self.cw_envelope;
            let raised_cos = e * e * (3.0 - 2.0 * e);
            let carrier = self.nco.next_cos(&self.lut);
            let output = carrier * raised_cos;

            let dac_val = Self::float_to_dac(output);
            if frame * 2 + 1 < ADC_BUFFER_SIZE {
                dac_out[frame * 2] = dac_val;
                dac_out[frame * 2 + 1] = dac_val;
            }
        }
    }

    fn modulate_am(&mut self, audio: &[f32; DSP_BLOCK_SIZE], dac_out: &mut [u32; ADC_BUFFER_SIZE]) {
        let mut mono = [0.0f32; DSP_BLOCK_SIZE];
        for i in 0..DSP_BLOCK_SIZE {
            mono[i] = 0.5 + 0.5 * audio[i].clamp(-1.0, 1.0);
        }
        self.upsample_mono(&mono, dac_out);
    }

    fn modulate_fm(&mut self, audio: &[f32; DSP_BLOCK_SIZE], dac_out: &mut [u32; ADC_BUFFER_SIZE]) {
        let stereo_frames = ADC_BUFFER_SIZE / 2;
        let ratio = stereo_frames / DSP_BLOCK_SIZE;
        let base_step = self.nco.step_u32();
        let deviation_step =
            ((FM_DEVIATION_HZ as f64 / ADC_SAMPLE_RATE as f64) * 4294967296.0) as i64 as u32;

        for i in 0..DSP_BLOCK_SIZE {
            let mod_val = self.fm_preemphasis(audio[i]).clamp(-1.0, 1.0);
            let mod_step = (deviation_step as f32 * mod_val) as i32 as u32;
            self.fm_nco.set_step_u32(base_step.wrapping_add(mod_step));
            for _r in 0..ratio {
                let output = self.fm_nco.next_cos(&self.lut);
                let dac_val = Self::float_to_dac(output);
                let frame_idx = i * ratio + _r;
                if frame_idx * 2 + 1 < ADC_BUFFER_SIZE {
                    dac_out[frame_idx * 2] = dac_val;
                    dac_out[frame_idx * 2 + 1] = dac_val;
                }
            }
        }
        self.fm_nco.set_step_u32(base_step);
    }

    fn upsample_iq(
        &mut self,
        i_buf: &[f32; DSP_BLOCK_SIZE],
        q_buf: &[f32; DSP_BLOCK_SIZE],
        dac_out: &mut [u32; ADC_BUFFER_SIZE],
    ) {
        let stereo_frames = ADC_BUFFER_SIZE / 2;
        let ratio = stereo_frames / DSP_BLOCK_SIZE;

        for i in 0..DSP_BLOCK_SIZE {
            for r in 0..ratio {
                let val_i = if r == 0 { i_buf[i] * ratio as f32 } else { 0.0 };
                let val_q = if r == 0 { q_buf[i] * ratio as f32 } else { 0.0 };
                let filt_i = self.interp_fir_i.process_sample(val_i);
                let filt_q = self.interp_fir_q.process_sample(val_q);

                let (sin_val, cos_val) = self.nco.next_sin_cos(&self.lut);
                let output = filt_i * cos_val - filt_q * sin_val;

                let dac_val = Self::float_to_dac(output);
                let frame_idx = i * ratio + r;
                if frame_idx * 2 + 1 < ADC_BUFFER_SIZE {
                    dac_out[frame_idx * 2] = dac_val;
                    dac_out[frame_idx * 2 + 1] = dac_val;
                }
            }
        }
    }

    fn upsample_mono(
        &mut self,
        mono: &[f32; DSP_BLOCK_SIZE],
        dac_out: &mut [u32; ADC_BUFFER_SIZE],
    ) {
        let stereo_frames = ADC_BUFFER_SIZE / 2;
        let ratio = stereo_frames / DSP_BLOCK_SIZE;

        for i in 0..DSP_BLOCK_SIZE {
            for r in 0..ratio {
                let val = if r == 0 { mono[i] * ratio as f32 } else { 0.0 };
                let filtered = self.interp_fir_i.process_sample(val);
                let carrier = self.nco.next_cos(&self.lut);
                let output = filtered * carrier;

                let dac_val = Self::float_to_dac(output);
                let frame_idx = i * ratio + r;
                if frame_idx * 2 + 1 < ADC_BUFFER_SIZE {
                    dac_out[frame_idx * 2] = dac_val;
                    dac_out[frame_idx * 2 + 1] = dac_val;
                }
            }
        }
    }

    fn float_to_dac(val: f32) -> u32 {
        ((val * 8_388_607.0).clamp(-8_388_607.0, 8_388_607.0) as i32 & 0x00FF_FFFF) as u32
    }

    fn fm_preemphasis(&mut self, sample: f32) -> f32 {
        let raw = (sample - FM_PREEMPH_A * self.fm_pre_x) / (1.0 - FM_PREEMPH_A);
        self.fm_pre_x = sample;
        raw / FM_PREEMPH_G1K
    }

    fn bessel_i0(x: f32) -> f32 {
        let mut sum = 1.0f32;
        let mut term = 1.0f32;
        let mut k = 1.0f32;
        while k < 24.0 {
            term *= (x * x) / (4.0 * k * k);
            sum += term;
            k += 1.0;
        }
        sum
    }

    fn init_hilbert(&mut self) {
        let mut coeffs = [0.0f32; MAX_FIR_TAPS];
        let taps = HILBERT_TAPS;
        let half = taps / 2;
        let i0_beta = Self::bessel_i0(HILBERT_KAISER_BETA);
        let mid = half as f32;
        for i in 0..taps {
            let n = i as i32 - half as i32;
            let xn = (i as f32 - mid) / mid;
            let rad = self.sqrt_nonzero((1.0 - xn * xn).max(0.0));
            let win = Self::bessel_i0(HILBERT_KAISER_BETA * rad) / i0_beta;
            if n % 2 != 0 {
                coeffs[i] = 2.0 / (core::f32::consts::PI * n as f32) * win;
            }
        }
        let mut re = 0.0f32;
        let mut im = 0.0f32;
        let pi = core::f32::consts::PI;
        for i in 0..taps {
            let angle = -2.0 * pi * 1000.0 * i as f32 / DSP_SAMPLE_RATE as f32;
            let (s, c) = crate::cordic_math::with_cordic(self.cordic, |cord| cord.sin_cos(angle));
            re += coeffs[i] * c;
            im += coeffs[i] * s;
        }
        let mag = self.sqrt_nonzero(re * re + im * im);
        if mag > 1e-6 {
            for c in coeffs[..taps].iter_mut() {
                *c /= mag;
            }
        }
        self.hilbert_fir.load_coefficients(&coeffs, taps);
    }

    fn sqrt_nonzero(&self, x: f32) -> f32 {
        crate::cordic_math::with_cordic(self.cordic, |cord| cord.sqrtf(x.max(0.0)))
    }

    fn init_interp_filters(&mut self) {
        let mut coeffs = [0.0f32; MAX_FIR_TAPS];
        SoftwareFir::compute_lowpass_coeffs(
            20000.0,
            ADC_SAMPLE_RATE as f32,
            TX_INTERP_TAPS,
            self.cordic,
            &mut coeffs,
        );
        self.interp_fir_i.load_coefficients(&coeffs, TX_INTERP_TAPS);
        self.interp_fir_q.load_coefficients(&coeffs, TX_INTERP_TAPS);
    }
}
