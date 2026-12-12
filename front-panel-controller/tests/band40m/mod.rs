//! Realistic test content for the SPECTRUM screen: 40 m at a 100 kHz span,
//! one line per waterfall row (15 rows/s), oldest first. Shared by the
//! screenshot and redraw tests.

#![allow(dead_code)]

use druzhba_common::protocol_types::{SweepStatus, WATERFALL_BINS};
use druzhba_front_panel_controller::state::input::WaterfallLineData;
use druzhba_front_panel_controller::ui::spectrum_screen::{ScopeMarks, WaterfallDisplayBuffer};

const W: usize = WATERFALL_BINS;
pub const CENTER_HZ: u32 = 7_100_000;
pub const SPAN_HZ: u32 = 100_000;
const HZ_PER_PX: f32 = SPAN_HZ as f32 / W as f32;
/// Lines generated: more than the waterfall shows, for history and peaks.
pub const HISTORY: usize = 140;
const ROWS_PER_SEC: usize = 15;


/// Small deterministic PRNG so the mocks are reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Roughly Gaussian (sum of three uniforms), unit sigma.
    fn gauss(&mut self) -> f32 {
        (self.next() + self.next() + self.next() - 1.5) * 2.0
    }
}

fn px_of(hz: i32) -> f32 {
    W as f32 / 2.0 + (hz - CENTER_HZ as i32) as f32 / HZ_PER_PX
}

/// 40 m at 100 kHz span on a quiet-ish evening: sloped and drifting noise
/// floor with a static crash, FT8 at 7.074, a PSK cluster, three CW signals
/// (one near the floor), LSB phone with talk/listen periods and QSB, the
/// tuned LSB station under the passband, and a steady carrier.
pub struct Band {
    pub rows: Vec<[i8; W]>,
}

impl Band {
    pub fn new() -> Self {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut rows = Vec::with_capacity(HISTORY);
        for t in 0..HISTORY {
            let mut p = [0f32; W];
            let drift = 2.5 * (t as f32 / 23.0).sin();
            let crash = if t == 41 || t == 42 { 9.0 } else { 0.0 };
            for (x, v) in p.iter_mut().enumerate() {
                let slope = -114.0 + 6.0 * x as f32 / W as f32;
                let hump = 3.0 * (-((x as f32 - 175.0) / 40.0).powi(2)).exp();
                *v = slope + hump + drift + crash + 2.6 * rng.gauss();
            }
            Self::ft8(&mut p, t, &mut rng);
            Self::psk(&mut p, &mut rng);
            Self::cw(&mut p, t, 7_056_200, -79.0, 0b1110_1011_1010_0010, &mut rng);
            Self::cw(&mut p, t, 7_058_900, -93.0, 0b1011_1000_1110_1110, &mut rng);
            Self::cw(&mut p, t, 7_061_300, -103.0, 0b1110_1110_1000_1011, &mut rng);
            Self::phone(&mut p, t, 7_090_000, -66.0, 0, &mut rng);
            Self::phone(&mut p, t, 7_100_000, -57.0, 40, &mut rng);
            Self::phone(&mut p, t, 7_118_000, -74.0, 61, &mut rng);
            Self::phone(&mut p, t, 7_131_500, -86.0, 20, &mut rng);
            Self::phone(&mut p, t, 7_145_600, -96.0, 7, &mut rng);
            Self::carrier(&mut p, 7_140_000, -52.0, &mut rng);
            // A weak carrier drifting up through the band (an unstable rig).
            Self::carrier(&mut p, 7_106_000 + 18 * t as i32, -90.0, &mut rng);
            let mut row = [0i8; W];
            for (o, v) in row.iter_mut().zip(p) {
                *o = v.clamp(-127.0, -10.0).round() as i8;
            }
            rows.push(row);
        }
        Self { rows }
    }

    fn add(p: &mut [f32; W], x: f32, dbm: f32) {
        let i = x.round() as i32;
        if (0..W as i32).contains(&i) {
            let v = &mut p[i as usize];
            // Power sum in dB, so a signal on top of noise reads right.
            *v = 10.0 * (10f32.powf(*v / 10.0) + 10f32.powf(dbm / 10.0)).log10();
        }
    }

    fn carrier(p: &mut [f32; W], hz: i32, dbm: f32, rng: &mut Rng) {
        let x = px_of(hz);
        let level = dbm + 0.8 * rng.gauss();
        Self::add(p, x, level);
        Self::add(p, x - 1.0, level - 17.0);
        Self::add(p, x + 1.0, level - 17.0);
    }

    fn cw(p: &mut [f32; W], t: usize, hz: i32, dbm: f32, keying: u16, rng: &mut Rng) {
        if keying >> (15 - (t / 2) % 16) & 1 == 1 {
            Self::carrier(p, hz, dbm + 2.0 * rng.gauss(), rng);
        }
    }

    fn ft8(p: &mut [f32; W], t: usize, rng: &mut Rng) {
        let slot = (t + 30) / (15 * ROWS_PER_SEC / 4);
        if (t + 30) % (15 * ROWS_PER_SEC / 4) < 3 {
            return; // gap between transmit slots
        }
        for k in 0..9u32 {
            let seed = (slot as u32 * 7919 + k * 104_729) % 1000;
            if seed % 3 == 0 {
                continue;
            }
            let hz = 7_074_200 + (seed as i32 * 27) % 2_800;
            let level = -96.0 + (seed % 23) as f32 + 1.5 * rng.gauss();
            Self::add(p, px_of(hz), level);
        }
    }

    fn psk(p: &mut [f32; W], rng: &mut Rng) {
        for (hz, dbm) in [(7_070_400, -95.0), (7_070_900, -99.0), (7_071_600, -91.0)] {
            Self::add(p, px_of(hz), dbm + 1.5 * rng.gauss());
        }
    }

    fn phone(p: &mut [f32; W], t: usize, hz: i32, dbm: f32, phase: usize, rng: &mut Rng) {
        // Over about 3 s, then about 2.5 s of listening.
        if (t + phase) % 85 >= 48 {
            return;
        }
        // Words with short gaps between them, syllables inside a word.
        let k = (t + phase) as u32;
        let word = (k / 5).wrapping_mul(2_654_435_761) >> 28;
        if word < 3 || rng.next() < 0.08 {
            return;
        }
        let syllable = (k as f32 * 1.9).sin() * 0.5 + 0.5;
        let qsb = 4.0 * ((t + phase) as f32 / 19.0).sin();
        let base = dbm + qsb - 10.0 * (1.0 - syllable) + 2.5 * rng.gauss();
        // Two formants that move from syllable to syllable.
        let f1 = 450.0 + 350.0 * rng.next();
        let f2 = 1_200.0 + 1_200.0 * rng.next();
        let carrier = px_of(hz);
        // LSB: voice energy 300..2700 Hz below the suppressed carrier.
        let mut f: f32 = 300.0;
        while f <= 2_700.0 {
            let shape = (-(f - f1).abs() / 260.0 * 6.0)
                .max(-(f - f2).abs() / 420.0 * 6.0 - 7.0)
                .max(-22.0)
                - 4.0 * f / 2_700.0;
            Self::add(p, carrier - f / HZ_PER_PX, base + shape + 2.5 * rng.gauss());
            f += HZ_PER_PX / 2.0;
        }
    }
}

pub fn line(bins: &[i8; W]) -> WaterfallLineData {
    WaterfallLineData {
        center_freq: CENTER_HZ,
        span_hz: SPAN_HZ,
        sweep_status: SweepStatus::Sweeping,
        live_start: 0,
        live_end: W as u8,
        bins: *bins,
    }
}

/// A display buffer fed with every line of the band, newest last, tuned
/// where `marks` say (so rows carry the passband trail).
pub fn buffer(band: &Band, marks: ScopeMarks) -> WaterfallDisplayBuffer {
    let mut buf = WaterfallDisplayBuffer::new();
    buf.set_marks(marks);
    for row in &band.rows {
        buf.push(&line(row));
    }
    buf
}
