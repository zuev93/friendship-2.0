use crate::cordic_math::{with_cordic, CordicMutex};

const LUT_BITS: u32 = 10;
const LUT_SIZE: usize = 1 << LUT_BITS;
const LUT_SHIFT: u32 = 32 - LUT_BITS;

pub struct SinCosLut {
    sin: [f32; LUT_SIZE],
}

impl SinCosLut {
    pub fn new(cordic: &'static CordicMutex) -> Self {
        let mut sin = [0.0f32; LUT_SIZE];
        let two_pi = 2.0 * core::f32::consts::PI;
        for i in 0..LUT_SIZE {
            let angle = two_pi * i as f32 / LUT_SIZE as f32;
            sin[i] = with_cordic(cordic, |c| c.sinf(angle));
        }
        Self { sin }
    }

    #[inline(always)]
    pub fn sin_cos(&self, phase: u32) -> (f32, f32) {
        let idx = (phase >> LUT_SHIFT) as usize;
        let cos_idx = (idx + LUT_SIZE / 4) & (LUT_SIZE - 1);
        (self.sin[idx], self.sin[cos_idx])
    }
}

pub struct PhaseNco {
    phase: u32,
    step: u32,
}

impl PhaseNco {
    pub const fn new() -> Self {
        Self { phase: 0, step: 0 }
    }

    pub fn set_freq_hz(&mut self, freq_hz: f32, sample_rate_hz: f32) {
        let step = (freq_hz as f64 / sample_rate_hz as f64 * 4294967296.0) as i64;
        self.step = step as u32;
    }

    pub fn set_step_u32(&mut self, step: u32) {
        self.step = step;
    }

    pub fn step_u32(&self) -> u32 {
        self.step
    }

    #[inline(always)]
    pub fn next_sin_cos(&mut self, lut: &SinCosLut) -> (f32, f32) {
        let sc = lut.sin_cos(self.phase);
        self.phase = self.phase.wrapping_add(self.step);
        sc
    }

    #[inline(always)]
    pub fn next_cos(&mut self, lut: &SinCosLut) -> f32 {
        let (_, cos) = self.next_sin_cos(lut);
        cos
    }
}
