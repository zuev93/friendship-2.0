use embedded_graphics::{
    mono_font::{MonoFont, MonoTextStyle},
    pixelcolor::{BinaryColor, Rgb565},
    prelude::*,
    text::{Baseline, Text},
    Pixel,
};

use crate::ui::theme::{Rgb, MIN_LABEL_FONT, SCREEN_H, SCREEN_W, VALUE_FONT};

pub trait Surface {
    fn pixel(&self, x: i32, y: i32) -> Rgb565;
    fn put(&mut self, x: i32, y: i32, c: Rgb565);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub const SCREEN: Rect = Rect::new(0, 0, SCREEN_W, SCREEN_H);

    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub fn w(self) -> i32 {
        self.x1 - self.x0
    }

    pub fn h(self) -> i32 {
        self.y1 - self.y0
    }

    pub fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    pub fn intersect(self, o: Rect) -> Option<Rect> {
        let r = Rect::new(
            self.x0.max(o.x0),
            self.y0.max(o.y0),
            self.x1.min(o.x1),
            self.y1.min(o.y1),
        );
        if r.is_empty() {
            None
        } else {
            Some(r)
        }
    }

    pub fn union(self, o: Rect) -> Rect {
        Rect::new(
            self.x0.min(o.x0),
            self.y0.min(o.y0),
            self.x1.max(o.x1),
            self.y1.max(o.y1),
        )
    }

    pub fn grow(self, n: i32) -> Rect {
        Rect::new(self.x0 - n, self.y0 - n, self.x1 + n, self.y1 + n)
    }

    pub fn f(self) -> [f32; 4] {
        [
            self.x0 as f32,
            self.y0 as f32,
            self.w() as f32,
            self.h() as f32,
        ]
    }

    pub fn window(self) -> Option<(u16, u16, u16, u16)> {
        let r = self.intersect(Rect::SCREEN)?;
        Some((r.x0 as u16, r.y0 as u16, r.w() as u16, r.h() as u16))
    }
}

pub struct Regions {
    rects: [Rect; Regions::MAX],
    len: usize,
}

impl Regions {
    pub const MAX: usize = 8;

    pub const fn new() -> Self {
        Self {
            rects: [Rect::new(0, 0, 0, 0); Regions::MAX],
            len: 0,
        }
    }

    pub fn full() -> Self {
        let mut r = Self::new();
        r.add(Rect::SCREEN);
        r
    }

    pub fn add(&mut self, r: Rect) {
        let Some(r) = r.intersect(Rect::SCREEN) else {
            return;
        };
        if self.len < Self::MAX {
            self.rects[self.len] = r;
            self.len += 1;
        } else {
            let last = &mut self.rects[Self::MAX - 1];
            *last = last.union(r);
        }
    }

    pub fn as_slice(&self) -> &[Rect] {
        &self.rects[..self.len]
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn is_full_screen(&self) -> bool {
        self.as_slice().iter().any(|r| *r == Rect::SCREEN)
    }

    pub fn windows(&self, out: &mut [(u16, u16, u16, u16); Regions::MAX]) -> usize {
        let mut n = 0;
        for r in self.as_slice() {
            if let Some(w) = r.window() {
                out[n] = w;
                n += 1;
            }
        }
        n
    }
}

impl Default for Regions {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Fast;

impl Fast {
    pub fn sqrt(x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        let y = f32::from_bits(0x5f37_59df - (x.to_bits() >> 1));
        let y = y * (1.5 - 0.5 * x * y * y);
        let y = y * (1.5 - 0.5 * x * y * y);
        x * y
    }
}

pub struct Sdf;

impl Sdf {
    pub fn rrect(px: f32, py: f32, r: [f32; 4], rad: f32) -> f32 {
        let cx = r[0] + r[2] * 0.5;
        let cy = r[1] + r[3] * 0.5;
        let qx = (px - cx).abs() - r[2] * 0.5 + rad;
        let qy = (py - cy).abs() - r[3] * 0.5 + rad;
        let ox = qx.max(0.0);
        let oy = qy.max(0.0);
        Fast::sqrt(ox * ox + oy * oy) + qx.max(qy).min(0.0) - rad
    }

    pub fn segment(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (((px - a.0) * dx + (py - a.1) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (ex, ey) = (px - a.0 - dx * t, py - a.1 - dy * t);
        Fast::sqrt(ex * ex + ey * ey)
    }

    pub fn polyline(px: f32, py: f32, pts: &[(f32, f32)]) -> f32 {
        if pts.len() == 1 {
            return Self::segment(px, py, pts[0], pts[0]);
        }
        let mut d = f32::MAX;
        for w in pts.windows(2) {
            d = d.min(Self::segment(px, py, w[0], w[1]));
        }
        d
    }

    pub fn convex(px: f32, py: f32, pts: &[(f32, f32)]) -> f32 {
        let n = pts.len();
        let mut area = 0.0;
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            area += a.0 * b.1 - b.0 * a.1;
        }
        let sign = if area > 0.0 { -1.0 } else { 1.0 };
        let mut d = f32::MIN;
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            let (ex, ey) = (b.0 - a.0, b.1 - a.1);
            let len = Fast::sqrt(ex * ex + ey * ey);
            let cross = (ex * (py - a.1) - ey * (px - a.0)) / len;
            d = d.max(cross * sign);
        }
        d
    }
}

#[derive(Clone, Copy)]
pub enum Align {
    Center,
    Left(i32),
    Right(i32),
}

#[derive(Clone, Copy)]
pub struct Run<'t> {
    pub font: &'static MonoFont<'static>,
    pub bold: bool,
    pub text: &'t str,
    pub fg: Rgb,
}

impl<'t> Run<'t> {
    pub fn caption(text: &'t str, fg: Rgb) -> Self {
        Self {
            font: MIN_LABEL_FONT,
            bold: false,
            text,
            fg,
        }
    }

    pub fn value(text: &'t str, fg: Rgb) -> Self {
        Self {
            font: VALUE_FONT,
            bold: true,
            text,
            fg,
        }
    }

    pub fn width(&self) -> i32 {
        let adv = (self.font.character_size.width + self.font.character_spacing) as i32;
        self.text.chars().count() as i32 * adv - self.font.character_spacing as i32
            + self.bold as i32
    }
}

pub struct RunWidths;

impl RunWidths {
    pub const GAP: i32 = 5;

    pub fn total(runs: &[Run]) -> i32 {
        let sum: i32 = runs.iter().map(Run::width).sum();
        sum + Self::GAP * (runs.len() as i32 - 1).max(0)
    }
}

struct InkMask {
    rows: [u128; InkMask::ROWS],
}

impl InkMask {
    const ROWS: usize = 24;

    fn render(font: &'static MonoFont<'static>, s: &str) -> Self {
        let mut m = Self {
            rows: [0; Self::ROWS],
        };
        let style = MonoTextStyle::new(font, BinaryColor::On);
        Text::with_baseline(s, Point::zero(), style, Baseline::Top)
            .draw(&mut m)
            .ok();
        m
    }

    fn on(&self, x: i32, y: usize) -> bool {
        (0..128).contains(&x) && self.rows[y] & (1u128 << x) != 0
    }

    fn caps(font: &'static MonoFont<'static>) -> (i32, i32) {
        let m = Self::render(font, "H");
        let mut top = 0;
        let mut bot = 0;
        let mut seen = false;
        for (y, row) in m.rows.iter().enumerate() {
            if *row != 0 {
                if !seen {
                    top = y as i32;
                    seen = true;
                }
                bot = y as i32;
            }
        }
        let base = font.baseline as i32;
        (top - base, bot - base)
    }
}

impl OriginDimensions for InkMask {
    fn size(&self) -> Size {
        Size::new(128, Self::ROWS as u32)
    }
}

impl DrawTarget for InkMask {
    type Color = BinaryColor;
    type Error = core::convert::Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(Point { x, y }, c) in pixels {
            if c.is_on() && (0..128).contains(&x) && (0..Self::ROWS as i32).contains(&y) {
                self.rows[y as usize] |= 1u128 << x;
            }
        }
        Ok(())
    }
}

const BAYER: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

pub struct Painter<'a, S: Surface> {
    s: &'a mut S,
    clip: Rect,
}

impl<'a, S: Surface> Painter<'a, S> {
    pub fn new(s: &'a mut S, clip: Rect) -> Self {
        let clip = clip
            .intersect(Rect::SCREEN)
            .unwrap_or(Rect::new(0, 0, 0, 0));
        Self { s, clip }
    }

    pub fn clip(&self) -> Rect {
        self.clip
    }

    pub fn touches(&self, r: Rect) -> bool {
        r.intersect(self.clip).is_some()
    }

    fn bias(x: i32, y: i32, dither: bool) -> f32 {
        if dither {
            (BAYER[((y & 3) * 4 + (x & 3)) as usize] as f32 + 0.5) / 16.0
        } else {
            0.5
        }
    }

    fn inside(&self, x: i32, y: i32) -> bool {
        x >= self.clip.x0 && x < self.clip.x1 && y >= self.clip.y0 && y < self.clip.y1
    }

    fn set(&mut self, x: i32, y: i32, c: Rgb, dither: bool) {
        self.s.put(x, y, c.to565(Self::bias(x, y, dither)));
    }

    pub fn put(&mut self, x: i32, y: i32, c: Rgb565) {
        if self.inside(x, y) {
            self.s.put(x, y, c);
        }
    }

    pub fn blend(&mut self, x: i32, y: i32, c: Rgb, a: f32, dither: bool) {
        if a <= 0.0 || !self.inside(x, y) {
            return;
        }
        if a >= 1.0 {
            self.set(x, y, c, dither);
            return;
        }
        let d = Rgb::from565(self.s.pixel(x, y));
        self.set(x, y, d.mix(c, a), dither);
    }

    fn span(&self, b: [f32; 4]) -> Option<Rect> {
        Rect::new(
            b[0] as i32 - 1,
            b[1] as i32 - 1,
            b[2] as i32 + 2,
            b[3] as i32 + 2,
        )
        .intersect(self.clip)
    }

    pub fn vgrad(&mut self, r: Rect, top: Rgb, bot: Rgb) {
        let Some(v) = r.intersect(self.clip) else {
            return;
        };
        let span = (r.h() - 1).max(1) as f32;
        for y in v.y0..v.y1 {
            let c = top.mix(bot, (y - r.y0) as f32 / span);
            let row = [
                c.to565(Self::bias(0, y, true)),
                c.to565(Self::bias(1, y, true)),
                c.to565(Self::bias(2, y, true)),
                c.to565(Self::bias(3, y, true)),
            ];
            for x in v.x0..v.x1 {
                self.s.put(x, y, row[(x & 3) as usize]);
            }
        }
    }

    pub fn copy_row(&mut self, y: i32, x0: i32, x1: i32, src: &[Rgb565]) {
        if y < self.clip.y0 || y >= self.clip.y1 {
            return;
        }
        for x in x0.max(self.clip.x0)..x1.min(self.clip.x1) {
            if let Some(c) = src.get((x - x0) as usize) {
                self.s.put(x, y, *c);
            }
        }
    }

    pub fn shape<F, P>(&mut self, b: [f32; 4], sdf: F, paint: P, alpha: f32, dither: bool)
    where
        F: Fn(f32, f32) -> f32,
        P: Fn(f32, f32) -> Rgb,
    {
        let Some(v) = self.span(b) else {
            return;
        };
        for y in v.y0..v.y1 {
            let fy = y as f32 + 0.5;
            for x in v.x0..v.x1 {
                let fx = x as f32 + 0.5;
                let cov = (0.5 - sdf(fx, fy)).clamp(0.0, 1.0) * alpha;
                if cov > 0.0 {
                    self.blend(x, y, paint(fx, fy), cov, dither);
                }
            }
        }
    }

    pub fn rrect(&mut self, r: [f32; 4], rad: f32, top: Rgb, bot: Rgb, alpha: f32) {
        let Some(v) = self.span([r[0], r[1], r[0] + r[2], r[1] + r[3]]) else {
            return;
        };
        let rad = rad.min(r[2] * 0.5).min(r[3] * 0.5);
        let dither = top != bot;
        let ix0 = (r[0] + 1.0) as i32 + 1;
        let ix1 = (r[0] + r[2] - 1.0) as i32;
        for y in v.y0..v.y1 {
            let fy = y as f32 + 0.5;
            let c = top.mix(bot, (fy - r[1]) / r[3]);
            let inner = fy - r[1] >= rad + 1.0 && r[1] + r[3] - fy >= rad + 1.0;
            for x in v.x0..v.x1 {
                if inner && x >= ix0 && x < ix1 {
                    self.blend(x, y, c, alpha, dither);
                    continue;
                }
                let cov = (0.5 - Sdf::rrect(x as f32 + 0.5, fy, r, rad)).clamp(0.0, 1.0) * alpha;
                if cov > 0.0 {
                    self.blend(x, y, c, cov, dither);
                }
            }
        }
    }

    pub fn rrect_line(&mut self, r: [f32; 4], rad: f32, width: f32, c: Rgb, alpha: f32) {
        let rad = rad.min(r[2] * 0.5).min(r[3] * 0.5);
        let half = width * 0.5;
        let Some(v) = self.span([r[0], r[1], r[0] + r[2], r[1] + r[3]]) else {
            return;
        };
        let ix0 = r[0] + width + 1.0;
        let ix1 = r[0] + r[2] - width - 1.0;
        let iy0 = r[1] + width + rad + 1.0;
        let iy1 = r[1] + r[3] - width - rad - 1.0;
        for y in v.y0..v.y1 {
            let fy = y as f32 + 0.5;
            for x in v.x0..v.x1 {
                let fx = x as f32 + 0.5;
                if fx > ix0 && fx < ix1 && fy > iy0 && fy < iy1 {
                    continue;
                }
                let d = (Sdf::rrect(fx, fy, r, rad) + half).abs() - half;
                let cov = (0.5 - d).clamp(0.0, 1.0) * alpha;
                if cov > 0.0 {
                    self.blend(x, y, c, cov, false);
                }
            }
        }
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, c: Rgb, alpha: f32) {
        let pad = width;
        self.shape(
            [
                a.0.min(b.0) - pad,
                a.1.min(b.1) - pad,
                a.0.max(b.0) + pad,
                a.1.max(b.1) + pad,
            ],
            |x, y| Sdf::segment(x, y, a, b) - width * 0.5,
            |_, _| c,
            alpha,
            false,
        );
    }

    pub fn polyline(&mut self, pts: &[(f32, f32)], width: f32, c: Rgb, alpha: f32) {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for p in pts {
            b = [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)];
        }
        let pad = width;
        self.shape(
            [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad],
            |x, y| Sdf::polyline(x, y, pts) - width * 0.5,
            |_, _| c,
            alpha,
            false,
        );
    }

    pub fn convex(&mut self, pts: &[(f32, f32)], c: Rgb, alpha: f32) {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for p in pts {
            b = [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)];
        }
        self.shape(b, |x, y| Sdf::convex(x, y, pts), |_, _| c, alpha, false);
    }

    pub fn arc(&mut self, center: (f32, f32), r: f32, width: f32, angles: (f32, f32), c: Rgb, alpha: f32) {
        let (cx, cy) = center;
        let half = width * 0.5;
        let (s0, c0) = (libm::sinf(angles.0), libm::cosf(angles.0));
        let (s1, c1) = (libm::sinf(angles.1), libm::cosf(angles.1));
        let (e0, e1) = ((cx + r * s0, cy - r * c0), (cx + r * s1, cy - r * c1));
        let top = if angles.0 <= 0.0 && angles.1 >= 0.0 {
            cy - r
        } else {
            e0.1.min(e1.1)
        };
        let b = [
            e0.0.min(e1.0) - width,
            top - width,
            e0.0.max(e1.0) + width,
            e0.1.max(e1.1) + width,
        ];
        self.shape(
            b,
            |x, y| {
                let (vx, vy) = (x - cx, y - cy);
                let len = Fast::sqrt(vx * vx + vy * vy);
                let band = (len - r).abs() - half;
                if band > 1.0 {
                    return band;
                }
                let after_start = vx * c0 + vy * s0 >= 0.0;
                let before_end = vx * c1 + vy * s1 <= 0.0;
                if after_start && before_end {
                    band
                } else {
                    Sdf::segment(x, y, e0, e0).min(Sdf::segment(x, y, e1, e1)) - half
                }
            },
            |_, _| c,
            alpha,
            false,
        );
    }

    pub fn text(&mut self, font: &'static MonoFont<'static>, bold: bool, s: &str, x: i32, baseline: i32, fg: Rgb) {
        let color = fg.to565(0.5);
        let m = InkMask::render(font, s);
        let top = baseline - font.baseline as i32;
        for my in 0..InkMask::ROWS {
            if m.rows[my] == 0 {
                continue;
            }
            let y = top + my as i32;
            for mx in 0..128 {
                if !m.on(mx, my) {
                    continue;
                }
                self.put(x + mx, y, color);
                if bold && !m.on(mx + 1, my) && !m.on(mx + 2, my) {
                    self.put(x + mx + 1, y, color);
                }
            }
        }
    }

    pub fn label(&mut self, frame: Rect, align: Align, runs: &[Run]) {
        if !self.touches(frame) || runs.is_empty() {
            return;
        }
        let total = RunWidths::total(runs);
        let mut x = match align {
            Align::Center => frame.x0 + (frame.w() - total) / 2,
            Align::Left(pad) => frame.x0 + pad,
            Align::Right(pad) => frame.x1 - pad - total,
        };
        let mut top = 0;
        let mut bot = i32::MIN;
        for r in runs {
            let (t, b) = InkMask::caps(r.font);
            top = top.min(t);
            bot = bot.max(b);
        }
        let cap_h = bot - top + 1;
        let baseline = frame.y0 + (frame.h() - cap_h + 1) / 2 - top;
        for r in runs {
            self.text(r.font, r.bold, r.text, x, baseline, r.fg);
            x += r.width() + RunWidths::GAP;
        }
    }
}
