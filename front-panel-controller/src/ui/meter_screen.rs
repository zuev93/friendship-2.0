use core::fmt::Write;

use libm::{asinf, cosf, sinf};

use crate::state::input::{Mode, RadioState};
use crate::ui::paint::{Align, Rect, Regions, Run, Surface};
use crate::ui::theme::{Palette, Rgb, KEY_H, KEY_ROWS};
use crate::ui::widgets::{Kit, Legend, Legends, Text, CURSOR_PAD};

pub struct MeterScreen;

struct Dial;

impl Dial {
    const CX: f32 = 120.0;
    const CY: f32 = 250.0;
    const R: f32 = 200.0;
    const HALF_CHORD: f32 = 92.0;
    const BASE_Y: f32 = 79.0;

    fn half() -> f32 {
        asinf(Self::HALF_CHORD / Self::R)
    }

    fn ang(f: f32) -> f32 {
        let h = Self::half();
        -h + f * 2.0 * h
    }

    fn pt(a: f32, r: f32) -> (f32, f32) {
        (Self::CX + r * sinf(a), Self::CY - r * cosf(a))
    }

    fn frac(dbm: i8) -> f32 {
        let d = dbm as f32;
        if d <= -73.0 {
            ((d + 121.0) / 48.0 * 0.5).clamp(0.0, 0.5)
        } else {
            (0.5 + (d + 73.0) / 60.0 * 0.5).min(1.0)
        }
    }

    fn needle(dbm: i8) -> ((f32, f32), (f32, f32)) {
        let a = Self::ang(Self::frac(dbm));
        let start = Self::pt(a, (Self::CY - Self::BASE_Y) / cosf(a));
        (start, Self::pt(a, Self::R + 6.0))
    }

    fn needle_rect(dbm: i8) -> Rect {
        let (s, t) = Self::needle(dbm);
        Rect::new(
            s.0.min(t.0) as i32 - 4,
            MeterScreen::FACE.y0,
            s.0.max(t.0) as i32 + 6,
            MeterScreen::FACE.y1,
        )
    }

    fn peak_rect(dbm: i8) -> Rect {
        let (x, _) = Self::pt(Self::ang(Self::frac(dbm)), Self::R + 8.0);
        Rect::new(x as i32 - 6, MeterScreen::FACE.y0, x as i32 + 7, MeterScreen::FACE.y1)
    }
}

pub struct SReading;

impl SReading {
    pub fn text(dbm: i8) -> Text {
        let d = dbm as i32;
        let mut t = Text::new();
        if d <= -73 {
            write!(t, "S{}", ((d + 127) / 6).clamp(0, 9)).ok();
        } else {
            write!(t, "S9+{}", d + 73).ok();
        }
        t
    }
}

impl MeterScreen {
    const FACE: Rect = Rect::new(4, 28, 236, 84);
    const BOXES: [Rect; 3] = [
        Rect::new(6, 7, 66, 26),
        Rect::new(69, 7, 152, 26),
        Rect::new(155, 7, 234, 26),
    ];
    const TX_BADGE: Rect = Rect::new(6, 7, 42, 26);
    const SET_BOX: Rect = Rect::new(157, 7, 234, 26);
    const LEGEND_COLS: [[i32; 2]; 2] = [[6, 118], [122, 234]];
    const BAR_SEGMENTS: i32 = 26;
    const PO_FULL_SCALE_W: f32 = 60.0;

    pub fn render<S: Surface>(s: &mut S, p: &Palette, state: &RadioState, peak_dbm: i8) {
        Self::render_regions(s, p, state, peak_dbm, &Regions::full());
    }

    pub fn render_regions<S: Surface>(
        s: &mut S,
        p: &Palette,
        state: &RadioState,
        peak_dbm: i8,
        regions: &Regions,
    ) {
        for clip in regions.as_slice() {
            let mut kit = Kit::new(s, p, *clip);
            kit.background();
            if state.mode == Mode::Tx {
                Self::tx(&mut kit, state);
            } else {
                Self::rx(&mut kit, state, peak_dbm);
            }
            Self::legends(&mut kit, state);
        }
    }

    pub fn dirty(prev: Option<(&RadioState, i8)>, next: &RadioState, peak: i8) -> Regions {
        let Some((p, prev_peak)) = prev else {
            return Regions::full();
        };
        if (p.mode == Mode::Tx) != (next.mode == Mode::Tx) {
            return Regions::full();
        }
        let mut out = Regions::new();
        if next.mode == Mode::Tx {
            if p.rf_power_centipercent != next.rf_power_centipercent {
                out.add(Self::SET_BOX.grow(2));
            }
            if p.forward_power_mw != next.forward_power_mw {
                out.add(Self::bar_row(0));
            }
            if p.vswr_x100 != next.vswr_x100 {
                out.add(Self::bar_row(1));
            }
        } else {
            if SReading::text(p.rssi_dbm) != SReading::text(next.rssi_dbm) {
                out.add(Self::BOXES[0].grow(2));
            }
            if SReading::text(prev_peak) != SReading::text(peak) {
                out.add(Self::BOXES[1].grow(2));
            }
            if p.rssi_dbm != next.rssi_dbm {
                out.add(Self::BOXES[2].grow(2));
                out.add(Dial::needle_rect(p.rssi_dbm).union(Dial::needle_rect(next.rssi_dbm)));
            }
            if prev_peak != peak {
                out.add(Dial::peak_rect(prev_peak).union(Dial::peak_rect(peak)));
            }
        }
        let (a, b) = (Self::legend_items(p), Self::legend_items(next));
        for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
            if x != y {
                out.add(Self::legend_rect(i).grow(CURSOR_PAD));
            }
        }
        out
    }

    fn bar_row(i: i32) -> Rect {
        let y = 30 + i * 17;
        Rect::new(Self::FACE.x0, y, Self::FACE.x1, y + 17)
    }

    /// Legend tabs as (legend, rect) in cursor order: PWR, RIT, SQL, VOL.
    pub fn cursor_stops(s: &RadioState) -> [(Legend, Rect); 4] {
        let items = Self::legend_items(s);
        let mut i = 0;
        items.map(|l| {
            i += 1;
            (l, Self::legend_rect(i - 1))
        })
    }

    fn legend_items(s: &RadioState) -> [Legend; 4] {
        [
            Legends::power(s),
            Legends::clarifier_legend(s),
            Legends::squelch(s),
            Legends::volume(s),
        ]
    }

    /// SW6 tabs on the left (outer PWR/MIC above inner RIT/XIT), SW12 tabs on
    /// the right (outer SQL/IF above inner VOL).
    pub fn legend_rect(i: usize) -> Rect {
        let x = Self::LEGEND_COLS[i / 2];
        let y = KEY_ROWS[i % 2];
        Rect::new(x[0], y, x[1], y + KEY_H)
    }

    fn legends<S: Surface>(kit: &mut Kit<'_, S>, state: &RadioState) {
        for (i, item) in Self::legend_items(state).iter().enumerate() {
            let r = Self::legend_rect(i);
            if kit.pen.touches(r.grow(CURSOR_PAD)) {
                kit.legend(r, item);
            }
        }
    }

    fn rx<S: Surface>(kit: &mut Kit<'_, S>, state: &RadioState, peak_dbm: i8) {
        let p = *kit.p;
        let dbm = state.rssi_dbm;
        let s_now = SReading::text(dbm);
        let s_peak = SReading::text(peak_dbm);
        let mut level = Text::new();
        write!(level, "{}", dbm).ok();
        let readouts: [&[Run]; 3] = [
            &[Run::value(&s_now, p.text)],
            &[Run::caption("PK", p.dim), Run::value(&s_peak, p.text)],
            &[Run::value(&level, p.text), Run::caption("dBm", p.dim)],
        ];
        for (r, runs) in Self::BOXES.iter().zip(readouts.iter()) {
            if kit.pen.touches(r.grow(2)) {
                kit.well(*r, 4.0);
                kit.pen.label(*r, Align::Center, runs);
            }
        }
        if !kit.pen.touches(Self::FACE) {
            return;
        }
        Self::dial(kit, &p);
        let ap = Dial::ang(Dial::frac(peak_dbm));
        let w = 3.2 / Dial::R;
        kit.pen.convex(
            &[
                Dial::pt(ap, Dial::R + 1.5),
                Dial::pt(ap + w, Dial::R + 8.0),
                Dial::pt(ap - w, Dial::R + 8.0),
            ],
            p.peak,
            1.0,
        );
        let (start, tip) = Dial::needle(dbm);
        kit.pen.line(
            (start.0 + 1.3, start.1 + 0.8),
            (tip.0 + 1.3, tip.1 + 0.8),
            2.0,
            p.lo,
            0.45,
        );
        kit.pen.line(start, tip, 3.4, p.lo, 0.75);
        kit.pen.line(start, tip, 1.8, p.needle, 1.0);
        let fb = Self::FACE.f();
        let cover = p.well_bot.mix(p.lo, 0.35);
        kit.pen.rrect(
            [fb[0] + 2.0, Dial::BASE_Y - 1.0, fb[2] - 4.0, 4.0],
            2.0,
            cover,
            cover,
            1.0,
        );
        kit.pen.rrect(
            [fb[0] + 4.0, Dial::BASE_Y - 1.0, fb[2] - 8.0, 1.0],
            0.0,
            p.hi,
            p.hi,
            0.18,
        );
    }

    fn dial<S: Surface>(kit: &mut Kit<'_, S>, p: &Palette) {
        kit.well(Rect::new(4, 28, 236, 83), 6.0);
        let center = (Dial::CX, Dial::CY);
        kit.pen.arc(
            center,
            Dial::R,
            1.6,
            (Dial::ang(0.0), Dial::ang(0.5)),
            p.text,
            0.9,
        );
        kit.pen.arc(
            center,
            Dial::R + 1.0,
            3.2,
            (Dial::ang(0.5), Dial::ang(1.0)),
            p.over,
            1.0,
        );
        for u in 1..=9 {
            let a = Dial::ang((u - 1) as f32 / 8.0 * 0.5);
            let len = if u % 2 == 1 { 6.0 } else { 3.5 };
            Self::tick(kit, a, len, p.text);
            if u % 2 == 1 {
                let mut t = Text::new();
                write!(t, "{}", u).ok();
                Self::scale_label(kit, a, 15, &t, p.text);
            }
        }
        for k in 1..=6 {
            let a = Dial::ang(0.5 + k as f32 / 6.0 * 0.5);
            let len = if k % 2 == 0 { 6.0 } else { 3.5 };
            Self::tick(kit, a, len, p.over);
            if k % 2 == 0 {
                let mut t = Text::new();
                write!(t, "+{}", k * 10).ok();
                Self::scale_label(kit, a, 16, &t, p.over);
            }
        }
    }

    fn tick<S: Surface>(kit: &mut Kit<'_, S>, a: f32, len: f32, c: Rgb) {
        kit.pen
            .line(Dial::pt(a, Dial::R - 1.0), Dial::pt(a, Dial::R + len), 1.4, c, 1.0);
    }

    fn scale_label<S: Surface>(kit: &mut Kit<'_, S>, a: f32, half_w: i32, t: &str, c: Rgb) {
        let (x, y) = Dial::pt(a, Dial::R + 15.0);
        let (x, y) = (x as i32, y as i32);
        let frame = Rect::new(x - half_w, y - 10, x + half_w + 1, y + 11);
        kit.pen.label(frame, Align::Center, &[Run::caption(t, c)]);
    }

    fn tx<S: Surface>(kit: &mut Kit<'_, S>, state: &RadioState) {
        let p = *kit.p;
        if kit.pen.touches(Self::TX_BADGE.grow(2)) {
            kit.pill(Self::TX_BADGE, p.tx, Some(p.on_tx));
            kit.pen
                .label(Self::TX_BADGE, Align::Center, &[Run::caption("TX", p.on_tx)]);
        }
        if kit.pen.touches(Self::SET_BOX.grow(2)) {
            let mut pct = Text::new();
            write!(pct, "{}%", state.rf_power_centipercent / 100).ok();
            kit.well(Self::SET_BOX, 4.0);
            kit.pen.label(
                Self::SET_BOX,
                Align::Center,
                &[Run::caption("SET", p.dim), Run::value(&pct, p.text)],
            );
        }
        if !kit.pen.touches(Self::FACE) {
            return;
        }
        kit.well(Rect::new(4, 28, 236, 83), 6.0);
        let watts = state.forward_power_mw as u32 / 1000;
        let mut po = Text::new();
        write!(po, "{}", watts).ok();
        let mut swr = Text::new();
        write!(swr, "{}.{}", state.vswr_x100 / 100, (state.vswr_x100 % 100) / 10).ok();
        let rows: [(&str, Option<f32>, &[Run]); 3] = [
            (
                "PO",
                Some(watts as f32 / Self::PO_FULL_SCALE_W),
                &[Run::value(&po, p.text), Run::caption("W", p.dim)],
            ),
            (
                "SWR",
                Some((state.vswr_x100 as f32 / 100.0 - 1.0) / 2.0),
                &[Run::value(&swr, p.text)],
            ),
            ("ALC", None, &[Run::value(Legends::PLACEHOLDER, p.dim)]),
        ];
        for (i, (cap, frac, value)) in rows.iter().enumerate() {
            let row = Self::bar_row(i as i32);
            if !kit.pen.touches(row) {
                continue;
            }
            let y = row.y0;
            kit.pen.label(
                Rect::new(8, y, 42, y + 17),
                Align::Left(2),
                &[Run::caption(cap, p.dim)],
            );
            Self::bar(kit, &p, i, y, frac.unwrap_or(0.0));
            kit.pen
                .label(Rect::new(174, y, 234, y + 17), Align::Right(3), value);
        }
    }

    fn bar<S: Surface>(kit: &mut Kit<'_, S>, p: &Palette, row: usize, y: i32, frac: f32) {
        let n = Self::BAR_SEGMENTS;
        let lit = (frac.clamp(0.0, 1.0) * n as f32 + 0.5) as i32;
        let yf = y as f32;
        for k in 0..n {
            let x = 44.0 + k as f32 * 5.0;
            let pos = (k as f32 + 0.5) / n as f32;
            let tone = match row {
                1 if pos > 0.5 => p.bar_bad,
                1 if pos > 0.25 => p.bar_warn,
                1 => p.rx,
                2 if pos > 0.6 => p.bar_warn,
                _ => p.bar_on,
            };
            if k < lit {
                kit.pen
                    .rrect([x, yf + 4.0, 4.0, 8.0], 1.0, tone.mix(p.hi, 0.35), tone, 1.0);
            } else {
                kit.pen
                    .rrect([x, yf + 4.0, 4.0, 8.0], 1.0, p.bar_off, p.bar_off, 1.0);
            }
        }
        for q in 0..=4 {
            let x = 44.0 + q as f32 * 129.0 / 4.0 - 0.5;
            kit.pen
                .rrect([x.min(172.0), yf + 13.5, 1.0, 2.0], 0.0, p.dim, p.dim, 0.8);
        }
        if row == 2 {
            kit.pen
                .rrect([44.0, yf + 2.0, 129.0 * 0.6, 1.0], 0.0, p.rx, p.rx, 0.8);
        }
    }
}
