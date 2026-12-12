use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU8, Ordering};
use heapless::Vec;

use crate::ui::paint::{Fast, Painter, Rect, Sdf, Surface};
use crate::ui::theme::Palette;

type Poly = Vec<(f32, f32), 48>;
type Glyph = Vec<Poly, 2>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlotKind {
    Digit(usize),
    Dot,
}

#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub small: bool,
    pub kind: SlotKind,
}

impl Slot {
    const fn new(x: i32, small: bool, w: i32, kind: SlotKind) -> Self {
        let h = if small { Face::SMALL_H } else { Face::BIG_H };
        Self {
            x,
            y: Face::BOTTOM - h,
            w,
            h,
            small,
            kind,
        }
    }

    pub fn ink(&self) -> Rect {
        Rect::new(self.x - 1, self.y - 1, self.x + self.w + 2, self.y + self.h + 3)
    }

    fn stroke(&self) -> f32 {
        if self.small {
            Face::SMALL_STROKE
        } else {
            Face::BIG_STROKE
        }
    }
}

pub struct Face;

impl Face {
    pub const BIG_W: i32 = 25;
    pub const BIG_H: i32 = 42;
    pub const SMALL_W: i32 = 14;
    pub const SMALL_H: i32 = 24;
    pub const BOTTOM: i32 = 76;
    const BIG_STROKE: f32 = 4.4;
    const SMALL_STROKE: f32 = 3.2;
    pub const DIGITS: usize = 7;

    pub const SLOTS: [Slot; 9] = [
        Slot::new(36, false, Self::BIG_W, SlotKind::Digit(0)),
        Slot::new(66, false, Self::BIG_W, SlotKind::Digit(1)),
        Slot::new(91, false, 12, SlotKind::Dot),
        Slot::new(103, false, Self::BIG_W, SlotKind::Digit(2)),
        Slot::new(133, false, Self::BIG_W, SlotKind::Digit(3)),
        Slot::new(163, false, Self::BIG_W, SlotKind::Digit(4)),
        Slot::new(188, true, 9, SlotKind::Dot),
        Slot::new(197, true, Self::SMALL_W, SlotKind::Digit(5)),
        Slot::new(215, true, Self::SMALL_W, SlotKind::Digit(6)),
    ];

    pub fn digits(f: u32) -> [Option<u8>; Self::DIGITS] {
        let mhz = f / 1_000_000;
        let khz = (f / 1000) % 1000;
        let hz10 = (f / 10) % 100;
        let tens = if mhz >= 10 { Some(((mhz / 10) % 10) as u8) } else { None };
        [
            tens,
            Some((mhz % 10) as u8),
            Some((khz / 100) as u8),
            Some(((khz / 10) % 10) as u8),
            Some((khz % 10) as u8),
            Some((hz10 / 10) as u8),
            Some((hz10 % 10) as u8),
        ]
    }

    pub fn unit_frame() -> Rect {
        let first = Self::SLOTS[7];
        let last = Self::SLOTS[8];
        Rect::new(first.x - 14, 31, last.x + last.w + 2, first.y - 1)
    }

    /// The tuning-step mark: under the 10 Hz digit (fine) or the 1 kHz digit (coarse).
    pub fn underline(coarse: bool) -> [f32; 4] {
        let slot = Self::SLOTS[if coarse { 5 } else { 8 }];
        [slot.x as f32, (Self::BOTTOM + 3) as f32, slot.w as f32, 2.5]
    }

    pub fn underline_rect(coarse: bool) -> Rect {
        let u = Self::underline(coarse);
        Rect::new(u[0] as i32 - 1, u[1] as i32 - 1, (u[0] + u[2]) as i32 + 2, (u[1] + u[3]) as i32 + 2)
    }

    pub fn draw<S: Surface>(pen: &mut Painter<'_, S>, p: &Palette, f: u32) {
        let digits = Self::digits(f);
        for slot in Self::SLOTS.iter() {
            if !pen.touches(slot.ink()) {
                continue;
            }
            match slot.kind {
                SlotKind::Dot => Self::dot(pen, p, slot),
                SlotKind::Digit(i) => {
                    if let Some(d) = digits[i] {
                        Masks::get().blit(pen, p, slot, d);
                    }
                }
            }
        }
    }

    fn dot<S: Surface>(pen: &mut Painter<'_, S>, p: &Palette, slot: &Slot) {
        let d = slot.stroke() * 1.15;
        let r = [
            slot.x as f32 + (slot.w as f32 - d) * 0.5,
            (slot.y + slot.h) as f32 - d,
            d,
            d,
        ];
        pen.rrect(
            [r[0] + 1.0, r[1] + 1.5, d, d],
            d * 0.5,
            p.digit_shadow,
            p.digit_shadow,
            0.55,
        );
        pen.rrect(r, d * 0.5, p.digit_top, p.digit_bot, 1.0);
    }
}

struct Outline;

impl Outline {
    fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
        Fast::sqrt((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1))
    }

    fn fillet(pts: &[(f32, f32)], closed: bool, rad: f32) -> Poly {
        let n = pts.len();
        let mut out = Poly::new();
        for i in 0..n {
            let p = pts[i];
            if !(closed || (i > 0 && i + 1 < n)) || rad <= 0.0 {
                out.push(p).ok();
                continue;
            }
            let a = pts[(i + n - 1) % n];
            let c = pts[(i + 1) % n];
            let (la, lc) = (Self::dist(a, p), Self::dist(p, c));
            let rr = rad.min(la * 0.5).min(lc * 0.5);
            let pa = (p.0 + (a.0 - p.0) / la * rr, p.1 + (a.1 - p.1) / la * rr);
            let pc = (p.0 + (c.0 - p.0) / lc * rr, p.1 + (c.1 - p.1) / lc * rr);
            for k in 0..=10 {
                let t = k as f32 / 10.0;
                let u = 1.0 - t;
                out.push((
                    u * u * pa.0 + 2.0 * u * t * p.0 + t * t * pc.0,
                    u * u * pa.1 + 2.0 * u * t * p.1 + t * t * pc.1,
                ))
                .ok();
            }
        }
        if closed {
            if let Some(first) = out.first().copied() {
                out.push(first).ok();
            }
        }
        out
    }

    fn line(pts: &[(f32, f32)]) -> Poly {
        let mut out = Poly::new();
        for p in pts {
            out.push(*p).ok();
        }
        out
    }

    fn glyph(d: u8, w: f32, h: f32, s: f32) -> Glyph {
        let l = s * 0.5;
        let r = w - s * 0.5;
        let t = s * 0.5;
        let b = h - s * 0.5;
        let m = t + (b - t) * 0.5;
        let cw = r - l;
        let rad = w * 0.42;
        let open = |pts: &[(f32, f32)]| Self::fillet(pts, false, rad);
        let closed = |pts: &[(f32, f32)]| Self::fillet(pts, true, rad);
        let mut g = Glyph::new();
        match d {
            0 => {
                g.push(closed(&[(l, t), (r, t), (r, b), (l, b)])).ok();
            }
            1 => {
                let x1 = l + cw * 0.62;
                g.push(Self::fillet(
                    &[(x1 - cw * 0.45, t + (b - t) * 0.2), (x1, t), (x1, b)],
                    false,
                    rad * 0.25,
                ))
                .ok();
            }
            2 => {
                g.push(open(&[(l, t), (r, t), (r, m), (l, m), (l, b), (r, b)])).ok();
            }
            3 => {
                g.push(open(&[(l, t), (r, t), (r, b), (l, b)])).ok();
                g.push(Self::line(&[(l + cw * 0.28, m), (r, m)])).ok();
            }
            4 => {
                let x4 = l + cw * 0.74;
                let y4 = t + (b - t) * 0.68;
                g.push(Self::fillet(&[(x4, b), (x4, t), (l, y4), (r, y4)], false, rad * 0.2))
                    .ok();
            }
            5 => {
                g.push(open(&[(r, t), (l, t), (l, m), (r, m), (r, b), (l, b)])).ok();
            }
            6 => {
                g.push(open(&[(r, t), (l, t), (l, b), (r, b), (r, m), (l, m)])).ok();
            }
            7 => {
                g.push(Self::fillet(&[(l, t), (r, t), (l + cw * 0.32, b)], false, rad * 0.3))
                    .ok();
            }
            8 => {
                let i = cw * 0.07;
                g.push(closed(&[(l + i, t), (r - i, t), (r - i, m), (l + i, m)])).ok();
                g.push(closed(&[(l, m), (r, m), (r, b), (l, b)])).ok();
            }
            _ => {
                g.push(open(&[(l, b), (r, b), (r, t), (l, t), (l, m), (r, m)])).ok();
            }
        }
        g
    }

    fn distance(g: &Glyph, x: f32, y: f32) -> f32 {
        let mut d = f32::MAX;
        for poly in g.iter() {
            d = d.min(Sdf::polyline(x, y, poly));
        }
        d
    }
}

const BIG_MW: usize = (Face::BIG_W + 3) as usize;
const BIG_MH: usize = (Face::BIG_H + 4) as usize;
const SMALL_MW: usize = (Face::SMALL_W + 3) as usize;
const SMALL_MH: usize = (Face::SMALL_H + 4) as usize;

pub struct Masks {
    big: [[u8; BIG_MW * BIG_MH]; 10],
    small: [[u8; SMALL_MW * SMALL_MH]; 10],
}

impl Masks {
    const SHADOW_DX: f32 = 1.0;
    const SHADOW_DY: f32 = 1.5;
    const SHADOW_ALPHA: f32 = 0.6;

    /// The masks, built in place on first use. Not `OnceLock::get_or_init`:
    /// that runs the build inside a critical section, and the build takes tens
    /// of milliseconds, which froze every interrupt (the SPI link to main
    /// included) on the first MAIN frame. Only the MAIN render task draws
    /// numerals, so a second caller just waits for the first build.
    pub fn get() -> &'static Masks {
        const EMPTY: u8 = 0;
        const BUILDING: u8 = 1;
        const READY: u8 = 2;
        struct Cell(UnsafeCell<Masks>);
        // SAFETY: written only by the caller that moves STATE from EMPTY to
        // BUILDING, read only after STATE is READY (release/acquire).
        unsafe impl Sync for Cell {}
        static CELL: Cell = Cell(UnsafeCell::new(Masks {
            big: [[0; BIG_MW * BIG_MH]; 10],
            small: [[0; SMALL_MW * SMALL_MH]; 10],
        }));
        static STATE: AtomicU8 = AtomicU8::new(EMPTY);

        if STATE
            .compare_exchange(EMPTY, BUILDING, Ordering::Acquire, Ordering::Acquire)
            .is_ok()
        {
            // SAFETY: this caller won EMPTY -> BUILDING, so it is the only writer
            // and nobody reads before READY.
            Self::build(unsafe { &mut *CELL.0.get() });
            STATE.store(READY, Ordering::Release);
        }
        while STATE.load(Ordering::Acquire) != READY {
            core::hint::spin_loop();
        }
        // SAFETY: READY was published after the last write.
        unsafe { &*CELL.0.get() }
    }

    fn build(m: &mut Masks) {
        for d in 0..10u8 {
            Self::fill(
                &mut m.big[d as usize],
                BIG_MW,
                d,
                Face::BIG_W as f32,
                Face::BIG_H as f32,
                Face::BIG_STROKE,
            );
            Self::fill(
                &mut m.small[d as usize],
                SMALL_MW,
                d,
                Face::SMALL_W as f32,
                Face::SMALL_H as f32,
                Face::SMALL_STROKE,
            );
        }
    }

    fn fill(out: &mut [u8], mw: usize, d: u8, w: f32, h: f32, s: f32) {
        let g = Outline::glyph(d, w, h, s);
        let half = s * 0.5;
        for (i, px) in out.iter_mut().enumerate() {
            let x = (i % mw) as f32 - 0.5;
            let y = (i / mw) as f32 - 0.5;
            let cg = (0.5 - (Outline::distance(&g, x, y) - half)).clamp(0.0, 1.0);
            let cs = (0.5
                - (Outline::distance(&g, x - Self::SHADOW_DX, y - Self::SHADOW_DY) - half))
                .clamp(0.0, 1.0);
            *px = (((cg * 15.0 + 0.5) as u8) << 4) | (cs * 15.0 + 0.5) as u8;
        }
    }

    fn blit<S: Surface>(&self, pen: &mut Painter<'_, S>, p: &Palette, slot: &Slot, d: u8) {
        let (mask, mw): (&[u8], usize) = if slot.small {
            (&self.small[d as usize], SMALL_MW)
        } else {
            (&self.big[d as usize], BIG_MW)
        };
        let ox = slot.x - 1;
        let oy = slot.y - 1;
        let h = slot.h as f32;
        for (row, line) in mask.chunks_exact(mw).enumerate() {
            let y = oy + row as i32;
            let c = p
                .digit_top
                .mix(p.digit_bot, (y as f32 + 0.5 - slot.y as f32) / h);
            for (col, v) in line.iter().enumerate() {
                if *v == 0 {
                    continue;
                }
                let x = ox + col as i32;
                let shadow = (*v & 0x0f) as f32 / 15.0;
                let glyph = (*v >> 4) as f32 / 15.0;
                pen.blend(x, y, p.digit_shadow, shadow * Self::SHADOW_ALPHA, false);
                pen.blend(x, y, c, glyph, false);
            }
        }
    }
}
