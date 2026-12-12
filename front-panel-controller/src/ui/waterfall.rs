//! Waterfall colouring: the palettes offered in Menu > Display > Waterfall,
//! the 256-entry colour table each one is baked into, and the auto noise
//! floor that decides which dBm value lands on which table entry.

use core::sync::atomic::{AtomicU8, Ordering};

use embedded_graphics::pixelcolor::{raw::RawU16, Rgb565};
use embedded_graphics::prelude::*;

use crate::state::input::WATERFALL_BINS;
use crate::ui::theme::{Palette, Rgb};

/// Waterfall palette, chosen at run time like the theme. Not persisted: the
/// front has no settings store yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WfPalette {
    Spectral = 0,
    Ice = 1,
    Ember = 2,
    Phosphor = 3,
}

static WF_PALETTE: AtomicU8 = AtomicU8::new(WfPalette::Spectral as u8);

type Stops = &'static [(f32, u32)];

impl WfPalette {
    pub const ALL: [WfPalette; 4] = [Self::Spectral, Self::Ice, Self::Ember, Self::Phosphor];

    pub fn current() -> Self {
        Self::from_u8(WF_PALETTE.load(Ordering::Relaxed))
    }

    pub fn set(p: Self) {
        WF_PALETTE.store(p as u8, Ordering::Relaxed);
    }

    pub fn from_u8(v: u8) -> Self {
        *Self::ALL.get(v as usize).unwrap_or(&Self::Spectral)
    }

    pub fn next(self) -> Self {
        Self::from_u8((self as u8 + 1) % Self::ALL.len() as u8)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Spectral => "Spectral",
            Self::Ice => "Ice",
            Self::Ember => "Ember",
            Self::Phosphor => "Phosphor",
        }
    }

    /// Colour stops from the noise floor (0) to the strongest signal (1).
    /// The dark set starts near black; the light set starts at the light
    /// theme's paper tone and darkens toward ink.
    fn stops(self, dark: bool) -> Stops {
        match (self, dark) {
            (Self::Spectral, true) => &[
                (0.00, 0x03060f),
                (0.16, 0x0b1d5c),
                (0.34, 0x1565c0),
                (0.50, 0x00b8d4),
                (0.64, 0x5ed16a),
                (0.78, 0xffd54f),
                (0.90, 0xff6e40),
                (1.00, 0xffffff),
            ],
            (Self::Spectral, false) => &[
                (0.00, 0xeef3f9),
                (0.18, 0xbcd4ee),
                (0.38, 0x5b9fdb),
                (0.55, 0x1d6db5),
                (0.68, 0x2e9a48),
                (0.80, 0xe0a000),
                (0.91, 0xd9480f),
                (1.00, 0x6e0a0a),
            ],
            (Self::Ice, true) => &[
                (0.00, 0x02070f),
                (0.22, 0x06264a),
                (0.45, 0x0d65a3),
                (0.66, 0x2fb3e3),
                (0.85, 0xa6ecff),
                (1.00, 0xffffff),
            ],
            (Self::Ice, false) => &[
                (0.00, 0xf0f5fb),
                (0.25, 0xb4d5ef),
                (0.50, 0x4b97d3),
                (0.75, 0x0f548f),
                (1.00, 0x021a33),
            ],
            (Self::Ember, true) => &[
                (0.00, 0x040209),
                (0.20, 0x2a0b4f),
                (0.40, 0x6a1a7a),
                (0.58, 0xb3305f),
                (0.74, 0xea5a2c),
                (0.88, 0xfbb32f),
                (1.00, 0xfcffa4),
            ],
            (Self::Ember, false) => &[
                (0.00, 0xf7f2ee),
                (0.28, 0xf2c9a3),
                (0.52, 0xe27a3c),
                (0.72, 0xb3305f),
                (0.88, 0x5a157a),
                (1.00, 0x1a0533),
            ],
            (Self::Phosphor, true) => &[
                (0.00, 0x010603),
                (0.30, 0x05331a),
                (0.58, 0x15a048),
                (0.80, 0x7dff9e),
                (1.00, 0xf0fff2),
            ],
            (Self::Phosphor, false) => &[
                (0.00, 0xf1f7f2),
                (0.32, 0xb1dfbd),
                (0.60, 0x3aa158),
                (0.82, 0x0f6a2e),
                (1.00, 0x032611),
            ],
        }
    }

    fn at(self, dark: bool, t: f32) -> Rgb {
        let stops = self.stops(dark);
        let t = t.clamp(0.0, 1.0);
        for w in stops.windows(2) {
            let ((t0, c0), (t1, c1)) = (w[0], w[1]);
            if t <= t1 {
                return Rgb::hex(c0).mix(Rgb::hex(c1), (t - t0) / (t1 - t0));
            }
        }
        Rgb::hex(stops[stops.len() - 1].1)
    }
}

/// One palette baked for one theme: 256 RGB565 values, looked up once per
/// waterfall pixel. Rebuilt only when the palette or the theme changes.
pub struct WaterfallLut {
    key: u8,
    px: [u16; 256],
}

impl WaterfallLut {
    const NONE: u8 = u8::MAX;
    /// Slight gamma so weak signals separate from the noise.
    const GAMMA: f32 = 0.85;

    pub const fn new() -> Self {
        Self { key: Self::NONE, px: [0; 256] }
    }

    pub fn for_palette(p: &Palette) -> Self {
        let mut lut = Self::new();
        lut.sync(p);
        lut
    }

    /// Bake the current waterfall palette for `p`'s theme. True when the
    /// table changed, so everything coloured with the old one is stale.
    pub fn sync(&mut self, p: &Palette) -> bool {
        let wf = WfPalette::current();
        let key = (wf as u8) << 1 | p.dark as u8;
        if key == self.key {
            return false;
        }
        for (i, px) in self.px.iter_mut().enumerate() {
            let t = libm::powf(i as f32 / 255.0, Self::GAMMA);
            *px = RawU16::from(wf.at(p.dark, t).to565(0.5)).into_inner();
        }
        self.key = key;
        true
    }

    pub fn raw(&self, level: u8) -> u16 {
        self.px[level as usize]
    }

    pub fn rgb(&self, level: u8) -> Rgb {
        Rgb::from565(Rgb565::from(RawU16::new(self.px[level as usize])))
    }

    /// The colour with no signal: empty rows and missing data.
    pub fn floor_raw(&self) -> u16 {
        self.px[0]
    }
}

impl Default for WaterfallLut {
    fn default() -> Self {
        Self::new()
    }
}

/// Auto reference level. Each line's noise estimate is the 20th percentile
/// of its bins, taken from a 256-slot histogram over the i8 dBm values (no
/// sort); a one-pole filter (k = 1/16) smooths it across lines, so signals
/// do not pull it up and a static crash does not make it jump. Waterfall
/// colours span `floor - 1` .. `floor + RANGE_DB`.
pub struct AutoFloor;

impl AutoFloor {
    pub const RANGE_DB: f32 = 52.0;
    /// Missing data in a line: not counted.
    pub const NO_DATA: i8 = -128;
    const SMOOTH: f32 = 1.0 / 16.0;

    pub fn percentile(line: &[i8; WATERFALL_BINS]) -> Option<i8> {
        let mut hist = [0u16; 256];
        let mut n = 0usize;
        for &v in line {
            if v != Self::NO_DATA {
                hist[(v as i32 + 128) as usize] += 1;
                n += 1;
            }
        }
        if n == 0 {
            return None;
        }
        let mut seen = 0usize;
        for (i, count) in hist.iter().enumerate() {
            seen += *count as usize;
            if seen * 5 >= n {
                return Some((i as i32 - 128) as i8);
            }
        }
        None
    }

    /// Fold one line into the smoothed floor (`None` until the first line).
    pub fn track(floor: &mut Option<f32>, line: &[i8; WATERFALL_BINS]) {
        if let Some(p) = Self::percentile(line) {
            let p = p as f32;
            *floor = Some(match *floor {
                Some(f) => f + (p - f) * Self::SMOOTH,
                None => p,
            });
        }
    }

    /// Table index for `dbm` against `floor`.
    pub fn level(dbm: i8, floor: f32) -> u8 {
        let t = (dbm as f32 - (floor - 1.0)) / (Self::RANGE_DB + 1.0);
        (t.clamp(0.0, 1.0) * 255.0) as u8
    }
}
