mod band40m;

use embedded_graphics::{pixelcolor::{raw::RawU16, Rgb565}, prelude::*};
use image::RgbImage;
use std::path::PathBuf;

use druzhba_common::protocol_types::{
    CrashInfoCommand, PowerMenuData,
};
use druzhba_front_panel_controller::state::input::{
    FatalError, IfGainMode, Mode, PreselectorMode, RadioState, RfGainMode, TransmitMode,
};
use druzhba_front_panel_controller::state::menu_model::{
    MenuState, build_error_log_screen, build_power_screen, build_screen,
};
use druzhba_front_panel_controller::state::input::{FwUiError, FwUiPhase, FwUiState, FwUiTarget};
use druzhba_front_panel_controller::ui::error_screen;
use druzhba_front_panel_controller::ui::fw_screen::FwScreen;
use druzhba_front_panel_controller::ui::main_screen::MainScreen;
use druzhba_front_panel_controller::ui::menu_screen;
use druzhba_front_panel_controller::ui::meter_screen::MeterScreen;
use druzhba_front_panel_controller::ui::paint::Surface;
use druzhba_front_panel_controller::ui::spectrum_screen;
use druzhba_front_panel_controller::ui::spectrum_screen::{
    LegendPatch, ScopeDamage, ScopeMarks, SpectrumLayout, SpectrumPaint, WaterfallDisplayBuffer, WaterfallRing,
};
use druzhba_front_panel_controller::ui::waterfall::{AutoFloor, WaterfallLut, WfPalette};
use druzhba_front_panel_controller::state::input::KnobState;
use druzhba_front_panel_controller::ui::menu_screen::MenuView;
use druzhba_front_panel_controller::ui::paint::{Rect, Run, RunWidths};
use druzhba_front_panel_controller::ui::theme::{Palette, Rgb, Theme, SAFE_BOTTOM, SAFE_TOP};
use druzhba_front_panel_controller::ui::widgets::{
    CursorField, KeyState, Kit, Legend, CURSOR_PAD, LEGEND_ICON_W,
};

const WIDTH: usize = 240;
const HEIGHT: usize = 135;
const SCALE: u32 = 3;

struct Framebuffer {
    pixels: Box<[Rgb565; WIDTH * HEIGHT]>,
}

impl Framebuffer {
    fn new() -> Self {
        Self {
            pixels: Box::new([Rgb565::BLACK; WIDTH * HEIGHT]),
        }
    }
}

impl DrawTarget for Framebuffer {
    type Color = Rgb565;
    type Error = core::convert::Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = embedded_graphics::Pixel<Self::Color>>,
    {
        for embedded_graphics::Pixel(Point { x, y }, color) in pixels {
            if x >= 0 && x < WIDTH as i32 && y >= 0 && y < HEIGHT as i32 {
                self.pixels[y as usize * WIDTH + x as usize] = color;
            }
        }
        Ok(())
    }
}

impl Surface for Framebuffer {
    fn pixel(&self, x: i32, y: i32) -> Rgb565 {
        self.pixels[y as usize * WIDTH + x as usize]
    }

    fn put(&mut self, x: i32, y: i32, c: Rgb565) {
        self.pixels[y as usize * WIDTH + x as usize] = c;
    }
}

impl OriginDimensions for Framebuffer {
    fn size(&self) -> Size {
        Size::new(WIDTH as u32, HEIGHT as u32)
    }
}

fn save_png(fb: &Framebuffer, name: &str) {
    let scaled_w = WIDTH as u32 * SCALE;
    let scaled_h = HEIGHT as u32 * SCALE;
    let mut img = RgbImage::new(scaled_w, scaled_h);

    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let c = fb.pixels[y * WIDTH + x];
            let raw = embedded_graphics::pixelcolor::raw::RawU16::from(c).into_inner();
            let r5 = ((raw >> 11) & 0x1F) as u8;
            let g6 = ((raw >> 5) & 0x3F) as u8;
            let b5 = (raw & 0x1F) as u8;
            let r8 = (r5 << 3) | (r5 >> 2);
            let g8 = (g6 << 2) | (g6 >> 4);
            let b8 = (b5 << 3) | (b5 >> 2);

            for sy in 0..SCALE {
                for sx in 0..SCALE {
                    img.put_pixel(
                        x as u32 * SCALE + sx,
                        y as u32 * SCALE + sy,
                        image::Rgb([r8, g8, b8]),
                    );
                }
            }
        }
    }

    let docs_dir = docs_dir();
    std::fs::create_dir_all(&docs_dir).unwrap();
    let path = docs_dir.join(name);
    img.save(&path).unwrap();
    eprintln!("Saved: {}", path.display());
}

fn docs_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("docs")
}

fn rx_state() -> RadioState {
    RadioState {
        band: 3,
        mode: Mode::Rx,
        transmit_mode: TransmitMode::Usb,
        agc_mode: IfGainMode::AgcFast,
        rf_gain_mode: RfGainMode::Preamp,
        preselector: PreselectorMode::Pre2,
        nb_active: true,
        clarifier_mode: 1,
        clarifier_raw: 120,
        filter_bw_hz: 2700,
        rf_power_centipercent: 10000,
        frequency: 7_100_000,
        rssi_dbm: -73,
        forward_power_mw: 0,
        vswr_x100: 100,
        volume_raw: 60,
        squelch_raw: 20,
        microphone_raw: 300,
        power_enc_mic: false,
        cursor_index: CursorField::Band as u8,
        cursor_editing: false,
        knobs: Default::default(),
    }
}

#[test]
fn test_main_screen_rx() {
    let mut fb = Framebuffer::new();
    let state = rx_state();
    MainScreen::render(&mut fb, &Palette::DARK, &state, 0);
    save_png(&fb, "screen-main.png");

    let mut fb = Framebuffer::new();
    MainScreen::render(&mut fb, &Palette::LIGHT, &state, 0);
    save_png(&fb, "screen-main-light.png");
}

#[test]
fn test_main_screen_tx() {
    let mut fb = Framebuffer::new();
    let state = RadioState {
        band: 5,
        mode: Mode::Tx,
        transmit_mode: TransmitMode::Cw,
        agc_mode: IfGainMode::AgcSlow,
        rf_gain_mode: RfGainMode::Normal,
        preselector: PreselectorMode::Pre1,
        nb_active: false,
        clarifier_mode: 0,
        clarifier_raw: 0,
        filter_bw_hz: 500,
        rf_power_centipercent: 7000,
        frequency: 14_060_000,
        rssi_dbm: -53,
        forward_power_mw: 5000,
        vswr_x100: 150,
        volume_raw: 50,
        squelch_raw: 0,
        microphone_raw: 300,
        power_enc_mic: false,
        cursor_index: 0,
        cursor_editing: false,
        knobs: Default::default(),
    };
    MainScreen::render(&mut fb, &Palette::DARK, &state, 2);
    save_png(&fb, "screen-main-tx.png");
}

#[test]
fn test_meter_screen() {
    let mut fb = Framebuffer::new();
    let state = RadioState {
        band: 3,
        mode: Mode::Rx,
        transmit_mode: TransmitMode::Usb,
        agc_mode: IfGainMode::AgcFast,
        rf_gain_mode: RfGainMode::Preamp,
        preselector: PreselectorMode::Pre2,
        nb_active: false,
        clarifier_mode: 0,
        clarifier_raw: 0,
        filter_bw_hz: 2700,
        rf_power_centipercent: 10000,
        frequency: 7_100_000,
        rssi_dbm: -85,
        forward_power_mw: 15000,
        vswr_x100: 150,
        volume_raw: 50,
        squelch_raw: 0,
        microphone_raw: 300,
        power_enc_mic: false,
        cursor_index: 0,
        cursor_editing: false,
        knobs: Default::default(),
    };
    MeterScreen::render(&mut fb, &Palette::DARK, &state, -78);
    save_png(&fb, "screen-meter.png");

    let mut fb = Framebuffer::new();
    MeterScreen::render(&mut fb, &Palette::LIGHT, &state, -78);
    save_png(&fb, "screen-meter-light.png");

    let mut fb = Framebuffer::new();
    let tx = RadioState {
        mode: Mode::Tx,
        forward_power_mw: 45_000,
        vswr_x100: 130,
        rf_power_centipercent: 5000,
        power_enc_mic: true,
        clarifier_mode: 2,
        clarifier_raw: 380,
        ..state
    };
    MeterScreen::render(&mut fb, &Palette::DARK, &tx, -78);
    save_png(&fb, "screen-meter-tx.png");
}

#[test]
fn test_spectrum_screen() {
    let _lock = spectrum_lock();
    let buf = spectrum_buffer();
    let shots = [
        (WfPalette::Spectral, &Palette::DARK, "screen-spectrum.png"),
        (WfPalette::Spectral, &Palette::LIGHT, "screen-spectrum-light.png"),
        (WfPalette::Ice, &Palette::DARK, "screen-spectrum-ice.png"),
        (WfPalette::Ember, &Palette::DARK, "screen-spectrum-ember.png"),
        (WfPalette::Phosphor, &Palette::DARK, "screen-spectrum-phosphor.png"),
        (WfPalette::Ice, &Palette::LIGHT, "screen-spectrum-ice-light.png"),
        (WfPalette::Ember, &Palette::LIGHT, "screen-spectrum-ember-light.png"),
        (WfPalette::Phosphor, &Palette::LIGHT, "screen-spectrum-phosphor-light.png"),
    ];
    for (wf, palette, name) in shots {
        WfPalette::set(wf);
        let mut fb = Framebuffer::new();
        spectrum_screen::render(&mut fb, palette, &buf, false);
        overlay_legends(&mut fb, palette, &spectrum_state());
        save_png(&fb, name);
    }
    WfPalette::set(WfPalette::Spectral);
}

/// The tuned station is LSB at 7.100 MHz with the DSP filter on, so the
/// scope shows passband, cursor and trail over a live signal.
fn spectrum_state() -> RadioState {
    RadioState {
        transmit_mode: TransmitMode::Lsb,
        rssi_dbm: -57,
        knobs: KnobState { dsp_filter: true, ..Default::default() },
        ..rx_state()
    }
}

fn spectrum_marks() -> ScopeMarks {
    ScopeMarks::of(&spectrum_state(), band40m::CENTER_HZ, band40m::SPAN_HZ)
}

fn spectrum_buffer() -> WaterfallDisplayBuffer {
    band40m::buffer(&band40m::Band::new(), spectrum_marks())
}

/// The waterfall palette is a global setting: tests that render the
/// spectrum or step the setting take this lock.
fn spectrum_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn overlay_legends(fb: &mut Framebuffer, p: &Palette, state: &RadioState) {
    let mut legends = LegendPatch::new();
    legends.render(p, state);
    let a = LegendPatch::AREA;
    for y in a.y0..a.y1 {
        for x in a.x0..a.x1 {
            fb.put(x, y, legends.pixel(x, y));
        }
    }
}

struct PartialRedraw;

impl PartialRedraw {
    fn assert_same(what: &str, partial: &Framebuffer, full: &Framebuffer) {
        let diff = partial
            .pixels
            .iter()
            .zip(full.pixels.iter())
            .enumerate()
            .find(|(_, (a, b))| a != b);
        if let Some((i, _)) = diff {
            panic!("{what}: partial redraw differs from full render at ({}, {})", i % WIDTH, i / WIDTH);
        }
    }

    fn main(what: &str, a: RadioState, b: RadioState) {
        for p in [&Palette::DARK, &Palette::LIGHT] {
            let mut partial = Framebuffer::new();
            MainScreen::render(&mut partial, p, &a, 0);
            let regions = MainScreen::dirty(Some((&a, 0)), &b, 0);
            MainScreen::render_regions(&mut partial, p, &b, 0, &regions);
            let mut full = Framebuffer::new();
            MainScreen::render(&mut full, p, &b, 0);
            Self::assert_same(what, &partial, &full);
        }
    }

    fn meter(what: &str, a: (RadioState, i8), b: (RadioState, i8)) {
        for p in [&Palette::DARK, &Palette::LIGHT] {
            let mut partial = Framebuffer::new();
            MeterScreen::render(&mut partial, p, &a.0, a.1);
            let regions = MeterScreen::dirty(Some((&a.0, a.1)), &b.0, b.1);
            MeterScreen::render_regions(&mut partial, p, &b.0, b.1, &regions);
            let mut full = Framebuffer::new();
            MeterScreen::render(&mut full, p, &b.0, b.1);
            Self::assert_same(what, &partial, &full);
        }
    }
}

#[test]
fn test_partial_redraw_matches_full_render() {
    let rx = rx_state();
    PartialRedraw::main("tune 1 digit", rx, RadioState { frequency: 7_100_010, ..rx });
    PartialRedraw::main("tune across MHz", rx, RadioState { frequency: 10_000_000, ..rx });
    PartialRedraw::main("cursor move", rx, RadioState { cursor_index: 3, ..rx });
    PartialRedraw::main("edit", rx, RadioState { cursor_editing: true, agc_mode: IfGainMode::AgcSlow, ..rx });
    PartialRedraw::main("tx + nb off", rx, RadioState { mode: Mode::Tx, nb_active: false, clarifier_mode: 0, ..rx });
    let all = RadioState {
        frequency: 29_999_990,
        band: 0,
        cursor_index: CursorField::Preselector as u8,
        cursor_editing: true,
        preselector: PreselectorMode::Off,
        clarifier_raw: 990,
        ..rx
    };
    PartialRedraw::main("everything", rx, all);

    PartialRedraw::meter("needle up", (rx, -73), (RadioState { rssi_dbm: -40, ..rx }, -40));
    PartialRedraw::meter("needle down, peak holds", (rx, -40), (RadioState { rssi_dbm: -100, ..rx }, -45));
    PartialRedraw::meter("legend alt", (rx, -73), (RadioState { power_enc_mic: true, cursor_index: 7, ..rx }, -73));
    let alt = KnobState { squelch_alt: true, if_gain_raw: 600, muted: true, ..rx.knobs };
    PartialRedraw::meter(
        "cursor onto MIC alt, IF alt, mute",
        (rx, -73),
        (RadioState { power_enc_mic: true, cursor_index: CursorField::Power as u8, knobs: alt, ..rx }, -73),
    );
    PartialRedraw::meter(
        "edit on alt, RIT on",
        (RadioState { power_enc_mic: true, cursor_index: CursorField::Power as u8, ..rx }, -73),
        (RadioState { power_enc_mic: true, cursor_index: CursorField::Power as u8, cursor_editing: true, clarifier_mode: 2, ..rx }, -73),
    );
    for i in 0..CursorField::COUNT {
        let a = RadioState { cursor_index: i, ..rx };
        let b = RadioState { cursor_index: (i + 1).min(CursorField::COUNT - 1), ..rx };
        PartialRedraw::main("cursor walk", a, b);
        PartialRedraw::meter("cursor walk", (a, -73), (b, -73));
    }
    let knobs = KnobState { nr: true, vfo_lock: true, vfo_coarse: true, nb_level_raw: 430, ..rx.knobs };
    PartialRedraw::main("NR, LOCK, coarse step, NB level", rx, RadioState { knobs, ..rx });
    PartialRedraw::main("back to fine step", RadioState { knobs, ..rx }, rx);
    let tx = RadioState { mode: Mode::Tx, forward_power_mw: 20_000, vswr_x100: 120, ..rx };
    PartialRedraw::meter("rx to tx", (rx, -73), (tx, -73));
    PartialRedraw::meter(
        "tx bars",
        (tx, -73),
        (RadioState { forward_power_mw: 55_000, vswr_x100: 250, rf_power_centipercent: 3000, ..tx }, -73),
    );
}

#[test]
fn test_menu_screen() {
    let mut fb = Framebuffer::new();
    let mut state = MenuState::new();
    state.active = true;
    state.cursor = 0;
    let screen = build_screen(&state, 0);
    menu_screen::render(&mut fb, &Palette::DARK, &screen);
    save_png(&fb, "screen-menu.png");
}

#[test]
fn test_menu_error_log_entry() {
    let mut fb = Framebuffer::new();
    let mut state = MenuState::new();
    state.active = true;
    state.cursor = 2;
    let screen = build_screen(&state, 3);
    menu_screen::render(&mut fb, &Palette::DARK, &screen);
    save_png(&fb, "screen-menu-error-entry.png");
}

#[test]
fn test_error_log_screen() {
    let mut fb = Framebuffer::new();
    let mut state = MenuState::new();
    state.active = true;
    state.in_error_log = true;
    state.cursor = 0;

    use druzhba_common::log::{LogRecord, Severity, Source};
    let entries = [
        LogRecord::new(Severity::Error, Source::Main, "Mixer", 12, "CRC mismatch"),
        LogRecord::new(Severity::Warn, Source::Front, "SPI", 3, "CRC error"),
        LogRecord::new(Severity::Bsod, Source::Main, "Power", 90, "PowerInitFailed"),
    ];

    let screen = build_error_log_screen(&state, &entries);
    menu_screen::render(&mut fb, &Palette::DARK, &screen);
    save_png(&fb, "screen-error-log.png");
}

#[test]
fn test_menu_power_submenu() {
    let mut fb = Framebuffer::new();
    let power_data = PowerMenuData {
        pd_voltage_mv: 5000,
        pd_current_ma: 3000,
        pd_power_mw: 15000,
        vbus_voltage_mv: 12000,
        vbus_current_ma: 1200,
        vbus_power_mw: 14400,
        pa_voltage_mv: 12000,
        pa_current_ma: 500,
        pa_power_mw: 6000,
        rail_3v3_voltage_mv: 3300,
        rail_3v3_current_ma: 100,
        rail_3v3_power_mw: 330,
    };
    let mut state = MenuState::new();
    state.active = true;
    let _ = state.path.push(1);
    state.cursor = 0;
    let screen = build_power_screen(&state, power_data);
    menu_screen::render(&mut fb, &Palette::DARK, &screen);
    save_png(&fb, "screen-menu-power.png");
}

#[test]
fn test_fatal_screen() {
    let mut fb = Framebuffer::new();
    let panic_file = [0u8; 64];
    let cmd = CrashInfoCommand {
        reset_reason: 1,
        pc: 0x0801_2A4C,
        lr: 0x0801_2A10,
        panic_line: 0,
        panic_file,
        uptime_secs: 942,
    };
    let error = FatalError::Crash(cmd);
    error_screen::render_fatal(&mut fb, &error);
    save_png(&fb, "screen-fatal.png");
}

const PRESELECTOR_SHOTS: [(PreselectorMode, &str); 3] = [
    (PreselectorMode::Pre1, "screen-main-pre1.png"),
    (PreselectorMode::Pre2, "screen-main-pre2.png"),
    (PreselectorMode::Off, "screen-main-nopre.png"),
];

#[test]
fn test_main_screen_preselector() {
    for (mode, name) in PRESELECTOR_SHOTS {
        let mut fb = Framebuffer::new();
        let state = RadioState {
            preselector: mode,
            ..rx_state()
        };
        MainScreen::render(&mut fb, &Palette::DARK, &state, 0);
        save_png(&fb, name);
    }
}

#[test]
fn test_main_screen_preselector_cursor() {
    let mut fb = Framebuffer::new();
    let state = RadioState {
        cursor_index: CursorField::Preselector as u8,
        cursor_editing: false,
        ..rx_state()
    };
    MainScreen::render(&mut fb, &Palette::DARK, &state, 0);
    save_png(&fb, "screen-main-pre-browse.png");

    let mut fb = Framebuffer::new();
    let state = RadioState {
        cursor_index: 4,
        cursor_editing: true,
        preselector: PreselectorMode::Off,
        ..rx_state()
    };
    MainScreen::render(&mut fb, &Palette::DARK, &state, 0);
    save_png(&fb, "screen-main-pre-edit.png");
}

#[test]
fn test_all_screenshots_in_readme() {
    let src_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("screenshots.rs");
    let src = std::fs::read_to_string(&src_path).unwrap();
    let readme_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("README.md");
    let readme = std::fs::read_to_string(&readme_path).unwrap();

    let mut missing = Vec::new();
    for line in src.lines() {
        if let Some(start) = line.find("save_png(") {
            let rest = &line[start..];
            if let Some(q1) = rest.find('"') {
                if let Some(q2) = rest[q1 + 1..].find('"') {
                    let filename = &rest[q1 + 1..q1 + 1 + q2];
                    let reference = format!("docs/{}", filename);
                    if !readme.contains(&reference) {
                        missing.push(filename.to_string());
                    }
                }
            }
        }
    }

    assert!(
        missing.is_empty(),
        "Screenshots not referenced in README.md: {:?}",
        missing
    );
}

fn fw_case(name: &str, target: FwUiTarget, phase: FwUiPhase, offset: u32, size: u32, error: Option<FwUiError>) {
    let mut fb = Framebuffer::new();
    let state = FwUiState { target, phase, offset, size, error };
    FwScreen::render(&mut fb, &state);
    save_png(&fb, name);
}

#[test]
fn test_fw_screens() {
    let main = FwUiTarget::Main;
    let front = FwUiTarget::Front;
    fw_case("screen-fw-main-0.png", main, FwUiPhase::Write, 0, 262144, None);
    fw_case("screen-fw-main-42.png", main, FwUiPhase::Write, 110200, 262144, None);
    fw_case("screen-fw-main-100.png", main, FwUiPhase::Write, 262144, 262144, None);
    fw_case("screen-fw-front-erase.png", front, FwUiPhase::Erase, 0, 131072, None);
    fw_case("screen-fw-front-write.png", front, FwUiPhase::Write, 65536, 131072, None);
    fw_case("screen-fw-front-verify.png", front, FwUiPhase::Verify, 131072, 131072, None);
    fw_case("screen-fw-staged-ok.png", front, FwUiPhase::StagedOk, 131072, 131072, None);
    fw_case("screen-fw-ok.png", main, FwUiPhase::Ok, 262144, 262144, None);
    fw_case("screen-fw-fail-badoffset.png", front, FwUiPhase::Fail, 4096, 131072, Some(FwUiError::BadOffset));
    fw_case("screen-fw-fail-crc.png", main, FwUiPhase::Fail, 262144, 262144, Some(FwUiError::CrcMismatch));
    fw_case("screen-fw-rebooting.png", front, FwUiPhase::Rebooting, 131072, 131072, None);
}

/// Every cursor stop, in the order the three displays sit (SPECTRUM, MAIN, METER).
fn panel_stops(s: &RadioState) -> Vec<(u8, Rect, &'static str)> {
    let mut out = Vec::new();
    for (l, r) in LegendPatch::cursor_stops(s) {
        let i = out.len() as u8;
        let _ = l;
        out.push((i, r, "spectrum"));
    }
    for (c, r) in MainScreen::cursor_stops(s) {
        out.push((c.expect("every MAIN key is a cursor stop"), r, "main"));
    }
    for (_, r) in MeterScreen::cursor_stops(s) {
        let i = out.len() as u8;
        out.push((i, r, "meter"));
    }
    out
}

fn legend_states(s: &RadioState) -> Vec<(Legend, Rect)> {
    let mut v: Vec<(Legend, Rect)> = LegendPatch::cursor_stops(s).into_iter().collect();
    v.extend(MeterScreen::cursor_stops(s));
    v
}

#[test]
fn test_cursor_walks_every_element_left_to_right() {
    let rx = rx_state();
    let stops = panel_stops(&rx);
    assert_eq!(stops.len(), CursorField::COUNT as usize);
    for (n, (i, _, screen)) in stops.iter().enumerate() {
        assert_eq!(*i as usize, n, "{screen}: stop {n} has cursor index {i}");
    }
    let main: Vec<_> = stops.iter().filter(|s| s.2 == "main").collect();
    for w in main.windows(2) {
        let (a, b) = (w[0].1, w[1].1);
        assert!(b.y0 > a.y0 || (b.y0 == a.y0 && b.x0 > a.x0), "MAIN keys out of reading order");
    }
    for i in 0..CursorField::COUNT {
        let s = RadioState { cursor_index: i, ..rx };
        let shown = MainScreen::cursor_stops(&s)
            .iter()
            .filter(|(c, _)| *c == Some(i))
            .count()
            + legend_states(&s).iter().filter(|(l, _)| l.state == KeyState::Browse).count();
        assert_eq!(shown, 1, "cursor index {i} must highlight exactly one element");
    }
    let alt = RadioState {
        power_enc_mic: true,
        knobs: KnobState { squelch_alt: true, shift_alt: true, ..rx.knobs },
        ..rx
    };
    for i in [CursorField::Shift, CursorField::Power, CursorField::Squelch] {
        let s = RadioState { cursor_index: i as u8, ..alt };
        let on: Vec<_> = legend_states(&s).into_iter().filter(|(l, _)| l.state == KeyState::Browse).collect();
        assert_eq!(on.len(), 1);
        assert!(on[0].0.alt, "{i:?}: the alternate legend keeps the cursor");
    }
}

fn contrast(a: Rgb, b: Rgb) -> f32 {
    let lum = |c: Rgb| {
        let ch = |v: f32| {
            let v = v / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn test_legend_layout_safe_band_overlap_and_contrast() {
    let rx = rx_state();
    let widest = RadioState {
        rf_power_centipercent: 10000,
        clarifier_mode: 2,
        clarifier_raw: 0,
        squelch_raw: 1000,
        volume_raw: 1000,
        filter_bw_hz: 6000,
        knobs: KnobState { dsp_shift: -996, muted: true, ..rx.knobs },
        ..rx
    };
    for s in [rx, widest] {
        for group in [
            LegendPatch::cursor_stops(&s).to_vec(),
            MeterScreen::cursor_stops(&s).to_vec(),
        ] {
            for (k, (l, r)) in group.iter().enumerate() {
                assert!(r.y0 >= SAFE_TOP && r.y1 <= SAFE_BOTTOM, "{}: tab {r:?} leaves the safe band", l.caption);
                let ring = r.grow(CURSOR_PAD);
                assert!(ring.x0 >= 0 && ring.x1 <= 240, "{}: cursor ring off screen", l.caption);
                for (m, o) in group.iter().skip(k + 1) {
                    assert!(r.grow(1).intersect(o.grow(1)).is_none(), "{} overlaps {}", l.caption, m.caption);
                }
                let text = Rect::new(r.x0 + LEGEND_ICON_W, r.y0, r.x1 - 2, r.y1);
                let w = RunWidths::total(&[Run::caption(l.caption, Rgb::hex(0)), Run::value(&l.value, Rgb::hex(0))]);
                assert!(w <= text.w(), "{} {}: {w} px does not fit {} px", l.caption, l.value, text.w());
            }
        }
        for (_, r) in MainScreen::cursor_stops(&s) {
            assert!(r.y0 >= SAFE_TOP && r.grow(CURSOR_PAD).y1 <= SAFE_BOTTOM);
        }
    }
    for row in 0..MenuView::ROWS {
        let r = MenuView::row_rect(row);
        assert!(r.y0 >= SAFE_TOP && r.grow(CURSOR_PAD).y1 <= SAFE_BOTTOM, "menu row {row}");
    }
    assert!(MenuView::TITLE.y0 >= SAFE_TOP);

    for p in [&Palette::DARK, &Palette::LIGHT] {
        for state in [KeyState::Idle, KeyState::Browse, KeyState::Edit] {
            for alt in [false, true] {
                let (bg, cap, val) = Kit::<Framebuffer>::legend_colors(p, state, alt);
                assert!(contrast(val, bg) >= 4.5, "value contrast {state:?} alt={alt}: {}", contrast(val, bg));
                assert!(contrast(cap, bg) >= 3.0, "caption contrast {state:?} alt={alt}: {}", contrast(cap, bg));
            }
        }
        for bg in [p.bg_top, p.bg_bot] {
            assert!(contrast(p.browse, bg) >= 3.0, "cursor ring vs background: {}", contrast(p.browse, bg));
        }
        assert!(contrast(p.alt, p.well_bot) >= 1.5, "alternate fill must stand out from an idle tab");
        assert!(contrast(p.alt, p.edit) >= 1.2, "alternate and edit fills must differ");
    }
}

/// Screens repaint in full on a theme switch or when the menu closes; the full
/// render must cover every pixel, so nothing of the previous frame survives.
#[test]
fn test_full_repaint_after_theme_switch_and_menu() {
    let rx = rx_state();
    let menu = {
        let mut st = MenuState::new();
        st.active = true;
        build_screen(&st, 0)
    };
    for (old, new) in [(&Palette::DARK, &Palette::LIGHT), (&Palette::LIGHT, &Palette::DARK)] {
        let mut fb = Framebuffer::new();
        MainScreen::render(&mut fb, old, &rx, 0);
        MainScreen::render(&mut fb, new, &rx, 0);
        let mut fresh = Framebuffer::new();
        MainScreen::render(&mut fresh, new, &rx, 0);
        PartialRedraw::assert_same("main theme switch", &fb, &fresh);

        let mut fb = Framebuffer::new();
        MeterScreen::render(&mut fb, old, &rx, -73);
        MeterScreen::render(&mut fb, new, &rx, -73);
        let mut fresh = Framebuffer::new();
        MeterScreen::render(&mut fresh, new, &rx, -73);
        PartialRedraw::assert_same("meter theme switch", &fb, &fresh);

        let mut a = LegendPatch::new();
        a.render(old, &rx);
        a.render(new, &rx);
        let mut b = LegendPatch::new();
        b.render(new, &rx);
        assert!(a.bytes() == b.bytes(), "spectrum legend theme switch");

        let mut fb = Framebuffer::new();
        MainScreen::render(&mut fb, old, &rx, 0);
        menu_screen::render(&mut fb, new, &menu);
        let mut fresh = Framebuffer::new();
        menu_screen::render(&mut fresh, new, &menu);
        PartialRedraw::assert_same("menu over main", &fb, &fresh);

        MainScreen::render(&mut fb, new, &rx, 0);
        let mut fresh = Framebuffer::new();
        MainScreen::render(&mut fresh, new, &rx, 0);
        PartialRedraw::assert_same("main after menu", &fb, &fresh);
    }
    assert!(MainScreen::dirty(Some((&rx, 0)), &rx, 0).is_empty(), "a theme switch needs a forced full repaint");
}

#[test]
fn test_theme_setting_switches_palette() {
    use druzhba_front_panel_controller::state::menu_model::{current_items, MenuItemKind, SettingKind};
    let _lock = spectrum_lock();
    let mut st = MenuState::new();
    st.active = true;
    let _ = st.path.push(0);
    let item = &current_items(&st.path)[0];
    assert_eq!(item.label, "Theme");
    let MenuItemKind::Setting(setting) = item.kind else { panic!("Theme is a setting") };
    assert!(setting == SettingKind::Theme);
    Theme::set(Theme::Dark);
    assert_eq!(build_screen(&st, 0).items[0].value.as_str(), "Dark");
    assert!(setting.step());
    assert_eq!(Theme::current(), Theme::Light);
    assert_eq!(*Palette::active(), Palette::LIGHT);
    let screen = build_screen(&st, 0);
    assert_eq!(screen.items[0].value.as_str(), "Light");
    let mut fb = Framebuffer::new();
    menu_screen::render(&mut fb, Palette::active(), &screen);
    save_png(&fb, "screen-menu-display-light.png");
    assert!(setting.step());
    assert_eq!(Theme::current(), Theme::Dark);
}

#[test]
fn test_menu_tree_is_uniform() {
    use druzhba_front_panel_controller::state::menu_model::ROOT_ITEMS;
    let _lock = spectrum_lock();
    let st = MenuState { active: true, ..MenuState::new() };
    let root = build_screen(&st, 4);
    let labels: Vec<_> = root.items.iter().map(|i| i.label).collect();
    assert_eq!(labels, ["Display", "Power", "Errors", "About"]);
    assert!(root.items.iter().all(|i| i.is_submenu), "root holds groups only");
    assert_eq!(root.items[2].value.as_str(), "4");
    assert_eq!(ROOT_ITEMS.len(), labels.len());
    let mut fb = Framebuffer::new();
    let mut st = MenuState::new();
    st.active = true;
    let _ = st.path.push(0);
    menu_screen::render(&mut fb, &Palette::DARK, &build_screen(&st, 0));
    save_png(&fb, "screen-menu-display.png");
}

fn put_raw_row(fb: &mut Framebuffer, y: u16, row: &[u16; WIDTH]) {
    for (x, px) in row.iter().enumerate() {
        fb.put(x as i32, y as i32, Rgb565::from(RawU16::new(*px)));
    }
}

/// What the panel shows after the partial path: header and scope as drawn,
/// the waterfall unrolled from the frame-buffer ring through its spans.
fn unroll(fb: &Framebuffer, ring: &WaterfallRing) -> Framebuffer {
    let mut shown = Framebuffer::new();
    let wf_y = SpectrumLayout::WATERFALL_Y as usize;
    shown.pixels[..wf_y * WIDTH].copy_from_slice(&fb.pixels[..wf_y * WIDTH]);
    for (screen_y, fb_y, rows) in ring.spans() {
        for r in 0..rows as usize {
            let (s, f) = ((screen_y as usize + r) * WIDTH, (fb_y as usize + r) * WIDTH);
            shown.pixels[s..s + WIDTH].copy_from_slice(&fb.pixels[f..f + WIDTH]);
        }
    }
    shown
}

/// The 60 FPS path writes each new waterfall line into the frame-buffer ring
/// and repaints header and scope; unrolled, that must equal a fresh full
/// render: newest line on top, trails where the passband was, wrap-around
/// included, and a retune half way through.
#[test]
fn test_spectrum_ring_matches_full_render() {
    let _lock = spectrum_lock();
    let band = band40m::Band::new();
    let retuned = RadioState { frequency: band40m::CENTER_HZ + 6_000, ..spectrum_state() };
    for p in [&Palette::DARK, &Palette::LIGHT] {
        let lut = WaterfallLut::for_palette(p);
        let mut buf = band40m::buffer(&band40m::Band { rows: band.rows[..30].to_vec() }, spectrum_marks());
        let mut fb = Framebuffer::new();
        spectrum_screen::render(&mut fb, p, &buf, false);
        let mut ring = WaterfallRing::new();
        let mut row = [0u16; WIDTH];
        for (n, line) in band.rows[30..].iter().enumerate() {
            if n == 50 {
                buf.set_marks(ScopeMarks::of(&retuned, band40m::CENTER_HZ, band40m::SPAN_HZ));
            }
            buf.push(&band40m::line(line));
            buf.fill_newest_waterfall_row(p, &lut, &mut row);
            let y = ring.advance();
            put_raw_row(&mut fb, y, &row);
            if n % 7 == 0 {
                SpectrumPaint::spectrum_band(&mut fb, p, &buf, &lut);
            }
        }
        SpectrumPaint::status_band(&mut fb, p, &buf, false);
        SpectrumPaint::spectrum_band(&mut fb, p, &buf, &lut);
        let mut full = Framebuffer::new();
        spectrum_screen::render(&mut full, p, &buf, false);
        PartialRedraw::assert_same("spectrum ring", &unroll(&fb, &ring), &full);
    }
}

/// Theme and palette switches re-bake the colour table exactly once and a
/// full repaint after the switch leaves nothing of the old colours.
#[test]
fn test_spectrum_theme_and_palette_switch() {
    let _lock = spectrum_lock();
    let buf = spectrum_buffer();
    WfPalette::set(WfPalette::Spectral);
    let mut lut = WaterfallLut::new();
    assert!(lut.sync(&Palette::DARK), "first bake");
    assert!(!lut.sync(&Palette::DARK), "nothing changed");
    assert!(lut.sync(&Palette::LIGHT), "theme switch");
    WfPalette::set(WfPalette::Ember);
    assert!(lut.sync(&Palette::LIGHT), "palette switch");
    assert!(!lut.sync(&Palette::LIGHT));

    let mut renders = Vec::new();
    for (wf, p) in [
        (WfPalette::Spectral, &Palette::DARK),
        (WfPalette::Ember, &Palette::LIGHT),
        (WfPalette::Ice, &Palette::DARK),
    ] {
        let mut switched = Framebuffer::new();
        spectrum_screen::render(&mut switched, &Palette::DARK, &buf, false);
        WfPalette::set(wf);
        spectrum_screen::render(&mut switched, p, &buf, false);
        let mut fresh = Framebuffer::new();
        spectrum_screen::render(&mut fresh, p, &buf, false);
        PartialRedraw::assert_same("spectrum switch", &switched, &fresh);
        renders.push(fresh);
    }
    let wf = SpectrumLayout::WATERFALL_Y as usize * WIDTH;
    assert!(renders[0].pixels[wf..] != renders[2].pixels[wf..], "palettes must differ");
    WfPalette::set(WfPalette::Spectral);
}

#[test]
fn test_waterfall_palette_setting_cycles() {
    use druzhba_front_panel_controller::state::menu_model::{current_items, MenuItemKind, SettingKind};
    let _lock = spectrum_lock();
    let mut st = MenuState::new();
    st.active = true;
    let _ = st.path.push(0);
    let item = &current_items(&st.path)[1];
    assert_eq!(item.label, "Waterfall");
    let MenuItemKind::Setting(setting) = item.kind else { panic!("Waterfall is a setting") };
    assert!(setting == SettingKind::WaterfallPalette);
    WfPalette::set(WfPalette::Spectral);
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push(build_screen(&st, 0).items[1].value.as_str().to_string());
        assert!(setting.step(), "a palette change repaints");
    }
    assert_eq!(seen, ["Spectral", "Ice", "Ember", "Phosphor"]);
    assert_eq!(WfPalette::current(), WfPalette::Spectral, "wraps around");
}

/// The auto floor follows the band noise, ignores the signals on it, and
/// rides through a two-line static crash instead of jumping with it.
#[test]
fn test_auto_floor_tracks_noise_not_signals() {
    let band = band40m::Band::new();
    let mut floor = None;
    for (t, row) in band.rows.iter().enumerate() {
        AutoFloor::track(&mut floor, row);
        let f = floor.unwrap();
        let noise = AutoFloor::percentile(row).unwrap() as f32;
        assert!(f < -100.0, "row {t}: signals pulled the floor up to {f}");
        if t == 41 || t == 42 {
            assert!(noise - f > 5.0, "row {t}: the floor jumped with the crash");
        } else if t >= 16 && !(43..60).contains(&t) {
            assert!((f - noise).abs() < 3.0, "row {t}: floor {f}, noise {noise}");
        }
    }
}

/// A retune that only moves the marks repaints the columns they cover; the
/// scope must then equal a full render, and a small move must stay narrow.
#[test]
fn test_scope_damage_matches_full_render() {
    let _lock = spectrum_lock();
    let mark = |c: f32, p0: f32, p1: f32| ScopeMarks { cursor: Some(c), pass: Some((p0, p1)) };
    let moves = [
        mark(120.0, 96.0, 118.4),
        mark(120.4, 96.4, 118.8),
        mark(122.0, 98.0, 120.4),
        mark(122.0, 98.0, 131.0),
        mark(122.0, 110.0, 131.0),
        mark(40.0, 16.0, 38.4),
        ScopeMarks { cursor: Some(1.2), pass: None },
        ScopeMarks { cursor: None, pass: Some((200.0, 239.6)) },
        ScopeMarks::default(),
        mark(238.7, 214.0, 236.5),
        mark(120.0, 96.0, 118.4),
    ];
    for p in [&Palette::DARK, &Palette::LIGHT] {
        let lut = WaterfallLut::for_palette(p);
        let mut buf = spectrum_buffer();
        buf.set_marks(mark(118.0, 94.0, 116.4));
        let mut fb = Framebuffer::new();
        SpectrumPaint::spectrum_band(&mut fb, p, &buf, &lut);
        for (n, m) in moves.iter().enumerate() {
            let was = buf.marks();
            buf.set_marks(*m);
            let damage = ScopeDamage::between(was, *m);
            SpectrumPaint::scope_damage(&mut fb, p, &buf, &lut, &damage);
            let mut full = Framebuffer::new();
            SpectrumPaint::spectrum_band(&mut full, p, &buf, &lut);
            assert!(fb.pixels == full.pixels, "move {n} ({m:?}) damage {:?}: partial != full", damage.spans());
        }
    }
    let nudge = ScopeDamage::between(mark(120.0, 96.0, 118.4), mark(120.4, 96.4, 118.8));
    assert!(nudge.columns() <= 30, "a 10 Hz step repaints {} columns", nudge.columns());
    assert_eq!(ScopeDamage::between(mark(1.0, 2.0, 3.0), mark(1.0, 2.0, 3.0)).columns(), 0);
}

/// Scope marks follow sideband, BW and DSP shift, and drop off screen.
#[test]
fn test_scope_marks() {
    let c = band40m::CENTER_HZ;
    let s = spectrum_state();
    let px_per_hz = 240.0 / band40m::SPAN_HZ as f32;
    let m = ScopeMarks::of(&s, c, band40m::SPAN_HZ);
    assert_eq!(m.cursor, Some(120.0));
    let (lo, hi) = m.pass.unwrap();
    assert!((lo - (120.0 - 2700.0 * px_per_hz)).abs() < 0.01 && (hi - (120.0 - 300.0 * px_per_hz)).abs() < 0.01);
    let usb = ScopeMarks::of(&RadioState { transmit_mode: TransmitMode::Usb, ..s }, c, band40m::SPAN_HZ);
    assert!(usb.pass.unwrap().0 > 120.0, "USB sits above the carrier");
    let shifted = RadioState { knobs: KnobState { dsp_shift: 500, ..s.knobs }, ..s };
    let sh = ScopeMarks::of(&shifted, c, band40m::SPAN_HZ).pass.unwrap();
    assert!(sh.1 < hi, "LSB shift moves the passband down");
    let off = RadioState { frequency: c + 80_000, ..s };
    assert_eq!(ScopeMarks::of(&off, c, band40m::SPAN_HZ), ScopeMarks::default());
}
