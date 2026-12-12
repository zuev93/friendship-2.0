use core::cell::RefCell;
use core::fmt::Write;

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::once_lock::OnceLock;
use embedded_graphics::{
    mono_font::{
        ascii::{FONT_10X20, FONT_6X10},
        MonoTextStyle,
    },
    pixelcolor::{raw::RawU16, Rgb565},
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle},
    text::{Baseline, Text},
};
use heapless::String;

use crate::state::input::{IfGainMode, Mode, PreselectorMode, RadioState, RfGainMode, TransmitMode};
use crate::ui::{
    meter_bar, BLACK, BLUE, BRIGHT_GREEN, CYAN, DARK_GRAY, DIM_WHITE, GRAY, GREEN, ORANGE, RED,
    WHITE, YELLOW,
};

const DBM_MIN: i8 = -120;
const DBM_S9: i8 = -73;
const DBM_MAX: i8 = -13;

const ACCUMULATOR_MAX: i16 = 1000;

pub mod dirty {
    pub const STATUS: u8 = 1 << 0;
    pub const FREQ: u8 = 1 << 1;
    pub const INFO: u8 = 1 << 2;
    pub const SMETER: u8 = 1 << 3;
    pub const VOLSQL: u8 = 1 << 4;
    pub const ALL: u8 = STATUS | FREQ | INFO | SMETER | VOLSQL;
}

#[derive(Clone, Copy)]
pub struct Region {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

pub struct MainRegions;

impl MainRegions {
    pub fn fill(mask: u8, out: &mut [Region; 5]) -> usize {
        if mask == dirty::ALL {
            out[0] = Region {
                x: 0,
                y: 0,
                w: 240,
                h: 135,
            };
            return 1;
        }
        let mut n = 0usize;
        if mask & dirty::STATUS != 0 {
            out[n] = Region {
                x: 0,
                y: 0,
                w: 240,
                h: 14,
            };
            n += 1;
        }
        if mask & dirty::FREQ != 0 {
            out[n] = Region {
                x: 0,
                y: 16,
                w: 240,
                h: 36,
            };
            n += 1;
        }
        if mask & dirty::INFO != 0 {
            out[n] = Region {
                x: 0,
                y: 58,
                w: 240,
                h: 16,
            };
            n += 1;
        }
        if mask & dirty::SMETER != 0 {
            out[n] = Region {
                x: 0,
                y: 80,
                w: 240,
                h: 24,
            };
            n += 1;
        }
        if mask & dirty::VOLSQL != 0 {
            out[n] = Region {
                x: 0,
                y: 108,
                w: 240,
                h: 27,
            };
            n += 1;
        }
        n
    }
}

pub fn dirty_mask(
    prev: Option<&RadioState>,
    next: &RadioState,
    prev_err: u32,
    next_err: u32,
) -> u8 {
    let Some(p) = prev else {
        return dirty::ALL;
    };
    let mut m = 0u8;
    if p.band != next.band
        || p.transmit_mode != next.transmit_mode
        || p.agc_mode != next.agc_mode
        || p.rf_gain_mode != next.rf_gain_mode
        || p.preselector != next.preselector
        || p.nb_active != next.nb_active
        || p.mode != next.mode
        || p.cursor_index != next.cursor_index
        || p.cursor_editing != next.cursor_editing
        || prev_err != next_err
    {
        m |= dirty::STATUS;
    }
    if p.frequency != next.frequency {
        m |= dirty::FREQ;
    }
    if p.clarifier_mode != next.clarifier_mode
        || p.clarifier_raw != next.clarifier_raw
        || p.filter_bw_hz != next.filter_bw_hz
        || p.rf_power_centipercent != next.rf_power_centipercent
        || p.microphone_raw != next.microphone_raw
        || p.power_enc_mic != next.power_enc_mic
        || p.cursor_index != next.cursor_index
        || p.cursor_editing != next.cursor_editing
    {
        m |= dirty::INFO;
    }
    if p.rssi_dbm != next.rssi_dbm {
        m |= dirty::SMETER;
    }
    if p.volume_raw != next.volume_raw
        || p.squelch_raw != next.squelch_raw
        || p.cursor_index != next.cursor_index
        || p.cursor_editing != next.cursor_editing
    {
        m |= dirty::VOLSQL;
    }
    m
}

pub fn render(target: &mut impl DrawTarget<Color = Rgb565>, state: &RadioState, error_count: u32) {
    let _ = target.clear(BLACK);
    render_content(target, state, error_count, dirty::ALL);
}

pub fn render_content(
    target: &mut impl DrawTarget<Color = Rgb565>,
    state: &RadioState,
    error_count: u32,
    mask: u8,
) {
    if mask == 0 {
        return;
    }
    if mask == dirty::ALL {
        FreqDigits::invalidate();
    }
    if mask & dirty::STATUS != 0 {
        draw_status_bar(target, state, error_count);
    }
    if mask & dirty::FREQ != 0 {
        draw_frequency(target, state.frequency);
    }
    if mask & dirty::INFO != 0 {
        draw_info_line(target, state);
    }
    if mask & dirty::SMETER != 0 {
        draw_smeter(target, state.rssi_dbm);
    }
    if mask & dirty::VOLSQL != 0 {
        draw_vol_sql(target, state);
    }
}

fn band_label(band: u8) -> &'static str {
    match band {
        0 => "160m",
        1 => "80m",
        2 => "40m",
        3 => "30m",
        4 => "20m",
        5 => "17m",
        6 => "15m",
        7 => "12m",
        8 => "10m",
        _ => "??m",
    }
}

fn cursor_highlight_color(state: &RadioState, index: u8) -> Option<Rgb565> {
    if state.cursor_index != index {
        return None;
    }
    if state.cursor_editing {
        Some(YELLOW)
    } else {
        Some(CYAN)
    }
}

fn draw_cursor_outline(
    target: &mut impl DrawTarget<Color = Rgb565>,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    color: Rgb565,
) {
    let _ = Rectangle::new(Point::new(x - 1, y), Size::new(w + 2, h))
        .into_styled(PrimitiveStyle::with_stroke(color, 1))
        .draw(target);
}

fn draw_status_bar(
    target: &mut impl DrawTarget<Color = Rgb565>,
    state: &RadioState,
    error_count: u32,
) {
    let _ = Rectangle::new(Point::new(0, 0), Size::new(240, 14))
        .into_styled(PrimitiveStyle::with_fill(DARK_GRAY))
        .draw(target);

    let style = MonoTextStyle::new(&FONT_6X10, DIM_WHITE);
    let mode_style = MonoTextStyle::new(&FONT_6X10, WHITE);

    let mut x: i32 = 2;

    let bl = band_label(state.band);
    let bl_x = x;
    let bl_w = (bl.len() as u32) * 6;
    Text::new(bl, Point::new(x, 10), mode_style)
        .draw(target)
        .ok();
    if let Some(color) = cursor_highlight_color(state, 0) {
        draw_cursor_outline(target, bl_x, 0, bl_w, 14, color);
    }
    x += bl_w as i32 + 4;

    let tx_mode = match state.transmit_mode {
        TransmitMode::Usb => "USB",
        TransmitMode::Lsb => "LSB",
        TransmitMode::Cw => "CW",
        TransmitMode::Am => "AM",
    };
    let tm_x = x;
    let tm_w = (tx_mode.len() as u32) * 6;
    Text::new(tx_mode, Point::new(x, 10), mode_style)
        .draw(target)
        .ok();
    if let Some(color) = cursor_highlight_color(state, 1) {
        draw_cursor_outline(target, tm_x, 0, tm_w, 14, color);
    }
    x += tm_w as i32 + 4;

    let agc = match state.agc_mode {
        IfGainMode::Manual => "AGC:M",
        IfGainMode::AgcFast => "AGC:F",
        IfGainMode::AgcSlow => "AGC:S",
    };
    let agc_x = x;
    let agc_w = (agc.len() as u32) * 6;
    Text::new(agc, Point::new(x, 10), style).draw(target).ok();
    if let Some(color) = cursor_highlight_color(state, 2) {
        draw_cursor_outline(target, agc_x, 0, agc_w, 14, color);
    }
    x += agc_w as i32 + 4;

    let rf = match state.rf_gain_mode {
        RfGainMode::Attenuator => "ATT",
        RfGainMode::Normal => "IPO",
        RfGainMode::Preamp => "AMP",
    };
    let rf_w = (rf.len() as u32) * 6;
    Text::new(rf, Point::new(x, 10), style).draw(target).ok();
    if let Some(color) = cursor_highlight_color(state, 3) {
        draw_cursor_outline(target, x, 0, rf_w, 14, color);
    }
    x += rf_w as i32 + 4;

    let pre = match state.preselector {
        PreselectorMode::Off => "No pre",
        PreselectorMode::Pre1 => "Pre1",
        PreselectorMode::Pre2 => "Pre2",
    };
    let pre_w = (pre.len() as u32) * 6;
    Text::new(pre, Point::new(x, 10), style).draw(target).ok();
    if let Some(color) = cursor_highlight_color(state, 4) {
        draw_cursor_outline(target, x, 0, pre_w, 14, color);
    }
    x += pre_w as i32 + 4;

    if state.nb_active {
        let nb_style = MonoTextStyle::new(&FONT_6X10, RED);
        Text::new("NB", Point::new(x, 10), nb_style).draw(target).ok();
    }

    let (mode_label, mode_color) = match state.mode {
        Mode::StandBy => ("STBY", GRAY),
        Mode::Rx => ("RX", BRIGHT_GREEN),
        Mode::Tx => ("TX", RED),
        Mode::Booting => ("BOOT", CYAN),
        Mode::WarmUp(_) => ("WARM", YELLOW),
        Mode::CoolDown => ("COOL", ORANGE),
        Mode::Degraded => ("FAULT", RED),
    };
    let mode_rx_style = MonoTextStyle::new(&FONT_6X10, mode_color);
    let mode_x = 240 - (mode_label.len() as i32) * 6 - 2;
    Text::new(mode_label, Point::new(mode_x, 10), mode_rx_style)
        .draw(target)
        .ok();

    if error_count > 0 {
        let err_style = MonoTextStyle::new(&FONT_6X10, RED);
        let mut buf: String<8> = String::new();
        let _ = write!(buf, "E:{}", error_count);
        let err_x = mode_x - (buf.len() as i32) * 6 - 4;
        Text::new(&buf, Point::new(err_x, 10), err_style)
            .draw(target)
            .ok();
    }
}

struct FreqDigitCanvas {
    pixels: [Rgb565; FreqDigits::GLYPH_W * FreqDigits::GLYPH_H],
}

impl OriginDimensions for FreqDigitCanvas {
    fn size(&self) -> Size {
        Size::new(FreqDigits::GLYPH_W as u32, FreqDigits::GLYPH_H as u32)
    }
}

impl DrawTarget for FreqDigitCanvas {
    type Color = Rgb565;
    type Error = core::convert::Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(point, color) in pixels {
            if point.x >= 0
                && point.y >= 0
                && point.x < FreqDigits::GLYPH_W as i32
                && point.y < FreqDigits::GLYPH_H as i32
            {
                self.pixels[point.y as usize * FreqDigits::GLYPH_W + point.x as usize] = color;
            }
        }
        Ok(())
    }
}

struct FreqLast {
    bytes: [u8; 16],
    len: u8,
    x: i32,
}

struct FreqDigits;

impl FreqDigits {
    const GLYPH_W: usize = 10;
    const GLYPH_H: usize = 20;
    const GLYPH_BYTES: usize = Self::GLYPH_W * Self::GLYPH_H * 2;
    const BASELINE_Y: i32 = 40;
    const GLYPH_TOP_Y: i32 = Self::BASELINE_Y - FONT_10X20.baseline as i32;
    const CHARS: &'static [u8] = b"0123456789.";

    fn glyphs() -> &'static [[u8; Self::GLYPH_BYTES]; 11] {
        static GLYPHS: OnceLock<[[u8; FreqDigits::GLYPH_BYTES]; 11]> = OnceLock::new();
        GLYPHS.get_or_init(Self::render_glyphs)
    }

    fn last() -> &'static Mutex<CriticalSectionRawMutex, RefCell<FreqLast>> {
        static LAST: Mutex<CriticalSectionRawMutex, RefCell<FreqLast>> =
            Mutex::new(RefCell::new(FreqLast {
                bytes: [0; 16],
                len: 0,
                x: 0,
            }));
        &LAST
    }

    fn invalidate() {
        Self::last().lock(|cell| {
            cell.borrow_mut().len = 0;
        });
    }

    fn render_glyphs() -> [[u8; Self::GLYPH_BYTES]; 11] {
        let style = MonoTextStyle::new(&FONT_10X20, WHITE);
        let mut out = [[0u8; Self::GLYPH_BYTES]; 11];
        for (i, &ch) in Self::CHARS.iter().enumerate() {
            let mut canvas = FreqDigitCanvas {
                pixels: [BLACK; Self::GLYPH_W * Self::GLYPH_H],
            };
            let mut tmp = [0u8; 2];
            tmp[0] = ch;
            let s = core::str::from_utf8(&tmp[..1]).unwrap_or(".");
            Text::with_baseline(s, Point::new(0, 0), style, Baseline::Top)
                .draw(&mut canvas)
                .ok();
            for (px, slot) in canvas.pixels.iter().zip(out[i].chunks_exact_mut(2)) {
                let raw = RawU16::from(*px).into_inner();
                slot[0] = (raw >> 8) as u8;
                slot[1] = raw as u8;
            }
        }
        out
    }

    fn glyph_index(ch: u8) -> Option<usize> {
        match ch {
            b'0'..=b'9' => Some((ch - b'0') as usize),
            b'.' => Some(10),
            _ => None,
        }
    }

    fn blit_glyph(
        target: &mut impl DrawTarget<Color = Rgb565>,
        x: i32,
        y: i32,
        glyph: &[u8; Self::GLYPH_BYTES],
    ) {
        let area = Rectangle::new(
            Point::new(x, y),
            Size::new(Self::GLYPH_W as u32, Self::GLYPH_H as u32),
        );
        let colors = glyph.chunks_exact(2).map(|pair| {
            Rgb565::from(RawU16::new(u16::from_be_bytes([pair[0], pair[1]])))
        });
        let _ = target.fill_contiguous(&area, colors);
    }

    fn draw(target: &mut impl DrawTarget<Color = Rgb565>, frequency: u32) {
        let mhz = frequency / 1_000_000;
        let khz = (frequency % 1_000_000) / 1_000;
        let hz = frequency % 1_000;

        let mut freq_str: String<16> = String::new();
        let _ = write!(freq_str, "{}.{:03}.{:03}", mhz, khz, hz);
        let bytes = freq_str.as_bytes();
        let text_width = bytes.len() as i32 * Self::GLYPH_W as i32;
        let freq_x = (240 - text_width) / 2;
        let glyphs = Self::glyphs();

        let partial = Self::last().lock(|cell| {
            let last = cell.borrow();
            last.len == bytes.len() as u8 && last.x == freq_x && last.len > 0
        });

        if partial {
            let mut changed = [false; 16];
            Self::last().lock(|cell| {
                let last = cell.borrow();
                for (i, &ch) in bytes.iter().enumerate() {
                    changed[i] = last.bytes.get(i).copied() != Some(ch);
                }
            });
            for (i, &ch) in bytes.iter().enumerate() {
                if changed[i] {
                    if let Some(idx) = Self::glyph_index(ch) {
                        Self::blit_glyph(
                            target,
                            freq_x + i as i32 * Self::GLYPH_W as i32,
                            Self::GLYPH_TOP_Y,
                            &glyphs[idx],
                        );
                    }
                }
            }
        } else {
            let _ = Rectangle::new(Point::new(0, 16), Size::new(240, 36))
                .into_styled(PrimitiveStyle::with_fill(BLACK))
                .draw(target);

            for (i, &ch) in bytes.iter().enumerate() {
                if let Some(idx) = Self::glyph_index(ch) {
                    Self::blit_glyph(
                        target,
                        freq_x + i as i32 * Self::GLYPH_W as i32,
                        Self::GLYPH_TOP_Y,
                        &glyphs[idx],
                    );
                }
            }

            let unit_style = MonoTextStyle::new(&FONT_6X10, GRAY);
            Text::new(
                "MHz",
                Point::new(freq_x + text_width + 4, Self::BASELINE_Y),
                unit_style,
            )
            .draw(target)
            .ok();
        }

        Self::last().lock(|cell| {
            let mut last = cell.borrow_mut();
            last.bytes = [0; 16];
            last.bytes[..bytes.len()].copy_from_slice(bytes);
            last.len = bytes.len() as u8;
            last.x = freq_x;
        });
    }
}

fn draw_frequency(target: &mut impl DrawTarget<Color = Rgb565>, frequency: u32) {
    FreqDigits::draw(target, frequency);
}

fn draw_info_line(target: &mut impl DrawTarget<Color = Rgb565>, state: &RadioState) {
    let y: i32 = 70;
    let _ = Rectangle::new(Point::new(0, y - 12), Size::new(240, 16))
        .into_styled(PrimitiveStyle::with_fill(BLACK))
        .draw(target);
    let style = MonoTextStyle::new(&FONT_6X10, DIM_WHITE);

    let mut x: i32 = 2;

    if state.clarifier_mode != 0 {
        let label = if state.clarifier_mode == 1 {
            "RIT"
        } else {
            "XIT"
        };
        let offset_from_center = state.clarifier_raw as i32 - (ACCUMULATOR_MAX as i32 / 2);
        let offset_hz = (offset_from_center * 5000) / (ACCUMULATOR_MAX as i32 / 2);
        let mut rit_str: String<16> = String::new();
        if offset_hz >= 0 {
            let _ = write!(
                rit_str,
                "{} +{}.{:02}k",
                label,
                offset_hz / 1000,
                (offset_hz % 1000) / 10
            );
        } else {
            let abs_hz = -offset_hz;
            let _ = write!(
                rit_str,
                "{} -{}.{:02}k",
                label,
                abs_hz / 1000,
                (abs_hz % 1000) / 10
            );
        }
        Text::new(&rit_str, Point::new(x, y), style)
            .draw(target)
            .ok();
        x += (rit_str.len() as i32) * 6 + 6;
    }

    let mut bw_str: String<10> = String::new();
    if state.filter_bw_hz >= 1000 {
        let _ = write!(
            bw_str,
            "BW:{}.{}k",
            state.filter_bw_hz / 1000,
            (state.filter_bw_hz % 1000) / 100
        );
    } else {
        let _ = write!(bw_str, "BW:{}Hz", state.filter_bw_hz);
    }
    let bw_x = x;
    let bw_w = (bw_str.len() as u32) * 6;
    Text::new(&bw_str, Point::new(x, y), style)
        .draw(target)
        .ok();
    if let Some(color) = cursor_highlight_color(state, 5) {
        draw_cursor_outline(target, bw_x, y - 10, bw_w, 14, color);
    }
    x += bw_w as i32 + 6;

    let mut pwr_str: String<12> = String::new();
    if state.power_enc_mic {
        let mic_pct = (state.microphone_raw.clamp(0, 1000) as u32 * 100) / 1000;
        let _ = write!(pwr_str, "MIC:{}%", mic_pct);
    } else {
        let pwr_percent = state.rf_power_centipercent / 100;
        let _ = write!(pwr_str, "PWR:{}%", pwr_percent);
    }
    let pwr_x = x;
    let pwr_w = (pwr_str.len() as u32) * 6;
    Text::new(&pwr_str, Point::new(x, y), style)
        .draw(target)
        .ok();
    if let Some(color) = cursor_highlight_color(state, 6) {
        draw_cursor_outline(target, pwr_x, y - 10, pwr_w, 14, color);
    }
}

fn dbm_to_bar(dbm: i8) -> u16 {
    let clamped = dbm.clamp(DBM_MIN, DBM_MAX);
    ((clamped as i32 - DBM_MIN as i32) * 4095 / (DBM_MAX as i32 - DBM_MIN as i32)) as u16
}

fn s9_bar() -> u16 {
    dbm_to_bar(DBM_S9)
}

fn draw_smeter(target: &mut impl DrawTarget<Color = Rgb565>, dbm: i8) {
    let bar_y: i32 = 80;
    let bar_height: u32 = 16;
    let bar_x: i32 = 4;
    let bar_width: u32 = 160;

    let _ = Rectangle::new(Point::new(0, bar_y), Size::new(240, 24))
        .into_styled(PrimitiveStyle::with_fill(BLACK))
        .draw(target);

    let value = dbm_to_bar(dbm);

    meter_bar::draw_gradient_meter(
        target,
        bar_x,
        bar_y,
        bar_width,
        bar_height,
        value,
        4095,
        s9_bar(),
        GREEN,
        YELLOW,
        DARK_GRAY,
    );

    let readout_style = MonoTextStyle::new(&FONT_6X10, WHITE);
    let dim_style = MonoTextStyle::new(&FONT_6X10, DIM_WHITE);

    let mut dbm_str: String<10> = String::new();
    let _ = write!(dbm_str, "{}dBm", dbm);
    Text::new(&dbm_str, Point::new(168, bar_y + 11), dim_style)
        .draw(target)
        .ok();

    let mut s_str: String<8> = String::new();
    if dbm <= DBM_S9 {
        let s_unit = ((dbm as i32 - DBM_MIN as i32) * 9) / (DBM_S9 as i32 - DBM_MIN as i32);
        let s_unit = s_unit.clamp(0, 9);
        let _ = write!(s_str, "S{}", s_unit);
    } else {
        let over = dbm as i32 - DBM_S9 as i32;
        let over = (over / 10) * 10;
        let _ = write!(s_str, "S9+{}", over);
    }
    Text::new(&s_str, Point::new(218, bar_y + 11), readout_style)
        .draw(target)
        .ok();
}

fn draw_vol_sql(target: &mut impl DrawTarget<Color = Rgb565>, state: &RadioState) {
    let y: i32 = 108;
    let bar_height: u32 = 12;
    let label_style = MonoTextStyle::new(&FONT_6X10, DIM_WHITE);

    let _ = Rectangle::new(Point::new(0, y), Size::new(240, 28))
        .into_styled(PrimitiveStyle::with_fill(BLACK))
        .draw(target);

    Text::new("VOL", Point::new(2, y + 10), label_style)
        .draw(target)
        .ok();
    let vol_value = state.volume_raw.max(0) as u16;
    meter_bar::draw_meter_bar(
        target,
        24,
        y,
        88,
        bar_height,
        vol_value,
        ACCUMULATOR_MAX as u16,
        BLUE,
        DARK_GRAY,
    );
    if let Some(color) = cursor_highlight_color(state, 7) {
        draw_cursor_outline(target, 1, y, 112, bar_height + 2, color);
    }

    Text::new("SQL", Point::new(120, y + 10), label_style)
        .draw(target)
        .ok();
    let sql_value = state.squelch_raw.max(0) as u16;
    meter_bar::draw_meter_bar(
        target,
        142,
        y,
        88,
        bar_height,
        sql_value,
        ACCUMULATOR_MAX as u16,
        GREEN,
        DARK_GRAY,
    );
    if let Some(color) = cursor_highlight_color(state, 8) {
        draw_cursor_outline(target, 119, y, 112, bar_height + 2, color);
    }
}
