use core::fmt::Write;

use crate::state::input::{IfGainMode, Mode, PreselectorMode, RadioState, RfGainMode, TransmitMode};
use crate::ui::numerals::{Face, SlotKind};
use crate::ui::paint::{Align, Rect, Regions, Run, RunWidths, Surface};
use crate::ui::theme::{Palette, Rgb, KEY_H, KEY_ROWS, STATUS_ROW};
use crate::ui::widgets::{CursorField, KeyState, Kit, Text, CURSOR_PAD};

pub struct MainScreen;

struct Field {
    caption: Option<&'static str>,
    value: &'static str,
    unit: Option<&'static str>,
    cursor: Option<u8>,
}

impl MainScreen {
    const STATUS: Rect = Rect::new(0, 6, 240, 28);
    const FREQ: Rect = Rect::new(0, 28, 240, 84);
    const KEY_X: [i32; 3] = [5, 83, 161];
    const KEY_W: i32 = 74;
    const RIGHT: i32 = 234;

    pub fn render<S: Surface>(s: &mut S, p: &Palette, state: &RadioState, errors: u32) {
        Self::render_regions(s, p, state, errors, &Regions::full());
    }

    pub fn render_regions<S: Surface>(
        s: &mut S,
        p: &Palette,
        state: &RadioState,
        errors: u32,
        regions: &Regions,
    ) {
        for clip in regions.as_slice() {
            let mut kit = Kit::new(s, p, *clip);
            kit.background();
            Self::status(&mut kit, state, errors);
            Face::draw(&mut kit.pen, p, state.frequency);
            kit.pen.label(
                Face::unit_frame(),
                Align::Right(2),
                &[Run::caption("MHz", p.dim)],
            );
            kit.pen.rrect(
                Face::underline(state.knobs.vfo_coarse),
                1.2,
                p.accent,
                p.accent,
                1.0,
            );
            Self::keys(&mut kit, state);
        }
    }

    pub fn dirty(
        prev: Option<(&RadioState, u32)>,
        next: &RadioState,
        errors: u32,
    ) -> Regions {
        let Some((p, prev_errors)) = prev else {
            return Regions::full();
        };
        let mut out = Regions::new();
        if p.mode != next.mode
            || p.nb_active != next.nb_active
            || prev_errors != errors
            || p.knobs.nr != next.knobs.nr
            || p.knobs.vfo_lock != next.knobs.vfo_lock
        {
            out.add(Self::STATUS);
        }
        if p.knobs.vfo_coarse != next.knobs.vfo_coarse {
            out.add(Face::underline_rect(false));
            out.add(Face::underline_rect(true));
        }
        let (a, b) = (Face::digits(p.frequency), Face::digits(next.frequency));
        for slot in Face::SLOTS.iter() {
            if let SlotKind::Digit(i) = slot.kind {
                if a[i] != b[i] {
                    out.add(slot.ink());
                }
            }
        }
        let (fa, fb) = (Self::fields(p), Self::fields(next));
        for (i, (x, y)) in fa.iter().zip(fb.iter()).enumerate() {
            let state_a = x.cursor.map(|c| KeyState::of(p, c));
            let state_b = y.cursor.map(|c| KeyState::of(next, c));
            if x.value != y.value || state_a != state_b {
                out.add(Self::key_rect(i).grow(CURSOR_PAD));
            }
        }
        if out.as_slice().len() >= Regions::MAX {
            return Self::bands(&out);
        }
        out
    }

    /// MULTI strip keys as (cursor index, rect), row 1 then row 2, left to right.
    pub fn cursor_stops(s: &RadioState) -> [(Option<u8>, Rect); 6] {
        let f = Self::fields(s);
        core::array::from_fn(|i| (f[i].cursor, Self::key_rect(i)))
    }

    fn bands(r: &Regions) -> Regions {
        let mut out = Regions::new();
        for band in [Self::STATUS, Self::FREQ, Rect::new(0, 83, 240, 130)] {
            if r.as_slice().iter().any(|x| x.intersect(band).is_some()) {
                out.add(band);
            }
        }
        out
    }

    fn key_rect(i: usize) -> Rect {
        let x = Self::KEY_X[i % 3];
        let y = KEY_ROWS[i / 3];
        Rect::new(x, y, x + Self::KEY_W, y + KEY_H)
    }

    fn mode_badge(p: &Palette, mode: Mode) -> (&'static str, Rgb, Option<Rgb>) {
        match mode {
            Mode::Rx => ("RX", p.rx, Some(p.on_rx)),
            Mode::Tx => ("TX", p.tx, Some(p.on_tx)),
            Mode::StandBy => ("STBY", p.dim, None),
            Mode::Booting => ("BOOT", p.accent, None),
            Mode::WarmUp(_) => ("WARM", p.edit, Some(p.on_edit)),
            Mode::CoolDown => ("COOL", p.edit, Some(p.on_edit)),
            Mode::Degraded => ("FAULT", p.tx, Some(p.on_tx)),
        }
    }

    fn status<S: Surface>(kit: &mut Kit<'_, S>, state: &RadioState, errors: u32) {
        if !kit.pen.touches(Self::STATUS) {
            return;
        }
        let p = *kit.p;
        let [y0, y1] = STATUS_ROW;
        let (word, tone, on) = Self::mode_badge(&p, state.mode);
        let fg = on.unwrap_or(tone);
        let run = [Run::caption(word, fg)];
        let badge = Rect::new(6, y0, 6 + (RunWidths::total(&run) + 16).max(36), y1);
        kit.pill(badge, tone, on);
        kit.pen.label(badge, Align::Center, &run);
        let mut x = badge.x1 + 4;
        for (on, flag) in [(state.nb_active, "NB"), (state.knobs.nr, "NR")] {
            if on {
                let r = Rect::new(x, y0, x + 30, y1);
                kit.pill(r, p.accent, None);
                kit.pen
                    .label(r, Align::Center, &[Run::caption(flag, p.accent)]);
                x = r.x1 + 4;
            }
        }
        if errors > 0 {
            let mut t = Text::new();
            write!(t, "E{}", errors.min(999)).ok();
            let run = [Run::caption(&t, p.on_tx)];
            let r = Rect::new(x, y0, x + RunWidths::total(&run) + 12, y1);
            kit.pill(r, p.tx, Some(p.on_tx));
            kit.pen.label(r, Align::Center, &run);
        }
        if state.knobs.vfo_lock {
            let run = [Run::caption("LOCK", p.on_edit)];
            let w = RunWidths::total(&run) + 14;
            let r = Rect::new(Self::RIGHT - w, y0, Self::RIGHT, y1);
            kit.pill(r, p.edit, Some(p.on_edit));
            kit.pen.label(r, Align::Center, &run);
        }
    }

    fn fields(s: &RadioState) -> [Field; 6] {
        let band = match s.band {
            0 => "160",
            1 => "80",
            2 => "40",
            3 => "30",
            4 => "20",
            5 => "17",
            6 => "15",
            7 => "12",
            8 => "10",
            _ => "GEN",
        };
        let mode = match s.transmit_mode {
            TransmitMode::Usb => "USB",
            TransmitMode::Lsb => "LSB",
            TransmitMode::Cw => "CW",
            TransmitMode::Am => "AM",
        };
        let agc = match s.agc_mode {
            IfGainMode::Manual => "MAN",
            IfGainMode::AgcFast => "F",
            IfGainMode::AgcSlow => "S",
        };
        let rf = match s.rf_gain_mode {
            RfGainMode::Attenuator => "ATT",
            RfGainMode::Normal => "IPO",
            RfGainMode::Preamp => "AMP",
        };
        let pre = match s.preselector {
            PreselectorMode::Off => "OFF",
            PreselectorMode::Pre1 => "1",
            PreselectorMode::Pre2 => "2",
        };
        let nb = Self::nb_level(s.knobs.nb_level_raw);
        [
            Field {
                caption: None,
                value: band,
                unit: if s.band <= 8 { Some("m") } else { None },
                cursor: Some(CursorField::Band as u8),
            },
            Field {
                caption: None,
                value: mode,
                unit: None,
                cursor: Some(CursorField::Mode as u8),
            },
            Field {
                caption: Some("AGC"),
                value: agc,
                unit: None,
                cursor: Some(CursorField::Agc as u8),
            },
            Field {
                caption: Some("RF"),
                value: rf,
                unit: None,
                cursor: Some(CursorField::RfGain as u8),
            },
            Field {
                caption: Some("PRE"),
                value: pre,
                unit: None,
                cursor: Some(CursorField::Preselector as u8),
            },
            Field {
                caption: Some("NB"),
                value: nb,
                unit: None,
                cursor: Some(CursorField::NoiseBlanker as u8),
            },
        ]
    }

    /// NB level in tenths of the 0..1000 range: OFF, 1..10.
    fn nb_level(raw: i16) -> &'static str {
        const STEPS: [&str; 11] = ["OFF", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10"];
        let i = ((raw.max(0) as i32 + 50) / 100).clamp(0, 10) as usize;
        if raw > 0 && i == 0 {
            STEPS[1]
        } else {
            STEPS[i]
        }
    }

    fn keys<S: Surface>(kit: &mut Kit<'_, S>, state: &RadioState) {
        for (i, f) in Self::fields(state).iter().enumerate() {
            let r = Self::key_rect(i);
            if !kit.pen.touches(r.grow(2)) {
                continue;
            }
            let ks = f.cursor.map(|c| KeyState::of(state, c)).unwrap_or(KeyState::Idle);
            let (cap_fg, val_fg) = kit.key(r, ks);
            let mut runs: heapless::Vec<Run, 3> = heapless::Vec::new();
            if let Some(c) = f.caption {
                runs.push(Run::caption(c, cap_fg)).ok();
            }
            runs.push(Run::value(f.value, val_fg)).ok();
            if let Some(u) = f.unit {
                runs.push(Run::caption(u, cap_fg)).ok();
            }
            kit.pen.label(r, Align::Center, &runs);
        }
    }
}
