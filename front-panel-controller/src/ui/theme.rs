use core::sync::atomic::{AtomicU8, Ordering};

use embedded_graphics::{
    mono_font::{
        ascii::{FONT_10X20, FONT_9X18_BOLD},
        MonoFont,
    },
    pixelcolor::Rgb565,
    prelude::RgbColor,
};

pub const SCREEN_W: i32 = 240;
pub const SCREEN_H: i32 = 135;
pub const LABEL_SAFE_ROWS: i32 = 6;
pub const SAFE_TOP: i32 = LABEL_SAFE_ROWS;
pub const SAFE_BOTTOM: i32 = SCREEN_H - LABEL_SAFE_ROWS;
pub const MIN_LABEL_FONT: &MonoFont<'static> = &FONT_9X18_BOLD;
pub const VALUE_FONT: &MonoFont<'static> = &FONT_10X20;

pub const STATUS_ROW: [i32; 2] = [7, 26];
pub const KEY_ROWS: [i32; 2] = [85, 107];
pub const KEY_H: i32 = 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Rgb {
    pub const fn hex(v: u32) -> Self {
        Self {
            r: ((v >> 16) & 0xff) as f32,
            g: ((v >> 8) & 0xff) as f32,
            b: (v & 0xff) as f32,
        }
    }

    pub fn mix(self, o: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (o.r - self.r) * t,
            g: self.g + (o.g - self.g) * t,
            b: self.b + (o.b - self.b) * t,
        }
    }

    pub fn to565(self, bias: f32) -> Rgb565 {
        let q = |v: f32, m: f32| ((v * (m / 255.0) + bias) as i32).clamp(0, m as i32) as u8;
        Rgb565::new(q(self.r, 31.0), q(self.g, 63.0), q(self.b, 31.0))
    }

    pub fn from565(c: Rgb565) -> Self {
        Self {
            r: c.r() as f32 * (255.0 / 31.0),
            g: c.g() as f32 * (255.0 / 63.0),
            b: c.b() as f32 * (255.0 / 31.0),
        }
    }

    pub fn luma(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg_top: Rgb,
    pub bg_bot: Rgb,
    pub well_top: Rgb,
    pub well_bot: Rgb,
    pub key_top: Rgb,
    pub key_bot: Rgb,
    pub hi: Rgb,
    pub lo: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub dim: Rgb,
    pub digit_top: Rgb,
    pub digit_bot: Rgb,
    pub digit_shadow: Rgb,
    pub accent: Rgb,
    pub browse: Rgb,
    pub select: Rgb,
    pub on_select: Rgb,
    pub edit: Rgb,
    pub on_edit: Rgb,
    pub alt: Rgb,
    pub on_alt: Rgb,
    pub rx: Rgb,
    pub on_rx: Rgb,
    pub tx: Rgb,
    pub on_tx: Rgb,
    pub over: Rgb,
    pub needle: Rgb,
    pub peak: Rgb,
    pub bar_on: Rgb,
    pub bar_warn: Rgb,
    pub bar_bad: Rgb,
    pub bar_off: Rgb,
    /// SPECTRUM scope background, top and bottom.
    pub scope_top: Rgb,
    pub scope_bot: Rgb,
    /// Live spectrum trace.
    pub trace: Rgb,
    /// Passband trail baked into the waterfall.
    pub trail: Rgb,
    /// Dark theme: waterfall palettes use their dark stop set.
    pub dark: bool,
}

impl Palette {
    pub const DARK: Palette = Palette {
        bg_top: Rgb::hex(0x10264f),
        bg_bot: Rgb::hex(0x040a1a),
        well_top: Rgb::hex(0x030915),
        well_bot: Rgb::hex(0x0a1730),
        key_top: Rgb::hex(0x314c7a),
        key_bot: Rgb::hex(0x172a52),
        hi: Rgb::hex(0x8eaee0),
        lo: Rgb::hex(0x01040c),
        border: Rgb::hex(0x0b1a38),
        text: Rgb::hex(0xf4f8ff),
        dim: Rgb::hex(0xb4c8e8),
        digit_top: Rgb::hex(0xffffff),
        digit_bot: Rgb::hex(0xc9dcf5),
        digit_shadow: Rgb::hex(0x000000),
        accent: Rgb::hex(0x7fe4ff),
        browse: Rgb::hex(0x3fe0ff),
        select: Rgb::hex(0x3fe0ff),
        on_select: Rgb::hex(0x031424),
        edit: Rgb::hex(0xffc93c),
        on_edit: Rgb::hex(0x231600),
        alt: Rgb::hex(0xc9a4ff),
        on_alt: Rgb::hex(0x1a0b33),
        rx: Rgb::hex(0x2fd673),
        on_rx: Rgb::hex(0x02170a),
        tx: Rgb::hex(0xd0202c),
        on_tx: Rgb::hex(0xffffff),
        over: Rgb::hex(0xff6b6b),
        needle: Rgb::hex(0xff3b30),
        peak: Rgb::hex(0xffc93c),
        bar_on: Rgb::hex(0x4fd8ff),
        bar_warn: Rgb::hex(0xffc93c),
        bar_bad: Rgb::hex(0xff4a4a),
        bar_off: Rgb::hex(0x1b2c50),
        scope_top: Rgb::hex(0x020611),
        scope_bot: Rgb::hex(0x081428),
        trace: Rgb::hex(0xf4f8ff),
        trail: Rgb::hex(0xffffff),
        dark: true,
    };

    pub const LIGHT: Palette = Palette {
        bg_top: Rgb::hex(0xf2f6fb),
        bg_bot: Rgb::hex(0xcfdbea),
        well_top: Rgb::hex(0xc4d1e3),
        well_bot: Rgb::hex(0xe6edf6),
        key_top: Rgb::hex(0xffffff),
        key_bot: Rgb::hex(0xdbe4f0),
        hi: Rgb::hex(0xffffff),
        lo: Rgb::hex(0x8c9cb4),
        border: Rgb::hex(0x8193ae),
        text: Rgb::hex(0x0b1a33),
        dim: Rgb::hex(0x3f5476),
        digit_top: Rgb::hex(0x0a1834),
        digit_bot: Rgb::hex(0x1d3563),
        digit_shadow: Rgb::hex(0xffffff),
        accent: Rgb::hex(0x005b8a),
        browse: Rgb::hex(0x0077c0),
        select: Rgb::hex(0x0067a6),
        on_select: Rgb::hex(0xffffff),
        edit: Rgb::hex(0xffb51f),
        on_edit: Rgb::hex(0x241700),
        alt: Rgb::hex(0x6a3fb5),
        on_alt: Rgb::hex(0xffffff),
        rx: Rgb::hex(0x0e6a32),
        on_rx: Rgb::hex(0xffffff),
        tx: Rgb::hex(0xb3131f),
        on_tx: Rgb::hex(0xffffff),
        over: Rgb::hex(0xa50f1a),
        needle: Rgb::hex(0xd0101c),
        peak: Rgb::hex(0xc77d00),
        bar_on: Rgb::hex(0x0077c0),
        bar_warn: Rgb::hex(0xd29000),
        bar_bad: Rgb::hex(0xc0141f),
        bar_off: Rgb::hex(0xc3cfe0),
        scope_top: Rgb::hex(0xfbfdff),
        scope_bot: Rgb::hex(0xe2eaf4),
        trace: Rgb::hex(0x0b1a33),
        trail: Rgb::hex(0x0b1a33),
        dark: false,
    };

    pub fn active() -> &'static Palette {
        Theme::current().palette()
    }

    pub fn bg_at(&self, y: i32) -> Rgb {
        self.bg_top.mix(self.bg_bot, y as f32 / (SCREEN_H - 1) as f32)
    }
}

/// Runtime colour theme, chosen in the menu (Display > Theme). Every screen
/// compares `Theme::current()` with the theme it last painted and repaints in
/// full when it changed. Not persisted: the front has no settings store yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Dark = 0,
    Light = 1,
}

static THEME: AtomicU8 = AtomicU8::new(Theme::Dark as u8);

impl Theme {
    pub fn current() -> Self {
        Self::from_u8(THEME.load(Ordering::Relaxed))
    }

    pub fn set(theme: Self) {
        THEME.store(theme as u8, Ordering::Relaxed);
    }

    pub fn from_u8(v: u8) -> Self {
        if v == Theme::Light as u8 {
            Theme::Light
        } else {
            Theme::Dark
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Theme::Dark => Theme::Light,
            Theme::Light => Theme::Dark,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => "Dark",
            Theme::Light => "Light",
        }
    }

    pub fn palette(self) -> &'static Palette {
        match self {
            Theme::Dark => &Palette::DARK,
            Theme::Light => &Palette::LIGHT,
        }
    }
}
