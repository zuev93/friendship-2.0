use core::fmt::Write;

use embedded_graphics::{
    pixelcolor::{raw::RawU16, Rgb565},
    prelude::*,
};

use crate::state::input::{RadioState, SweepStatus, TransmitMode, WaterfallLineData, WATERFALL_BINS};
use crate::ui::paint::{Align, Painter, Rect, Run, RunWidths, Surface};
use crate::ui::theme::{Palette, Rgb, KEY_H, KEY_ROWS};
use crate::ui::waterfall::{AutoFloor, WaterfallLut};
use crate::ui::widgets::{Kit, Legend, Legends, Text};
use crate::ui::BLACK;

const DISPLAY_WIDTH: usize = 240;
const STATUS_BAR_HEIGHT: i32 = 28;
const SPECTRUM_HEIGHT: i32 = 45;
const WATERFALL_HEIGHT: usize = 62;
const SPECTRUM_Y: i32 = STATUS_BAR_HEIGHT;
const WATERFALL_Y: i32 = STATUS_BAR_HEIGHT + SPECTRUM_HEIGHT;
const _: () = assert!(WATERFALL_Y + WATERFALL_HEIGHT as i32 == 135);

pub struct SpectrumLayout;

impl SpectrumLayout {
    pub const WIDTH: u16 = 240;
    pub const STATUS_H: u16 = STATUS_BAR_HEIGHT as u16;
    pub const SPECTRUM_Y: u16 = SPECTRUM_Y as u16;
    pub const SPECTRUM_H: u16 = SPECTRUM_HEIGHT as u16;
    pub const WATERFALL_Y: u16 = WATERFALL_Y as u16;
    pub const WATERFALL_H: u16 = WATERFALL_HEIGHT as u16;
    pub const HEIGHT: u16 = 135;
}

pub struct SpectrumDirty {
    pub status: bool,
    pub spectrum: bool,
    pub waterfall: bool,
}

impl SpectrumDirty {
    pub fn full() -> Self {
        Self {
            status: true,
            spectrum: true,
            waterfall: true,
        }
    }
}

const NO_DATA: i8 = AutoFloor::NO_DATA;
/// Peak hold is kept in half-dB and falls one step per waterfall row.
const PEAK_EMPTY: i16 = NO_DATA as i16 * 2;

/// Where the receiver listens, in screen x: the tuning cursor and the
/// passband (BW, DSP shift and sideband).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ScopeMarks {
    pub cursor: Option<f32>,
    pub pass: Option<(f32, f32)>,
}

/// Column spans of the scope that differ between two sets of marks, merged
/// and clipped to the screen. A retune that only moves the marks repaints
/// these instead of the whole scope.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ScopeDamage {
    spans: [(i32, i32); 4],
    len: usize,
}

impl ScopeDamage {
    /// Half-width of the cursor notch and line, plus anti-aliasing.
    const CURSOR_REACH: i32 = 5;
    /// Bracket and edge lines around a passband edge, plus anti-aliasing.
    const EDGE_REACH: i32 = 3;

    pub fn between(was: ScopeMarks, now: ScopeMarks) -> Self {
        let mut d = Self::default();
        if was.cursor != now.cursor {
            for cx in [was.cursor, now.cursor].into_iter().flatten() {
                let c = libm::floorf(cx) as i32;
                d.add(c - Self::CURSOR_REACH, c + Self::CURSOR_REACH + 1);
            }
        }
        match (was.pass, now.pass) {
            (Some(a), Some(b)) if a == b => {}
            (Some((a0, a1)), Some((b0, b1))) => {
                // The tint and the bracket only change between the old and new edge.
                d.add_between(a0, b0);
                d.add_between(a1, b1);
            }
            (a, b) => {
                for (p0, p1) in [a, b].into_iter().flatten() {
                    d.add_between(p0, p1);
                }
            }
        }
        d
    }

    fn add_between(&mut self, a: f32, b: f32) {
        let (lo, hi) = (a.min(b), a.max(b));
        self.add(
            libm::floorf(lo) as i32 - Self::EDGE_REACH,
            libm::ceilf(hi) as i32 + Self::EDGE_REACH,
        );
    }

    fn add(&mut self, x0: i32, x1: i32) {
        let (mut x0, mut x1) = (x0.max(0), x1.min(DISPLAY_WIDTH as i32));
        if x0 >= x1 {
            return;
        }
        // Absorb every span this one touches, then insert it in order.
        let mut kept = [(0, 0); 4];
        let mut n = 0;
        for &(a, b) in &self.spans[..self.len] {
            if b < x0 || a > x1 {
                kept[n] = (a, b);
                n += 1;
            } else {
                x0 = x0.min(a);
                x1 = x1.max(b);
            }
        }
        if n == kept.len() {
            // Out of slots: fold everything into one span.
            let lo = kept.iter().map(|s| s.0).min().unwrap_or(x0).min(x0);
            let hi = kept.iter().map(|s| s.1).max().unwrap_or(x1).max(x1);
            self.spans[0] = (lo, hi);
            self.len = 1;
            return;
        }
        kept[n] = (x0, x1);
        n += 1;
        kept[..n].sort_unstable_by_key(|s| s.0);
        self.spans = kept;
        self.len = n;
    }

    pub fn spans(&self) -> &[(i32, i32)] {
        &self.spans[..self.len]
    }

    pub fn columns(&self) -> i32 {
        self.spans().iter().map(|(a, b)| b - a).sum()
    }
}

impl ScopeMarks {
    pub fn of(s: &RadioState, center_hz: u32, span_hz: u32) -> Self {
        if span_hz == 0 {
            return Self::default();
        }
        let w = DISPLAY_WIDTH as f32;
        let px = |hz: i32| w / 2.0 + (hz as i64 - center_hz as i64) as f32 * w / span_hz as f32;
        let f = s.frequency as i32;
        let bw = s.filter_bw_hz as i32;
        let shift = if s.knobs.dsp_filter { s.knobs.dsp_shift as i32 } else { 0 };
        let (lo, hi) = match s.transmit_mode {
            TransmitMode::Lsb => (f - shift - bw, f - shift - 300),
            TransmitMode::Usb => (f + shift + 300, f + shift + bw),
            TransmitMode::Cw | TransmitMode::Am => (f + shift - bw / 2, f + shift + bw / 2),
        };
        let (x0, x1) = (px(lo), px(hi));
        let cx = px(f);
        Self {
            cursor: (0.0..w).contains(&cx).then_some(cx),
            pass: (x1 >= 0.0 && x0 < w).then_some((x0.max(0.0), x1.min(w - 1.0))),
        }
    }
}

pub struct WaterfallDisplayBuffer {
    lines: [[i8; WATERFALL_BINS]; WATERFALL_HEIGHT],
    live_starts: [u8; WATERFALL_HEIGHT],
    live_ends: [u8; WATERFALL_HEIGHT],
    /// Floor each row is coloured against, whole dB.
    floors: [i8; WATERFALL_HEIGHT],
    /// Passband trail of each row in screen x; `(1, 0)` when none.
    trails: [(u8, u8); WATERFALL_HEIGHT],
    write_index: usize,
    count: usize,
    rows_pushed: u32,
    center_freq: u32,
    span_hz: u32,
    sweep_status: SweepStatus,
    current_live_start: u8,
    current_live_end: u8,
    live_bins: [i8; WATERFALL_BINS],
    has_live: bool,
    floor: Option<f32>,
    peak: [i16; WATERFALL_BINS],
    marks: ScopeMarks,
}

impl WaterfallDisplayBuffer {
    const NO_TRAIL: (u8, u8) = (1, 0);
    const FLOOR_UNKNOWN: f32 = -120.0;

    pub const fn new() -> Self {
        Self {
            lines: [[NO_DATA; WATERFALL_BINS]; WATERFALL_HEIGHT],
            live_starts: [0; WATERFALL_HEIGHT],
            live_ends: [WATERFALL_BINS as u8; WATERFALL_HEIGHT],
            floors: [Self::FLOOR_UNKNOWN as i8; WATERFALL_HEIGHT],
            trails: [Self::NO_TRAIL; WATERFALL_HEIGHT],
            write_index: 0,
            count: 0,
            rows_pushed: 0,
            center_freq: 7_100_000,
            span_hz: 100_000,
            sweep_status: SweepStatus::Idle,
            current_live_start: 0,
            current_live_end: WATERFALL_BINS as u8,
            live_bins: [NO_DATA; WATERFALL_BINS],
            has_live: false,
            floor: None,
            peak: [PEAK_EMPTY; WATERFALL_BINS],
            marks: ScopeMarks { cursor: None, pass: None },
        }
    }

    pub fn has_live(&self) -> bool {
        self.has_live
    }

    /// A new line from main: it becomes the scope trace, feeds the auto
    /// floor and lifts the peak hold.
    pub fn set_live(&mut self, data: &WaterfallLineData) {
        self.center_freq = data.center_freq;
        self.span_hz = data.span_hz;
        self.sweep_status = data.sweep_status;
        self.current_live_start = data.live_start;
        self.current_live_end = data.live_end;
        self.live_bins = data.bins;
        self.has_live = true;
        AutoFloor::track(&mut self.floor, &data.bins);
        for (pk, &v) in self.peak.iter_mut().zip(data.bins.iter()) {
            if v != NO_DATA {
                *pk = (*pk).max(v as i16 * 2);
            }
        }
    }

    pub fn clear_live(&mut self) {
        self.live_bins = [NO_DATA; WATERFALL_BINS];
        self.current_live_start = 0;
        self.current_live_end = WATERFALL_BINS as u8;
        self.has_live = false;
    }

    /// Append a waterfall row (the row clock's tick) from `data`.
    pub fn push(&mut self, data: &WaterfallLineData) {
        self.decay_peak();
        self.set_live(data);
        self.store_row(&data.bins, data.live_start, data.live_end);
    }

    /// Append an empty row: no line arrived in time.
    pub fn push_no_data(&mut self) {
        self.decay_peak();
        self.store_row(&[NO_DATA; WATERFALL_BINS], 0, WATERFALL_BINS as u8);
        self.clear_live();
    }

    fn decay_peak(&mut self) {
        for pk in self.peak.iter_mut() {
            *pk = (*pk - 1).max(PEAK_EMPTY);
        }
    }

    fn store_row(&mut self, bins: &[i8; WATERFALL_BINS], live_start: u8, live_end: u8) {
        let i = self.write_index;
        self.lines[i] = *bins;
        self.live_starts[i] = live_start;
        self.live_ends[i] = live_end;
        self.floors[i] = libm::roundf(self.floor()) as i8;
        // Every other row carries the passband edges: a dotted trail.
        self.trails[i] = match self.marks.pass {
            Some((lo, hi)) if self.rows_pushed % 2 == 0 => (lo as u8, hi as u8),
            _ => Self::NO_TRAIL,
        };
        self.rows_pushed = self.rows_pushed.wrapping_add(1);
        self.write_index = (i + 1) % WATERFALL_HEIGHT;
        if self.count < WATERFALL_HEIGHT {
            self.count += 1;
        }
    }

    /// Update the tuning cursor and passband. True when they moved.
    pub fn set_marks(&mut self, marks: ScopeMarks) -> bool {
        let changed = marks != self.marks;
        self.marks = marks;
        changed
    }

    pub fn marks(&self) -> ScopeMarks {
        self.marks
    }

    /// Smoothed noise floor, dBm.
    pub fn floor(&self) -> f32 {
        self.floor.unwrap_or(Self::FLOOR_UNKNOWN)
    }

    fn newest_line(&self) -> &[i8; WATERFALL_BINS] {
        &self.live_bins
    }

    pub fn center_freq(&self) -> u32 {
        self.center_freq
    }

    pub fn span_hz(&self) -> u32 {
        self.span_hz
    }

    pub fn sweep_status(&self) -> SweepStatus {
        self.sweep_status
    }

    pub fn fill_newest_waterfall_row(&self, p: &Palette, lut: &WaterfallLut, out: &mut [u16; DISPLAY_WIDTH]) {
        self.fill_waterfall_row(p, lut, 0, out);
    }

    /// Colours of the row `age` lines back from the newest. Each row keeps
    /// the floor of its own moment; bins outside the swept window of that
    /// row are drawn at half level.
    pub fn fill_waterfall_row(&self, p: &Palette, lut: &WaterfallLut, age: usize, out: &mut [u16; DISPLAY_WIDTH]) {
        if age >= self.count {
            out.fill(lut.floor_raw());
            return;
        }
        let i = (self.write_index + WATERFALL_HEIGHT - 1 - age) % WATERFALL_HEIGHT;
        let line = &self.lines[i];
        let (ls, le) = (self.live_starts[i] as usize, self.live_ends[i] as usize);
        let floor = self.floors[i] as f32;
        for (x, px) in out.iter_mut().enumerate() {
            let dbm = line[x];
            *px = if dbm == NO_DATA {
                lut.floor_raw()
            } else {
                let level = AutoFloor::level(dbm, floor);
                lut.raw(if (ls..le).contains(&x) { level } else { level / 2 })
            };
        }
        let (lo, hi) = self.trails[i];
        if lo <= hi {
            for x in [lo as usize, hi as usize] {
                let c = Rgb565::from(RawU16::new(out[x]));
                out[x] = RawU16::from(Rgb::from565(c).mix(p.trail, 0.45).to565(0.5)).into_inner();
            }
        }
    }
}

impl Default for WaterfallDisplayBuffer {
    fn default() -> Self {
        Self::new()
    }
}

/// The waterfall's place in the frame buffer. Rows are written in place and
/// the display is fed two spans, so nothing moves in RAM. The newest line
/// shows at the top, right under the scope: each new line takes the slot
/// above the previous one.
pub struct WaterfallRing {
    head: u16,
}

impl WaterfallRing {
    pub const fn new() -> Self {
        Self { head: 0 }
    }

    /// After a full render: the newest line sits in the first slot.
    pub fn reset(&mut self) {
        self.head = 0;
    }

    /// Frame-buffer row for the next newest line.
    pub fn advance(&mut self) -> u16 {
        let h = WATERFALL_HEIGHT as u16;
        self.head = (self.head + h - 1) % h;
        WATERFALL_Y as u16 + self.head
    }

    /// `(screen_y, fb_y, rows)` pairs, top first; the second may be empty.
    pub fn spans(&self) -> [(u16, u16, u16); 2] {
        let (y, h) = (WATERFALL_Y as u16, WATERFALL_HEIGHT as u16);
        let first = h - self.head;
        [(y, y + self.head, first), (y + first, y, self.head)]
    }
}

impl Default for WaterfallRing {
    fn default() -> Self {
        Self::new()
    }
}

pub fn render<T>(target: &mut T, p: &Palette, buf: &WaterfallDisplayBuffer, stale: bool)
where
    T: Surface + DrawTarget<Color = Rgb565>,
{
    target.clear(BLACK).ok();
    let lut = WaterfallLut::for_palette(p);
    SpectrumHeader::render(target, p, buf, stale);
    Scope::render(target, p, buf, &lut);
    Waterfall::render(target, p, buf, &lut);
}

/// The waterfall, newest line at the top, as it stands after a full render
/// (ring head 0).
pub struct Waterfall;

impl Waterfall {
    pub fn render<S: Surface>(s: &mut S, p: &Palette, buf: &WaterfallDisplayBuffer, lut: &WaterfallLut) {
        let mut row = [0u16; DISPLAY_WIDTH];
        for age in 0..WATERFALL_HEIGHT {
            buf.fill_waterfall_row(p, lut, age, &mut row);
            let y = WATERFALL_Y + age as i32;
            for (x, px) in row.iter().enumerate() {
                s.put(x as i32, y, Rgb565::from(RawU16::new(*px)));
            }
        }
    }
}

/// The scope above the waterfall: trace and level-coloured fill, peak hold,
/// 10 dB grid, span divisions with 5/10 kHz ticks, passband and tuning
/// cursor. The bottom sits `BELOW_FLOOR_DB` under the auto floor and the
/// scope shows `SPAN_DB`, so the noise rides low whatever the band does.
pub struct Scope;

impl Scope {
    pub const AREA: Rect = Rect::new(0, SPECTRUM_Y, DISPLAY_WIDTH as i32, WATERFALL_Y);
    const BELOW_FLOOR_DB: f32 = 8.0;
    const SPAN_DB: f32 = 72.0;
    const H: usize = SPECTRUM_HEIGHT as usize;

    pub fn render<S: Surface>(s: &mut S, p: &Palette, buf: &WaterfallDisplayBuffer, lut: &WaterfallLut) {
        Self::render_columns(s, p, buf, lut, 0, DISPLAY_WIDTH as i32);
    }

    /// The scope inside columns `x0..x1` only, pixel for pixel what a full
    /// render puts there: every layer is per column, and the marks and strokes
    /// are clipped rather than shortened.
    pub fn render_columns<S: Surface>(
        s: &mut S,
        p: &Palette,
        buf: &WaterfallDisplayBuffer,
        lut: &WaterfallLut,
        x0: i32,
        x1: i32,
    ) {
        let r = Self::AREA;
        let cols = x0.max(0) as usize..x1.min(DISPLAY_WIDTH as i32).max(0) as usize;
        let floor = buf.floor();
        let bottom = floor - Self::BELOW_FLOOR_DB;
        let usable = (r.h() - 2) as f32;
        let y_of = |dbm: f32| r.y1 as f32 - 1.0 - ((dbm - bottom) * usable / Self::SPAN_DB).clamp(0.0, usable);

        let mut bg = [p.scope_top; Self::H];
        let mut grid_row = [false; Self::H];
        for (i, c) in bg.iter_mut().enumerate() {
            *c = p.scope_top.mix(p.scope_bot, i as f32 / (Self::H - 1) as f32);
        }
        let mut db = libm::ceilf(bottom / 10.0) * 10.0;
        while db < bottom + Self::SPAN_DB {
            let i = libm::roundf(y_of(db)) as i32 - r.y0;
            if (0..Self::H as i32).contains(&i) {
                grid_row[i as usize] = true;
            }
            db += 10.0;
        }
        let mut grid_col = [false; DISPLAY_WIDTH];
        for k in (1..10).filter(|k| *k != 5) {
            grid_col[k * 239 / 10] = true;
        }
        // 5 kHz ticks (span/20) along the scope floor, longer every 10 kHz.
        let mut tick = [0i32; DISPLAY_WIDTH];
        for k in 0..=20usize {
            tick[(k * 12).min(DISPLAY_WIDTH - 1)] = if k % 2 == 0 { 4 } else { 2 };
        }
        let (grid_a, pass_a) = if p.dark { (0.10, 0.20) } else { (0.13, 0.16) };
        let marks = buf.marks();
        let bins = buf.newest_line();
        let live = buf.current_live_start as usize..buf.current_live_end as usize;

        let mut pen = Painter::new(s, Rect::new(cols.start as i32, r.y0, cols.end as i32, r.y1));
        let ys: [f32; DISPLAY_WIDTH] = core::array::from_fn(|x| match bins[x] {
            NO_DATA => r.y1 as f32 - 1.0,
            dbm => y_of(dbm as f32),
        });
        for x in cols.clone() {
            let dbm = bins[x];
            let has = dbm != NO_DATA;
            let top = ys[x];
            let level = match (has, live.contains(&x)) {
                (false, _) => 0,
                (true, true) => AutoFloor::level(dbm, floor),
                (true, false) => AutoFloor::level(dbm, floor) / 2,
            } as f32;
            let pass = match marks.pass {
                Some((p0, p1)) => ((x as f32 + 1.0).min(p1) - (x as f32).max(p0)).clamp(0.0, 1.0),
                None => 0.0,
            };
            let fill_from = libm::ceilf(top) as i32;
            for y in r.y0..r.y1 {
                let i = (y - r.y0) as usize;
                let mut c = bg[i];
                if grid_row[i] && (p.dark || x % 2 == 0) {
                    c = c.mix(p.dim, grid_a);
                }
                if grid_col[x] && y % 2 == 0 {
                    c = c.mix(p.dim, grid_a * 0.8);
                }
                if y >= r.y1 - tick[x] {
                    c = c.mix(p.dim, 0.45);
                }
                if pass > 0.0 {
                    c = c.mix(p.accent, pass * pass_a);
                }
                if has && y >= fill_from {
                    let depth = (y as f32 - top) / (r.y1 as f32 - top).max(1.0);
                    let lv = (level * (1.0 - 0.6 * depth)) as u8;
                    c = c.mix(lut.rgb(lv), 0.9 - 0.5 * depth);
                }
                pen.blend(x as i32, y, c, 1.0, true);
            }
        }

        let peak: [f32; DISPLAY_WIDTH] = core::array::from_fn(|x| match buf.peak[x] {
            PEAK_EMPTY => r.y1 as f32 + 2.0,
            v => y_of(v as f32 / 2.0),
        });
        Self::stroke(&mut pen, &peak, p.peak, 0.5, cols.clone());
        Self::stroke(&mut pen, &ys, p.trace, 0.95, cols);

        let y0 = r.y0 as f32;
        if let Some((p0, p1)) = marks.pass {
            pen.line((p0, y0 + 1.5), (p1, y0 + 1.5), 1.6, p.accent, 1.0);
            for x in [p0, p1] {
                pen.line((x, y0 + 1.0), (x, y0 + 6.0), 1.2, p.accent, 0.9);
            }
        }
        if let Some(cx) = marks.cursor {
            let cx = libm::floorf(cx) + 0.5;
            pen.line((cx, y0 + 3.0), (cx, r.y1 as f32), 1.0, p.needle, 0.85);
            pen.convex(&[(cx - 3.5, y0), (cx + 3.5, y0), (cx, y0 + 4.5)], p.needle, 1.0);
        }
    }

    /// One-pixel anti-aliased polyline drawn column by column: each column
    /// covers the vertical run from its neighbours' midpoints, softened at
    /// both ends. Much cheaper than a distance-field line per segment.
    fn stroke<S: Surface>(
        pen: &mut Painter<S>,
        ys: &[f32; DISPLAY_WIDTH],
        c: Rgb,
        alpha: f32,
        cols: core::ops::Range<usize>,
    ) {
        const HALF: f32 = 0.6;
        for x in cols {
            let y = ys[x];
            let prev = if x > 0 { (ys[x - 1] + y) * 0.5 } else { y };
            let next = if x + 1 < DISPLAY_WIDTH { (ys[x + 1] + y) * 0.5 } else { y };
            let lo = y.min(prev).min(next) - HALF;
            let hi = y.max(prev).max(next) + HALF;
            let mut py = libm::floorf(lo) as i32;
            while (py as f32) < hi {
                let cov = ((py as f32 + 1.0).min(hi) - (py as f32).max(lo)).clamp(0.0, 1.0);
                pen.blend(x as i32, py, c, cov * alpha, false);
                py += 1;
            }
        }
    }
}

pub struct SpectrumHeader;

impl SpectrumHeader {
    pub const AREA: Rect = Rect::new(0, 0, 240, STATUS_BAR_HEIGHT);

    pub fn render<S: Surface>(s: &mut S, p: &Palette, buf: &WaterfallDisplayBuffer, stale: bool) {
        let mut kit = Kit::new(s, p, Self::AREA);
        kit.background();
        let pal = *p;
        let border = STATUS_BAR_HEIGHT as f32 - 1.0;
        kit.pen
            .rrect([0.0, border, 240.0, 1.0], 0.0, pal.border, pal.border, 1.0);
        for k in 0..=10 {
            let x = (k * 239 / 10) as f32;
            let (h, c) = if k == 5 { (5.0, pal.accent) } else { (3.0, pal.dim) };
            kit.pen.rrect([x, border - h, 1.0, h], 0.0, c, c, 0.9);
        }
        let half = buf.span_hz / 2;
        let left = Self::khz(buf.center_freq.saturating_sub(half));
        let right = Self::khz(buf.center_freq + half);
        kit.pen.label(
            Rect::new(2, 7, 70, 25),
            Align::Left(2),
            &[Run::caption(&left, pal.text)],
        );
        kit.pen.label(
            Rect::new(170, 7, 238, 25),
            Align::Right(3),
            &[Run::caption(&right, pal.text)],
        );
        let mut span = Text::new();
        write!(span, "{}k", buf.span_hz / 1000).ok();
        let runs = [Run::caption("SPAN", pal.dim), Run::value(&span, pal.text)];
        let w = RunWidths::total(&runs) + 26;
        let pill = Rect::new(120 - w / 2, 7, 120 - w / 2 + w, 25);
        kit.pill(pill, pal.accent, None);
        let led = if stale {
            pal.dim
        } else {
            match buf.sweep_status {
                SweepStatus::Sweeping => pal.rx,
                SweepStatus::Listening => pal.edit,
                SweepStatus::Idle => pal.dim,
            }
        };
        let lx = pill.x0 as f32 + 6.0;
        kit.pen.rrect([lx - 1.0, 12.0, 8.0, 8.0], 4.0, led, led, 0.25);
        kit.pen
            .rrect([lx, 13.0, 6.0, 6.0], 3.0, led.mix(pal.hi, 0.3), led, 1.0);
        kit.pen.label(
            Rect::new(pill.x0 + 14, 7, pill.x1, 25),
            Align::Center,
            &runs,
        );
    }

    fn khz(f: u32) -> Text {
        let mut t = Text::new();
        write!(t, "{}.{:03}", f / 1_000_000, (f % 1_000_000) / 1000).ok();
        t
    }
}

pub struct LegendPatch {
    px: [u8; LegendPatch::BYTES],
}

impl LegendPatch {
    /// SW11 legend, bottom right, stacked like the METER pairs: outer SFT/NR
    /// above inner BW.
    pub const AREA: Rect = Rect::new(130, KEY_ROWS[0] - 2, 236, KEY_ROWS[1] + KEY_H + 2);
    const W: usize = 106;
    const H: usize = 46;
    const BYTES: usize = Self::W * Self::H * 2;
    pub const TABS: [Rect; 2] = [
        Rect::new(134, KEY_ROWS[0], 234, KEY_ROWS[0] + KEY_H),
        Rect::new(134, KEY_ROWS[1], 234, KEY_ROWS[1] + KEY_H),
    ];

    pub const fn new() -> Self {
        Self {
            px: [0; Self::BYTES],
        }
    }

    pub fn items(s: &RadioState) -> [Legend; 2] {
        [Legends::shift(s), Legends::bandwidth(s)]
    }

    /// Legend tabs as (legend, rect) in cursor order: SFT/NR above BW.
    pub fn cursor_stops(s: &RadioState) -> [(Legend, Rect); 2] {
        let [a, b] = Self::items(s);
        [(a, Self::TABS[0]), (b, Self::TABS[1])]
    }

    pub fn same(a: &RadioState, b: &RadioState) -> bool {
        let (x, y) = (Self::items(a), Self::items(b));
        x == y
    }

    pub fn render(&mut self, p: &Palette, state: &RadioState) {
        let mut kit = Kit::new(self, p, Self::AREA);
        kit.background();
        for (r, item) in Self::TABS.iter().zip(Self::items(state).iter()) {
            kit.legend(*r, item);
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.px
    }

    fn offset(x: i32, y: i32) -> Option<usize> {
        let a = Self::AREA;
        if x < a.x0 || x >= a.x1 || y < a.y0 || y >= a.y1 {
            return None;
        }
        Some(((y - a.y0) as usize * Self::W + (x - a.x0) as usize) * 2)
    }
}

impl Default for LegendPatch {
    fn default() -> Self {
        Self::new()
    }
}

impl Surface for LegendPatch {
    fn pixel(&self, x: i32, y: i32) -> Rgb565 {
        match Self::offset(x, y) {
            Some(o) => Rgb565::from(RawU16::new(u16::from_be_bytes([self.px[o], self.px[o + 1]]))),
            None => BLACK,
        }
    }

    fn put(&mut self, x: i32, y: i32, c: Rgb565) {
        if let Some(o) = Self::offset(x, y) {
            let v = RawU16::from(c).into_inner().to_be_bytes();
            self.px[o] = v[0];
            self.px[o + 1] = v[1];
        }
    }
}

pub struct SpectrumPaint;

impl SpectrumPaint {
    pub fn status_band<S: Surface>(s: &mut S, p: &Palette, buf: &WaterfallDisplayBuffer, stale: bool) {
        SpectrumHeader::render(s, p, buf, stale);
    }

    pub fn spectrum_band<S: Surface>(s: &mut S, p: &Palette, buf: &WaterfallDisplayBuffer, lut: &WaterfallLut) {
        Scope::render(s, p, buf, lut);
    }

    /// Only the scope columns a marks move damaged.
    pub fn scope_damage<S: Surface>(
        s: &mut S,
        p: &Palette,
        buf: &WaterfallDisplayBuffer,
        lut: &WaterfallLut,
        damage: &ScopeDamage,
    ) {
        for &(x0, x1) in damage.spans() {
            Scope::render_columns(s, p, buf, lut, x0, x1);
        }
    }
}
