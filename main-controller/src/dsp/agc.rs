use super::types::{AgcPreset, IqBuffer, DSP_BLOCK_SIZE};
use crate::consts::DSP_SAMPLE_RATE;
use crate::cordic_math::{with_cordic, CordicMutex};

const MAX_GAIN_DB: f32 = 80.0;
const MIN_GAIN: f32 = 1e-8;
const NOISE_GATE: f32 = 1e-6;
const TARGET_LEVEL: f32 = 0.5;
const ENV_HOLD_RATIO: f32 = 0.01;
const HANG_SUSTAIN: f32 = 0.25;

pub struct DigitalAgc {
    preset: AgcPreset,
    envelope: f32,
    gain: f32,
    hang_counter: u32,
    hang_samples: u32,
    release_coeff: f32,
    max_gain: f32,
    min_gain: f32,
    mag_smooth: f32,
    mag_coeff: f32,
    manual_gain: f32,
    cordic: &'static CordicMutex,
    current_level_db: f32,
}

impl DigitalAgc {
    pub fn new(cordic: &'static CordicMutex) -> Self {
        let mut agc = Self {
            preset: AgcPreset::Off,
            envelope: 0.0,
            gain: 1.0,
            hang_counter: 0,
            hang_samples: 0,
            release_coeff: 0.0,
            max_gain: 1.0,
            min_gain: MIN_GAIN,
            mag_smooth: 0.0,
            mag_coeff: 1.0,
            manual_gain: 1.0,
            cordic,
            current_level_db: -120.0,
        };
        agc.set_preset(AgcPreset::SsbFast);
        agc
    }

    pub fn set_preset(&mut self, preset: AgcPreset) {
        self.preset = preset;
        if preset == AgcPreset::Off {
            self.gain = 1.0;
            self.envelope = 0.0;
            self.mag_smooth = 0.0;
            self.hang_counter = 0;
            return;
        }
        if preset == AgcPreset::Manual {
            return;
        }
        let sr = DSP_SAMPLE_RATE as f32;
        let release_ms = preset.release_ms();
        let hang_ms = preset.hang_ms();

        self.release_coeff = if release_ms > 0.0 {
            1.0 - with_cordic(self.cordic, |c| c.expf(-1.0 / (release_ms * sr / 1000.0)))
        } else {
            0.01
        };
        self.hang_samples = (hang_ms * sr / 1000.0) as u32;
        self.max_gain = with_cordic(self.cordic, |c| c.db_to_amplitude(MAX_GAIN_DB));
        self.min_gain = MIN_GAIN;
        let det_ms = preset.detector_ms();
        self.mag_coeff = if det_ms > 0.0 {
            1.0 - with_cordic(self.cordic, |c| c.expf(-1.0 / (det_ms * sr / 1000.0)))
        } else {
            1.0
        };
        self.envelope = 0.0;
        self.mag_smooth = 0.0;
        self.gain = 1.0;
        self.hang_counter = 0;
    }

    pub fn set_manual_gain_db(&mut self, gain_db: f32) {
        self.manual_gain = with_cordic(self.cordic, |c| c.db_to_amplitude(gain_db));
    }

    pub fn current_gain(&self) -> f32 {
        match self.preset {
            AgcPreset::Manual => self.manual_gain,
            AgcPreset::Off => 1.0,
            _ => self.gain,
        }
    }

    pub fn process(&mut self, iq: &mut IqBuffer, hold: &[bool]) {
        match self.preset {
            AgcPreset::Off => {}
            AgcPreset::Manual => {
                let g = self.manual_gain;
                for i in 0..DSP_BLOCK_SIZE {
                    iq.i[i] *= g;
                    iq.q[i] *= g;
                }
            }
            _ => self.process_auto(iq, hold),
        }
    }

    fn process_auto(&mut self, iq: &mut IqBuffer, hold: &[bool]) {
        for idx in 0..DSP_BLOCK_SIZE {
            let frozen = hold.get(idx).copied().unwrap_or(false);
            if !frozen {
                let mag = Self::alpha_max_mag(iq.i[idx], iq.q[idx]);
                self.mag_smooth += self.mag_coeff * (mag - self.mag_smooth);
                if mag > self.envelope {
                    self.envelope = mag;
                    if self.mag_smooth > mag * HANG_SUSTAIN {
                        self.hang_counter = self.hang_samples;
                    }
                } else if self.hang_counter > 0 {
                    self.hang_counter -= 1;
                } else if self.mag_smooth > self.envelope * ENV_HOLD_RATIO {
                    self.envelope += self.release_coeff * (self.mag_smooth - self.envelope);
                }
                let level = self.envelope.max(mag);
                if level > NOISE_GATE {
                    let target_gain = TARGET_LEVEL / level;
                    self.gain = target_gain.clamp(self.min_gain, self.max_gain);
                } else {
                    self.gain = 1.0;
                }
            }

            iq.i[idx] *= self.gain;
            iq.q[idx] *= self.gain;
        }

        if self.envelope > NOISE_GATE {
            self.current_level_db = 20.0 * libm::log10f(self.envelope);
        } else {
            self.current_level_db = -120.0;
        }
    }

    #[inline(always)]
    fn alpha_max_mag(i: f32, q: f32) -> f32 {
        let ai = if i < 0.0 { -i } else { i };
        let aq = if q < 0.0 { -q } else { q };
        if ai > aq {
            ai + 0.375 * aq
        } else {
            aq + 0.375 * ai
        }
    }

    pub fn current_level_db(&self) -> f32 {
        self.current_level_db
    }
}

const ANALOG_AGC_ATTACK_RATE: f32 = 0.02;
const ANALOG_AGC_RELEASE_RATE: f32 = 0.005;
const ANALOG_AGC_TARGET_DBFS: f32 = -12.0;

pub struct AnalogAgc {
    current_gain_dac: u16,
    target_dbfs: f32,
    attack_step: f32,
    release_step: f32,
}

impl AnalogAgc {
    pub const fn new() -> Self {
        Self {
            current_gain_dac: 2048,
            target_dbfs: ANALOG_AGC_TARGET_DBFS,
            attack_step: ANALOG_AGC_ATTACK_RATE,
            release_step: ANALOG_AGC_RELEASE_RATE,
        }
    }

    pub fn gain_db(&self) -> f32 {
        (self.current_gain_dac as f32 / 4095.0) * 45.0 - 2.5
    }

    pub fn process_adc_peak(&mut self, peak_dbfs: f32) -> u16 {
        let error = self.target_dbfs - peak_dbfs;

        if error < -1.0 {
            let step = ((-error) * self.attack_step * 4095.0 / 45.0) as i32;
            let new_dac = (self.current_gain_dac as i32 - step).max(0) as u16;
            self.current_gain_dac = new_dac;
        } else if error > 1.0 {
            let step = (error * self.release_step * 4095.0 / 45.0) as i32;
            let new_dac = (self.current_gain_dac as i32 + step).min(4095) as u16;
            self.current_gain_dac = new_dac;
        }

        self.current_gain_dac
    }
}
