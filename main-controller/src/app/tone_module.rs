#[cfg(target_os = "none")]
use common::PlatformMutex;
#[cfg(target_os = "none")]
use embassy_sync::mutex::Mutex;

use crate::app::events::{BUTTON_BEEP, CW_PITCH, CW_SIDETONE_ACTIVE, MODE, TONE};
use crate::app::sample_player::SoundId;
use crate::app::types::{CwPitch, Mode};
use crate::consts::AUDIO_BUFFER_SIZE;
use crate::cordic_math::CordicMutex;

const SAMPLE_RATE_HZ: u32 = 48_000;
const TONE_FREQ_HZ: u32 = 1000;
const BEEP_FREQ_HZ: u32 = 1500;
const BUTTON_BEEP_MS: u32 = 120;
const BEEP_BUFFERS: u32 =
    (BUTTON_BEEP_MS as u32 * SAMPLE_RATE_HZ) / (AUDIO_BUFFER_SIZE as u32 * 1000);
const TONE_GATE_MS: u32 = 1000;
const TONE_GATE_BUFFERS: u32 =
    (TONE_GATE_MS * SAMPLE_RATE_HZ) / (AUDIO_BUFFER_SIZE as u32 * 1000);
const SIDETONE_ENVELOPE_STEP: u16 = 455;
const SINE_LUT_BITS: u32 = 8;
const SINE_LUT_SIZE: usize = 1 << SINE_LUT_BITS;
const SINE_LUT_MASK: u32 = (SINE_LUT_SIZE as u32) - 1;

#[derive(Debug, defmt::Format)]
pub enum ToneModuleError {}

#[druzhba_macros::module(error = ToneModuleError)]
pub struct ToneModule {
    cordic: &'static CordicMutex,
    osc: ToneOsc,
    tone_button: bool,
    beep_remaining: u32,
    gate_remaining: u32,
    gate_on: bool,
    sidetone_osc: ToneOsc,
    sidetone_active: bool,
    sidetone_envelope: u16,

    #[dep(MODE)]
    mode: Mode,
    #[dep(TONE)]
    tone_active: bool,
    #[dep(BUTTON_BEEP)]
    beep: (),
    #[dep(CW_SIDETONE_ACTIVE)]
    sidetone_dep: bool,
    #[dep(CW_PITCH)]
    pitch: CwPitch,
}

impl ToneModule {
    pub fn new(cordic: &'static CordicMutex) -> Self {
        Self {
            cordic,
            osc: ToneOsc::new(TONE_FREQ_HZ),
            tone_button: false,
            beep_remaining: 0,
            gate_remaining: TONE_GATE_BUFFERS,
            gate_on: true,
            sidetone_osc: ToneOsc::new(700),
            sidetone_active: false,
            sidetone_envelope: 0,
            mode: Mode::StandBy,
            tone_active: false,
            beep: (),
            sidetone_dep: false,
            pitch: CwPitch::new(700),
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn set_tone_active(&mut self, active: bool) {
        self.tone_button = active;
        self.tone_active = active;
    }

    pub fn next_buffer(&mut self) -> [u16; AUDIO_BUFFER_SIZE] {
        let mut buffer = [32768u16; AUDIO_BUFFER_SIZE];

        let mode_audio = matches!(
            self.mode,
            Mode::WarmUp | Mode::Rx | Mode::Tx | Mode::CoolDown
        );
        if !mode_audio && !self.tone_button && self.beep_remaining == 0 && !self.sidetone_active {
            return buffer;
        }

        let mut freq = None;
        if mode_audio {
            if self.gate_remaining == 0 {
                self.gate_on = !self.gate_on;
                self.gate_remaining = TONE_GATE_BUFFERS;
            }
            self.gate_remaining = self.gate_remaining.saturating_sub(1);
            if self.gate_on {
                freq = Some(TONE_FREQ_HZ);
            }
        } else if self.tone_button {
            freq = Some(TONE_FREQ_HZ);
        } else if self.beep_remaining > 0 {
            freq = Some(BEEP_FREQ_HZ);
            self.beep_remaining -= 1;
        }

        let sidetone_rendering = self.sidetone_active || self.sidetone_envelope > 0;

        if let Some(f) = freq {
            if f > 0 && !sidetone_rendering {
                self.osc.set_freq(f);
                for sample in buffer.iter_mut() {
                    *sample = self.osc.next_sine_sample(self.cordic);
                }
            }
        }
        if sidetone_rendering {
            for sample in buffer.iter_mut() {
                if self.sidetone_active {
                    self.sidetone_envelope = self
                        .sidetone_envelope
                        .saturating_add(SIDETONE_ENVELOPE_STEP)
                        .min(u16::MAX);
                } else {
                    self.sidetone_envelope = self
                        .sidetone_envelope
                        .saturating_sub(SIDETONE_ENVELOPE_STEP);
                }
                let raw = self.sidetone_osc.next_sine_sample(self.cordic);
                *sample = ((raw as u32 * self.sidetone_envelope as u32) >> 16) as u16;
            }
        }

        buffer
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        mutex: &'static Mutex<PlatformMutex, Self>,
        _spawner: embassy_executor::SendSpawner,
    ) {
        crate::app::audio_module::attach_tone(mutex);
    }


    async fn shutdown(&mut self) -> Result<(), ToneModuleError> {
        self.beep_remaining = 0;
        crate::app::sample_player::request(SoundId::Shutdown);
        crate::app::sample_player::wait_sound_idle().await;
        Ok(())
    }

    async fn update(&mut self, change: ToneModuleDepChange) -> Result<(), ToneModuleError> {
        match change {
            ToneModuleDepChange::mode { to, .. } => {
                if to == Mode::WarmUp {
                    self.beep_remaining = 0;
                    crate::app::sample_player::request(SoundId::Startup);
                } else if to == Mode::CoolDown || to == Mode::StandBy {
                    self.beep_remaining = 0;
                }
            }
            ToneModuleDepChange::tone_active { to, .. } => self.tone_button = to,
            ToneModuleDepChange::beep { .. } => {
                if !crate::app::sample_player::is_active()
                    && !crate::app::sample_player::stream_keepalive()
                {
                    self.beep_remaining = BEEP_BUFFERS;
                }
            }
            ToneModuleDepChange::sidetone_dep { to, .. } => self.sidetone_active = to,
            ToneModuleDepChange::pitch { to, .. } => self.sidetone_osc.set_freq(to.raw() as u32),
        }
        Ok(())
    }
}

fn phase_step_u32(freq_hz: u32, sample_rate_hz: u32) -> u32 {
    let _ = sample_rate_hz;
    let lo = freq_hz.wrapping_mul(89_478);
    let hi = freq_hz.wrapping_mul(485) / 1_000;
    lo.wrapping_add(hi)
}

struct ToneOsc {
    phase: u32,
    phase_step: u32,
}

impl ToneOsc {
    fn new(freq: u32) -> Self {
        let mut osc = Self {
            phase: 0,
            phase_step: 0,
        };
        osc.set_freq(freq);
        osc
    }

    fn set_freq(&mut self, freq: u32) {
        self.phase_step = phase_step_u32(freq, SAMPLE_RATE_HZ);
    }

    fn next_sine_sample(&mut self, _cordic: &'static CordicMutex) -> u16 {
        let lut = sine_lut();
        let idx = ((self.phase >> (32 - SINE_LUT_BITS)) & SINE_LUT_MASK) as usize;
        let idx2 = (idx + 1) & SINE_LUT_MASK as usize;
        let frac = (self.phase >> (32 - SINE_LUT_BITS - 8)) & 0xFF;
        let a = lut[idx] as i32 - 32768;
        let b = lut[idx2] as i32 - 32768;
        let s = a + (((b - a) * frac as i32) >> 8);
        self.phase = self.phase.wrapping_add(self.phase_step);
        (s + 32768).clamp(0, 65535) as u16
    }
}

fn sine_lut() -> &'static [u16; SINE_LUT_SIZE] {
    use embassy_sync::once_lock::OnceLock;
    static LUT: OnceLock<[u16; SINE_LUT_SIZE]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [32768u16; SINE_LUT_SIZE];
        for i in 0..SINE_LUT_SIZE {
            let angle = core::f32::consts::TAU * (i as f32) / (SINE_LUT_SIZE as f32);
            let s = libm::sinf(angle);
            table[i] = ((s * 32767.0) as i32 + 32768).clamp(0, 65535) as u16;
        }
        table
    })
}
