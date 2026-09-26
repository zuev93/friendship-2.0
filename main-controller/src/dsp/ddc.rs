use super::nco_lut::SinCosLut;
use super::types::{IqBuffer, DSP_BLOCK_SIZE, NCO_CENTER_HZ};
use crate::consts::ADC_BUFFER_SIZE;
use crate::cordic_math::CordicMutex;

const CIC_GAIN: f32 = 64.0;
const DECIMATION: usize = 4;
const ADC_MONO_SAMPLES: usize = ADC_BUFFER_SIZE / 2;

const CIC_COMP_TAPS: usize = 15;
const CIC_COMP_COEFFS: [f32; CIC_COMP_TAPS] = [
    -0.0018, 0.0042, -0.0103, 0.0223, -0.0455, 0.0935, -0.2108, 0.6968, -0.2108, 0.0935, -0.0455,
    0.0223, -0.0103, 0.0042, -0.0018,
];

struct CicCompFir {
    delay: [f32; CIC_COMP_TAPS],
    idx: usize,
}

impl CicCompFir {
    const fn new() -> Self {
        Self {
            delay: [0.0; CIC_COMP_TAPS],
            idx: 0,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        self.delay[self.idx] = input;
        let mut acc = 0.0f32;
        let mut di = self.idx;
        let mut ci = 0;
        while ci < CIC_COMP_TAPS {
            acc += CIC_COMP_COEFFS[ci] * self.delay[di];
            if di == 0 {
                di = CIC_COMP_TAPS - 1;
            } else {
                di -= 1;
            }
            ci += 1;
        }
        self.idx += 1;
        if self.idx >= CIC_COMP_TAPS {
            self.idx = 0;
        }
        acc
    }
}

struct Cic3State {
    integ1: i32,
    integ2: i32,
    integ3: i32,
    comb1_delay: i32,
    comb2_delay: i32,
    comb3_delay: i32,
}

impl Cic3State {
    const fn new() -> Self {
        Self {
            integ1: 0,
            integ2: 0,
            integ3: 0,
            comb1_delay: 0,
            comb2_delay: 0,
            comb3_delay: 0,
        }
    }

    fn integrate(&mut self, sample: i32) {
        self.integ1 = self.integ1.wrapping_add(sample);
        self.integ2 = self.integ2.wrapping_add(self.integ1);
        self.integ3 = self.integ3.wrapping_add(self.integ2);
    }

    fn comb(&mut self) -> i32 {
        let c1 = self.integ3.wrapping_sub(self.comb1_delay);
        self.comb1_delay = self.integ3;
        let c2 = c1.wrapping_sub(self.comb2_delay);
        self.comb2_delay = c1;
        let c3 = c2.wrapping_sub(self.comb3_delay);
        self.comb3_delay = c2;
        c3
    }
}

const NB_TAP_LEN: usize = 32;
const NB_DELAY: usize = 16;
const NB_HALF: usize = 8;

pub struct Ddc {
    nco_phase: u32,
    nco_phase_step: u32,
    base_phase_step: u32,
    rit_phase_step: i32,
    cic_i: Cic3State,
    cic_q: Cic3State,
    comp_i: CicCompFir,
    comp_q: CicCompFir,
    decim_counter: usize,
    lut: SinCosLut,
    nb_enabled: bool,
    nb_abs: f32,
    nb_delay: [f32; 32],
    nb_pos: usize,
    nb_future: u8,
    nb_cos: f32,
    nb_pred_new: f32,
    nb_pred_old: f32,
}

impl Ddc {
    pub fn new(cordic: &'static CordicMutex) -> Self {
        let phase_step = Self::compute_phase_step(NCO_CENTER_HZ, crate::consts::ADC_SAMPLE_RATE);
        Self {
            nco_phase: 0,
            nco_phase_step: phase_step,
            base_phase_step: phase_step,
            rit_phase_step: 0,
            cic_i: Cic3State::new(),
            cic_q: Cic3State::new(),
            comp_i: CicCompFir::new(),
            comp_q: CicCompFir::new(),
            decim_counter: 0,
            lut: SinCosLut::new(cordic),
            nb_enabled: false,
            nb_abs: 4_800_000.0,
            nb_delay: [0.0; 32],
            nb_pos: 0,
            nb_future: 0,
            nb_cos: 0.0,
            nb_pred_new: 0.0,
            nb_pred_old: 0.0,
        }
    }

    pub fn set_nb_enabled(&mut self, on: bool) {
        self.nb_enabled = on;
        if !on {
            self.nb_future = 0;
            self.nb_cos = 0.0;
            self.nb_pred_new = 0.0;
            self.nb_pred_old = 0.0;
        }
    }

    pub fn set_nb_threshold(&mut self, level: u8) {
        self.nb_abs = 5_200_000.0 - level as f32 * 200_000.0;
    }

    pub fn set_frequency(&mut self, freq_hz: u32) {
        self.base_phase_step = Self::compute_phase_step(freq_hz, crate::consts::ADC_SAMPLE_RATE);
        self.update_phase_step();
    }

    pub fn set_rit_offset(&mut self, offset_hz: i32) {
        let abs_hz = if offset_hz < 0 {
            (-offset_hz) as u32
        } else {
            offset_hz as u32
        };
        let abs_step = Self::compute_phase_step(abs_hz, crate::consts::ADC_SAMPLE_RATE);
        self.rit_phase_step = if offset_hz < 0 {
            -(abs_step as i32)
        } else {
            abs_step as i32
        };
        self.update_phase_step();
    }

    fn update_phase_step(&mut self) {
        self.nco_phase_step =
            (self.base_phase_step as i32).wrapping_add(self.rit_phase_step) as u32;
    }

    pub fn process(&mut self, adc_buffer: &[u32; ADC_BUFFER_SIZE], output: &mut IqBuffer) {
        let mut out_idx = 0;

        for frame in 0..ADC_MONO_SAMPLES {
            let raw = adc_buffer[frame * 2];
            let signed_24 = ((raw << 8) as i32) >> 8;
            let input_f = self.blank_if(signed_24 as f32);

            let mix_phase = self
                .nco_phase
                .wrapping_sub(self.nco_phase_step.wrapping_mul(NB_DELAY as u32));
            let (sin_val, cos_val) = self.lut.sin_cos(mix_phase);
            self.nco_phase = self.nco_phase.wrapping_add(self.nco_phase_step);

            let i_sample = (input_f * cos_val) as i32;
            let q_sample = (input_f * (-sin_val)) as i32;

            self.cic_i.integrate(i_sample);
            self.cic_q.integrate(q_sample);

            self.decim_counter += 1;
            if self.decim_counter >= DECIMATION {
                self.decim_counter = 0;
                if out_idx < DSP_BLOCK_SIZE {
                    let ci = self.cic_i.comb();
                    let cq = self.cic_q.comb();
                    let i_raw = ci as f32 / CIC_GAIN;
                    let q_raw = cq as f32 / CIC_GAIN;
                    output.i[out_idx] = self.comp_i.process(i_raw);
                    output.q[out_idx] = self.comp_q.process(q_raw);
                    out_idx += 1;
                }
            }
        }
    }

    fn blank_if(&mut self, x: f32) -> f32 {
        let pos = self.nb_pos;
        self.nb_delay[pos] = x;
        let ax = if x < 0.0 { -x } else { x };
        let hot = self.nb_enabled && ax >= self.nb_abs;
        if hot {
            let i2 = (pos + NB_TAP_LEN - 1) % NB_TAP_LEN;
            let i1 = (pos + NB_TAP_LEN - 2) % NB_TAP_LEN;
            let i0 = (pos + NB_TAP_LEN - 3) % NB_TAP_LEN;
            let s2 = self.nb_delay[i2];
            let s1 = self.nb_delay[i1];
            let s0 = self.nb_delay[i0];
            let cos_w = if s1.abs() > 1000.0 {
                ((s2 + s0) / (2.0 * s1)).clamp(-1.0, 1.0)
            } else {
                0.0
            };
            self.nb_cos = cos_w;
            let mut older = self.nb_delay[(pos + NB_TAP_LEN - NB_HALF - 2) % NB_TAP_LEN];
            let mut newer = self.nb_delay[(pos + NB_TAP_LEN - NB_HALF - 1) % NB_TAP_LEN];
            for d in (0..=NB_HALF).rev() {
                let pred = (2.0 * cos_w * newer - older).clamp(-8_300_000.0, 8_300_000.0);
                older = newer;
                newer = pred;
                self.nb_delay[(pos + NB_TAP_LEN - d) % NB_TAP_LEN] = pred;
            }
            self.nb_pred_old = older;
            self.nb_pred_new = newer;
            self.nb_future = NB_HALF as u8;
        } else if self.nb_future > 0 {
            let pred = (2.0 * self.nb_cos * self.nb_pred_new - self.nb_pred_old)
                .clamp(-8_300_000.0, 8_300_000.0);
            self.nb_pred_old = self.nb_pred_new;
            self.nb_pred_new = pred;
            if ax < self.nb_abs * 0.5 {
                self.nb_delay[pos] = 0.5 * pred + 0.5 * x;
                self.nb_future = 0;
            } else {
                self.nb_delay[pos] = pred;
                self.nb_future -= 1;
            }
        }
        let out_i = (pos + NB_TAP_LEN - NB_DELAY) % NB_TAP_LEN;
        let y = self.nb_delay[out_i];
        self.nb_pos = (pos + 1) % NB_TAP_LEN;
        y
    }

    fn compute_phase_step(freq_hz: u32, sample_rate: u32) -> u32 {
        ((freq_hz as u64 * (1u64 << 32)) / sample_rate as u64) as u32
    }
}
