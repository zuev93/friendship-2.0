use core::fmt::Write;

use heapless::String;

use crate::state::input::RadioState;
use crate::ui::paint::{Align, Painter, Rect, Run, Surface};
use crate::ui::theme::{Palette, Rgb, SCREEN_H, SCREEN_W};

pub type Text = String<16>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyState {
    Idle,
    Browse,
    Edit,
}

impl KeyState {
    pub fn of(state: &RadioState, index: u8) -> Self {
        if state.cursor_index != index {
            KeyState::Idle
        } else if state.cursor_editing {
            KeyState::Edit
        } else {
            KeyState::Browse
        }
    }
}

/// MULTI cursor stops, numbered left to right across the panel: SPECTRUM
/// legends, the MAIN strip (row 1, row 2), the METER legends (SW6, SW12),
/// outer ring before inner. Must match `main-controller/src/front_panel/cursor_fields.rs`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CursorField {
    Shift = 0,
    Bandwidth = 1,
    Band = 2,
    Mode = 3,
    Agc = 4,
    RfGain = 5,
    Preselector = 6,
    NoiseBlanker = 7,
    Power = 8,
    Clarifier = 9,
    Squelch = 10,
    Volume = 11,
}

impl CursorField {
    pub const COUNT: u8 = 12;
}

/// Which ring of a concentric knob a legend tab belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ring {
    Outer,
    Inner,
}

pub struct Kit<'a, S: Surface> {
    pub pen: Painter<'a, S>,
    pub p: &'a Palette,
}

impl<'a, S: Surface> Kit<'a, S> {
    pub fn new(s: &'a mut S, p: &'a Palette, clip: Rect) -> Self {
        Self {
            pen: Painter::new(s, clip),
            p,
        }
    }

    pub fn background(&mut self) {
        let p = self.p;
        self.pen
            .vgrad(Rect::new(0, 0, SCREEN_W, SCREEN_H), p.bg_top, p.bg_bot);
    }

    pub fn pill(&mut self, r: Rect, tone: Rgb, filled: Option<Rgb>) {
        let p = *self.p;
        let f = r.f();
        self.pen
            .rrect([f[0], f[1] + 1.0, f[2], f[3]], 4.0, p.lo, p.lo, 0.7);
        let (top, bot, gloss) = match filled {
            Some(on) if on.luma() > tone.luma() => (tone, tone.mix(p.lo, 0.3), 0.35),
            Some(_) => (tone.mix(p.hi, 0.28), tone, 0.35),
            None => (p.key_top, p.key_bot, 0.3),
        };
        self.pen.rrect(f, 4.0, top, bot, 1.0);
        self.pen
            .rrect([f[0] + 2.0, f[1] + 1.0, f[2] - 4.0, 1.0], 0.0, p.hi, p.hi, gloss);
    }

    pub fn well(&mut self, r: Rect, rad: f32) {
        let p = *self.p;
        let f = r.f();
        self.pen.rrect(f, rad, p.well_top, p.well_bot, 1.0);
        self.pen.rrect_line(f, rad, 1.0, p.lo, 0.6);
        self.pen.rrect(
            [f[0] + 3.0, f[1] + f[3] - 1.0, f[2] - 6.0, 1.0],
            0.0,
            p.hi,
            p.hi,
            0.25,
        );
    }

    pub fn key(&mut self, r: Rect, state: KeyState) -> (Rgb, Rgb) {
        let p = *self.p;
        let f = r.f();
        let (top, bot) = match state {
            KeyState::Edit => (p.edit.mix(p.hi, 0.35), p.edit),
            _ => (p.key_top, p.key_bot),
        };
        self.pen
            .rrect([f[0], f[1] + 1.0, f[2], f[3]], 4.0, p.lo, p.lo, 0.8);
        self.pen.rrect(f, 4.0, top, bot, 1.0);
        self.pen.rrect_line(f, 4.0, 1.0, p.border, 0.55);
        self.pen
            .rrect([f[0] + 3.0, f[1] + 1.0, f[2] - 6.0, 1.0], 0.0, p.hi, p.hi, 0.45);
        match state {
            KeyState::Idle => (p.dim, p.text),
            KeyState::Browse => {
                self.cursor(r);
                (p.dim, p.text)
            }
            KeyState::Edit => (p.on_edit, p.on_edit),
        }
    }

    /// The browse cursor: a ring drawn outside the item (within `grow(CURSOR_PAD)`),
    /// so no fill of the item itself (alt, edit, TX) can hide it.
    pub fn cursor(&mut self, r: Rect) {
        let p = *self.p;
        let o = r.grow(CURSOR_PAD).f();
        self.pen.rrect_line(o, 6.0, 2.0, p.browse, 1.0);
        self.pen.rrect_line(r.grow(1).f(), 5.0, 1.0, p.lo, 0.7);
    }

    /// Ring pictogram: a large ring for the outer knob, a small disc for the
    /// inner one; the ring this tab drives is drawn solid. An outer ring on its
    /// alternate is drawn swapped: a filled disc with the inner one knocked out.
    pub fn rings(&mut self, c: (f32, f32), ring: Ring, alt: bool, fg: Rgb, faint: Rgb, bg: Rgb) {
        let (cx, cy) = c;
        let outer = [cx - RING_R, cy - RING_R, RING_R * 2.0, RING_R * 2.0];
        let inner = [cx - DOT_R, cy - DOT_R, DOT_R * 2.0, DOT_R * 2.0];
        match (ring, alt) {
            (Ring::Outer, false) => {
                self.pen.rrect_line(outer, RING_R, 2.5, fg, 1.0);
                self.pen.rrect_line(inner, DOT_R, 1.2, faint, 1.0);
            }
            (Ring::Outer, true) => {
                self.pen.rrect(outer, RING_R, fg, fg, 1.0);
                self.pen.rrect(inner, DOT_R, bg, bg, 1.0);
            }
            (Ring::Inner, _) => {
                self.pen.rrect_line(outer, RING_R, 1.2, faint, 1.0);
                self.pen.rrect(inner, DOT_R, fg, fg, 1.0);
            }
        }
    }

    /// A knob legend tab: ring pictogram, caption, value. Alternate = violet fill
    /// plus the swapped pictogram and the alternate's own caption; edit = amber
    /// fill; browse = the outside cursor ring, which shows on any fill.
    pub fn legend(&mut self, r: Rect, legend: &Legend) {
        let p = *self.p;
        let f = r.f();
        let (bg, cap_fg, val_fg) = Self::legend_colors(&p, legend.state, legend.alt);
        match (legend.state, legend.alt) {
            (KeyState::Edit, _) => self.pen.rrect(f, 3.0, p.edit.mix(p.hi, 0.35), bg, 1.0),
            (_, true) => self.pen.rrect(f, 3.0, bg, bg, 1.0),
            _ => {
                self.pen.rrect(f, 3.0, p.well_top, bg, 1.0);
                self.pen.rrect_line(f, 3.0, 1.0, p.lo, 0.5);
                self.pen.rrect(
                    [f[0] + 3.0, f[1], f[2] - 6.0, 2.0],
                    1.0,
                    p.accent,
                    p.accent,
                    0.85,
                );
            }
        }
        if legend.state == KeyState::Browse {
            self.cursor(r);
        }
        let mid = (r.y0 + r.y1) as f32 * 0.5;
        let faint = cap_fg.mix(bg, 0.25);
        self.rings((r.x0 as f32 + 12.0, mid), legend.ring, legend.alt, val_fg, faint, bg);
        let val_fg = if legend.faded { cap_fg } else { val_fg };
        self.pen.label(
            Rect::new(r.x0 + LEGEND_ICON_W, r.y0, r.x1 - 2, r.y1),
            Align::Center,
            &[Run::caption(legend.caption, cap_fg), Run::value(&legend.value, val_fg)],
        );
    }

    /// Fill and text colours of a legend tab: (fill, caption, value).
    pub fn legend_colors(p: &Palette, state: KeyState, alt: bool) -> (Rgb, Rgb, Rgb) {
        match (state, alt) {
            (KeyState::Edit, _) => (p.edit, p.on_edit, p.on_edit),
            (_, true) => (p.alt, p.on_alt, p.on_alt),
            _ => (p.well_bot, p.dim, p.text),
        }
    }
}

/// Room the cursor ring takes outside an item; dirty rects grow by this much.
pub const CURSOR_PAD: i32 = 2;
/// Width of the pictogram column at the left of a legend tab.
pub const LEGEND_ICON_W: i32 = 22;
const RING_R: f32 = 7.0;
const DOT_R: f32 = 3.0;

#[derive(Clone, PartialEq, Debug)]
pub struct Legend {
    pub caption: &'static str,
    pub value: Text,
    pub ring: Ring,
    pub alt: bool,
    /// The function is off (e.g. SHIFT while the DSP filter is off): value drawn dim.
    pub faded: bool,
    pub state: KeyState,
}

pub struct Legends;

impl Legends {
    pub const ACCUMULATOR_MAX: i32 = 1000;
    pub const PLACEHOLDER: &'static str = "--";

    pub fn pct(raw: i16) -> i32 {
        raw.max(0) as i32 * 100 / Self::ACCUMULATOR_MAX
    }

    pub fn clarifier(s: &RadioState) -> Option<(&'static str, Text)> {
        if s.clarifier_mode == 0 {
            return None;
        }
        let half = Self::ACCUMULATOR_MAX / 2;
        let hz = (s.clarifier_raw as i32 - half) * 5000 / half;
        let sign = if hz < 0 { '-' } else { '+' };
        let abs = hz.abs();
        let label = if s.clarifier_mode == 1 { "RIT" } else { "XIT" };
        let mut t = Text::new();
        write!(t, "{}{}.{:02}", sign, abs / 1000, (abs % 1000) / 10).ok();
        Some((label, t))
    }

    fn text(args: core::fmt::Arguments) -> Text {
        let mut t = Text::new();
        t.write_fmt(args).ok();
        t
    }

    /// SW6 outer: RF power, alternate MIC gain.
    pub fn power(s: &RadioState) -> Legend {
        let (caption, value) = if s.power_enc_mic {
            ("MIC", Self::text(format_args!("{}", Self::pct(s.microphone_raw))))
        } else {
            ("PWR", Self::text(format_args!("{}", s.rf_power_centipercent / 100)))
        };
        Legend {
            caption,
            value,
            ring: Ring::Outer,
            alt: s.power_enc_mic,
            faded: false,
            state: KeyState::of(s, CursorField::Power as u8),
        }
    }

    /// SW6 inner: clarifier offset; the push cycles Off -> RIT -> XIT.
    pub fn clarifier_legend(s: &RadioState) -> Legend {
        let (caption, value) = match Self::clarifier(s) {
            Some((c, v)) => (c, v),
            None => ("RIT", Self::text(format_args!("OFF"))),
        };
        Legend {
            caption,
            value,
            ring: Ring::Inner,
            alt: false,
            faded: s.clarifier_mode == 0,
            state: KeyState::of(s, CursorField::Clarifier as u8),
        }
    }

    /// SW12 outer: squelch, alternate IF gain.
    pub fn squelch(s: &RadioState) -> Legend {
        let alt = s.knobs.squelch_alt;
        let raw = if alt { s.knobs.if_gain_raw } else { s.squelch_raw };
        Legend {
            caption: if alt { "IF" } else { "SQL" },
            value: Self::text(format_args!("{}", Self::pct(raw))),
            ring: Ring::Outer,
            alt,
            faded: false,
            state: KeyState::of(s, CursorField::Squelch as u8),
        }
    }

    /// SW12 inner: AF volume; the push mutes.
    pub fn volume(s: &RadioState) -> Legend {
        let value = if s.knobs.muted {
            Self::text(format_args!("MUTE"))
        } else {
            Self::text(format_args!("{}", Self::pct(s.volume_raw)))
        };
        Legend {
            caption: "VOL",
            value,
            ring: Ring::Inner,
            alt: false,
            faded: s.knobs.muted,
            state: KeyState::of(s, CursorField::Volume as u8),
        }
    }

    /// SW11 outer: DSP shift in Hz, alternate NR level; dim while the DSP filter is off.
    pub fn shift(s: &RadioState) -> Legend {
        let alt = s.knobs.shift_alt;
        let (caption, value) = if alt {
            ("NR", Self::text(format_args!("{}", Self::pct(s.knobs.nr_level_raw))))
        } else {
            ("SFT", Self::shift_hz(s.knobs.dsp_shift))
        };
        Legend {
            caption,
            value,
            ring: Ring::Outer,
            alt,
            faded: !alt && !s.knobs.dsp_filter,
            state: KeyState::of(s, CursorField::Shift as u8),
        }
    }

    pub fn shift_hz(hz: i16) -> Text {
        let a = hz.unsigned_abs();
        let sign = if hz < 0 { '-' } else { '+' };
        if hz == 0 {
            Self::text(format_args!("0"))
        } else if a >= 1000 {
            Self::text(format_args!("{}{}k", sign, a / 1000))
        } else {
            Self::text(format_args!("{}{}", sign, a))
        }
    }

    /// SW11 inner: crystal filter width.
    pub fn bandwidth(s: &RadioState) -> Legend {
        let bw = s.filter_bw_hz as u32;
        let value = if bw >= 1000 {
            Self::text(format_args!("{}.{}k", bw / 1000, (bw % 1000) / 100))
        } else {
            Self::text(format_args!("{}", bw))
        };
        Legend {
            caption: "BW",
            value,
            ring: Ring::Inner,
            alt: false,
            faded: false,
            state: KeyState::of(s, CursorField::Bandwidth as u8),
        }
    }
}
