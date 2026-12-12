use crate::runtime_stats::TaskId;
use crate::tasks::frame_pace::FramePacer;
use crate::tasks::fw_ui::{FwUiPresenter, FwUiStep};
use embassy_executor::SendSpawner;
use embassy_time::{Duration, Instant, Timer};

use crate::hardware::buffered_display::WIDTH;
use crate::hardware::display::displays_ready;
use crate::hardware::Displays;
use druzhba_front_panel_controller::state::frame_timing::FrameTiming;
use druzhba_front_panel_controller::state::input::{
    FwUiSignal, RadioState, RadioStateSignal, SweepStatus, WaterfallLineData, WaterfallLineSignal,
};
use druzhba_front_panel_controller::state::row_clock::{
    RowClockGrid, RowContent, WATERFALL_LINE_STALE_US, WATERFALL_ROWS_PER_SEC,
};
use druzhba_front_panel_controller::ui;
use druzhba_front_panel_controller::ui::spectrum_screen::{
    LegendPatch, ScopeDamage, ScopeMarks, SpectrumDirty, SpectrumLayout, SpectrumPaint, WaterfallDisplayBuffer,
    WaterfallRing,
};
use druzhba_front_panel_controller::ui::theme::Palette;
use druzhba_front_panel_controller::ui::waterfall::WaterfallLut;
use static_cell::StaticCell;

pub fn spawn_tasks(
    spawner: SendSpawner,
    displays: &'static Displays,
    waterfall_signal: &'static WaterfallLineSignal,
    radio_state_signal: &'static RadioStateSignal,
    fw_ui: &'static FwUiSignal,
    display_index: usize,
) {
    spawner.spawn(
        render_spectrum_task(displays, waterfall_signal, radio_state_signal, fw_ui, display_index)
            .unwrap(),
    );
}

struct WaterfallRowClock {
    next_us: u64,
    period_us: u64,
}

impl WaterfallRowClock {
    fn new() -> Self {
        Self {
            next_us: Instant::now().as_micros(),
            period_us: RowClockGrid::period_micros(WATERFALL_ROWS_PER_SEC),
        }
    }

    fn take_due(&mut self, max_rows: u16) -> u16 {
        let now_us = Instant::now().as_micros();
        RowClockGrid::take_due(&mut self.next_us, now_us, self.period_us, max_rows)
    }
}

#[druzhba_macros::instrumented(TaskId::RenderSpectrum)]
#[embassy_executor::task]
async fn render_spectrum_task(
    displays: &'static Displays,
    waterfall_signal: &'static WaterfallLineSignal,
    radio_state_signal: &'static RadioStateSignal,
    fw_ui: &'static FwUiSignal,
    display_index: usize,
) {
    static LEGENDS: StaticCell<LegendPatch> = StaticCell::new();
    let legends = LEGENDS.init(LegendPatch::new());
    let mut radio_rx = radio_state_signal.receiver().unwrap();
    let mut radio: Option<RadioState> = None;
    let mut painted_legends: Option<RadioState> = None;
    let mut buf = WaterfallDisplayBuffer::new();
    let slot = displays.slot(display_index);
    let mut pacer = FramePacer::new();
    let mut row_clock = WaterfallRowClock::new();
    let mut fw = FwUiPresenter::new(fw_ui);
    let mut primed = false;
    let mut last_center = 0u32;
    let mut last_span = 0u32;
    let mut last_sweep = SweepStatus::Idle;
    let mut last_real: Option<WaterfallLineData> = None;
    let mut last_arrival_us: Option<u64> = None;
    let mut row_pixels = [0u16; WIDTH];
    let mut ring = WaterfallRing::new();
    // Baked waterfall palette; a theme or palette change re-bakes it and
    // forces a full repaint.
    let mut lut = WaterfallLut::new();

    loop {
        if !displays_ready() {
            Timer::after(Duration::from_millis(50)).await;
            primed = false;
            ring.reset();
            last_real = None;
            last_arrival_us = None;
            row_clock = WaterfallRowClock::new();
            continue;
        }

        match fw.step(slot).await {
            FwUiStep::Showing => {
                primed = false;
                ring.reset();
                last_real = None;
                last_arrival_us = None;
                row_clock = WaterfallRowClock::new();
                continue;
            }
            FwUiStep::Exited | FwUiStep::Idle => {}
        }

        pacer.wait_frame_slot().await;
        if lut.sync(Palette::active()) {
            primed = false;
            ring.reset();
        }

        let now_us = Instant::now().as_micros();
        let mut newest = None;
        while let Some(data) = WaterfallTake::try_take(waterfall_signal) {
            newest = Some(data);
        }
        let new_real = newest.is_some();
        if let Some(data) = newest {
            buf.set_live(&data);
            last_real = Some(data);
            last_arrival_us = Some(now_us);
        }

        let max_rows = SpectrumLayout::WATERFALL_H;
        let rows_due = row_clock.take_due(max_rows);
        let use_real =
            RowContent::use_real(last_arrival_us, now_us, WATERFALL_LINE_STALE_US);
        let clear_live = RowContent::stale_clears_live(buf.has_live(), use_real);
        if clear_live {
            buf.clear_live();
        }

        while let Some(s) = radio_rx.try_changed() {
            radio = Some(s);
        }
        let marks_was = buf.marks();
        let marks_moved = match &radio {
            Some(s) => buf.set_marks(ScopeMarks::of(s, buf.center_freq(), buf.span_hz())),
            None => false,
        };
        let legends_dirty = match (&radio, &painted_legends) {
            (Some(now), Some(was)) => !primed || !LegendPatch::same(was, now),
            (Some(_), None) => true,
            _ => false,
        };

        let status_dirty = !primed
            || buf.center_freq() != last_center
            || buf.span_hz() != last_span
            || buf.sweep_status() != last_sweep;
        let spectrum_dirty = !primed || new_real || clear_live || marks_moved;
        // A retune that only moves the cursor or passband repaints the columns
        // they cover, not the whole scope (a full scope is about 10 ms).
        let scope_damage = (primed && marks_moved && !new_real && !clear_live)
            .then(|| ScopeDamage::between(marks_was, buf.marks()))
            .filter(|d| d.columns() <= SpectrumPartial::PARTIAL_SCOPE_MAX_COLUMNS);
        let dirty = SpectrumDirty {
            status: status_dirty,
            spectrum: spectrum_dirty,
            waterfall: rows_due > 0,
        };

        if primed && !dirty.status && !dirty.spectrum && !dirty.waterfall && !legends_dirty {
            pacer.mark_frame_done();
            continue;
        }

        let mut display = slot.lock().await;
        let render_started = Instant::now();

        for _ in 0..rows_due {
            if use_real {
                if let Some(ref line) = last_real {
                    buf.push(line);
                } else {
                    buf.push_no_data();
                }
            } else {
                buf.push_no_data();
            }
            if primed {
                SpectrumPartial::write_newest_row(
                    &mut display,
                    &buf,
                    &lut,
                    &mut row_pixels,
                    &mut ring,
                );
            }
        }

        let ok = if !primed {
            ui::spectrum_screen::render(&mut display.fb, Palette::active(), &buf, false);
            FrameTiming::record_render(
                display.index(),
                render_started.elapsed().as_micros() as u32,
            );
            display.reset_spi_wait_us();
            let present_started = Instant::now();
            let presented = display
                .present_region(0, 0, SpectrumLayout::WIDTH, SpectrumLayout::HEIGHT)
                .await;
            if presented {
                FrameTiming::record_present(
                    display.index(),
                    present_started.elapsed().as_micros() as u32,
                    display.take_spi_wait_us(),
                );
            }
            ring.reset();
            presented
        } else {
            if dirty.status {
                SpectrumPaint::status_band(&mut display.fb, Palette::active(), &buf, false);
            }
            match (dirty.spectrum, &scope_damage) {
                (true, Some(d)) => {
                    SpectrumPaint::scope_damage(&mut display.fb, Palette::active(), &buf, &lut, d)
                }
                (true, None) => {
                    SpectrumPaint::spectrum_band(&mut display.fb, Palette::active(), &buf, &lut)
                }
                (false, _) => {}
            }
            FrameTiming::record_render(
                display.index(),
                render_started.elapsed().as_micros() as u32,
            );
            SpectrumPartial::present(&mut display, &dirty, scope_damage.as_ref(), &ring).await
        };

        let ok = ok
            && match (&radio, legends_dirty) {
                (Some(state), true) => {
                    legends.render(Palette::active(), state);
                    painted_legends = Some(*state);
                    SpectrumPartial::present_legends(&mut display, legends).await
                }
                _ => true,
            };

        if ok {
            display.count_frame();
            pacer.mark_frame_done();
            primed = true;
            last_center = buf.center_freq();
            last_span = buf.span_hz();
            last_sweep = buf.sweep_status();
        } else {
            druzhba_common::log_error!(mod: "RSpect", "SPI draw failed");
            primed = false;
            painted_legends = None;
            ring.reset();
            last_real = None;
            last_arrival_us = None;
            row_clock = WaterfallRowClock::new();
        }
    }
}

struct SpectrumPartial;

impl SpectrumPartial {
    const WATERFALL_PRESENT_CHUNK_ROWS: u16 = 20;
    /// Past this a partial scope costs about as much as a full one.
    const PARTIAL_SCOPE_MAX_COLUMNS: i32 = 160;

    fn write_newest_row(
        display: &mut crate::hardware::display::Display,
        buf: &WaterfallDisplayBuffer,
        lut: &WaterfallLut,
        row_pixels: &mut [u16; WIDTH],
        ring: &mut WaterfallRing,
    ) {
        buf.fill_newest_waterfall_row(Palette::active(), lut, row_pixels);
        let y = ring.advance();
        display.fb.write_rgb565_row(y as usize, row_pixels);
    }

    async fn present_waterfall_span(
        display: &mut crate::hardware::display::Display,
        screen_y: u16,
        fb_y: u16,
        width: u16,
        rows: u16,
    ) -> bool {
        let band = LegendPatch::AREA;
        let (band_y0, band_y1) = (band.y0 as u16, band.y1 as u16);
        let (band_x0, band_x1) = (band.x0 as u16, band.x1 as u16);
        let mut done = 0u16;
        while done < rows {
            let sy = screen_y + done;
            let in_band = sy >= band_y0 && sy < band_y1;
            let edge = if in_band {
                band_y1
            } else if sy < band_y0 {
                band_y0
            } else {
                u16::MAX
            };
            let chunk = (rows - done)
                .min(Self::WATERFALL_PRESENT_CHUNK_ROWS)
                .min(edge - sy);
            let fy = fb_y + done;
            let ok = if in_band {
                display.present_fb_window(0, sy, fy, band_x0, chunk).await
                    && display
                        .present_fb_window(band_x1, sy, fy, width - band_x1, chunk)
                        .await
            } else {
                display.present_fb_window(0, sy, fy, width, chunk).await
            };
            if !ok {
                return false;
            }
            done += chunk;
        }
        true
    }

    async fn present_legends(
        display: &mut crate::hardware::display::Display,
        legends: &LegendPatch,
    ) -> bool {
        let a = LegendPatch::AREA;
        display
            .present_pixels(
                a.x0 as u16,
                a.y0 as u16,
                a.w() as u16,
                a.h() as u16,
                legends.bytes(),
            )
            .await
    }

    async fn present(
        display: &mut crate::hardware::display::Display,
        dirty: &SpectrumDirty,
        scope_damage: Option<&ScopeDamage>,
        ring: &WaterfallRing,
    ) -> bool {
        let width = SpectrumLayout::WIDTH;

        display.reset_spi_wait_us();
        let present_started = Instant::now();
        {
            let mut bands = [(0u16, 0u16, 0u16, 0u16); 5];
            let mut n = 0usize;
            if dirty.status {
                bands[n] = (0, 0, width, SpectrumLayout::STATUS_H);
                n += 1;
            }
            match (dirty.spectrum, scope_damage) {
                (true, Some(d)) => {
                    for &(x0, x1) in d.spans() {
                        bands[n] = (
                            x0 as u16,
                            SpectrumLayout::SPECTRUM_Y,
                            (x1 - x0) as u16,
                            SpectrumLayout::SPECTRUM_H,
                        );
                        n += 1;
                    }
                }
                (true, None) => {
                    bands[n] = (
                        0,
                        SpectrumLayout::SPECTRUM_Y,
                        width,
                        SpectrumLayout::SPECTRUM_H,
                    );
                    n += 1;
                }
                (false, _) => {}
            }
            if n > 0 && !display.present_regions(&bands[..n]).await {
                return false;
            }
        }
        if dirty.waterfall {
            for (screen_y, fb_y, rows) in ring.spans() {
                if rows > 0
                    && !Self::present_waterfall_span(display, screen_y, fb_y, width, rows).await
                {
                    return false;
                }
            }
        }
        FrameTiming::record_present(
            display.index(),
            present_started.elapsed().as_micros() as u32,
            display.take_spi_wait_us(),
        );
        true
    }
}

struct WaterfallTake;

impl WaterfallTake {
    fn try_take(
        signal: &'static WaterfallLineSignal,
    ) -> Option<WaterfallLineData> {
        signal.try_take()
    }
}
