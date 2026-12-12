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
    FwUiSignal, SweepStatus, WaterfallLineData, WaterfallLineSignal,
};
use druzhba_front_panel_controller::state::row_clock::{
    RowClockGrid, RowContent, WATERFALL_LINE_STALE_US, WATERFALL_ROWS_PER_SEC,
};
use druzhba_front_panel_controller::ui;
use druzhba_front_panel_controller::ui::spectrum_screen::{
    SpectrumDirty, SpectrumLayout, SpectrumPaint, WaterfallDisplayBuffer,
};

pub fn spawn_tasks(
    spawner: SendSpawner,
    displays: &'static Displays,
    waterfall_signal: &'static WaterfallLineSignal,
    fw_ui: &'static FwUiSignal,
    display_index: usize,
) {
    spawner.spawn(render_spectrum_task(displays, waterfall_signal, fw_ui, display_index).unwrap());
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
    fw_ui: &'static FwUiSignal,
    display_index: usize,
) {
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
    let mut ring_head: u16 = 0;

    loop {
        if !displays_ready() {
            Timer::after(Duration::from_millis(50)).await;
            primed = false;
            ring_head = 0;
            last_real = None;
            last_arrival_us = None;
            row_clock = WaterfallRowClock::new();
            continue;
        }

        match fw.step(slot).await {
            FwUiStep::Showing => {
                primed = false;
                ring_head = 0;
                last_real = None;
                last_arrival_us = None;
                row_clock = WaterfallRowClock::new();
                continue;
            }
            FwUiStep::Exited | FwUiStep::Idle => {}
        }

        pacer.wait_frame_slot().await;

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

        let status_dirty = !primed
            || buf.center_freq() != last_center
            || buf.span_hz() != last_span
            || buf.sweep_status() != last_sweep;
        let spectrum_dirty = !primed || new_real || clear_live;
        let dirty = SpectrumDirty {
            status: status_dirty,
            spectrum: spectrum_dirty,
            waterfall: rows_due > 0,
        };

        if primed && !dirty.status && !dirty.spectrum && !dirty.waterfall {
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
                    &mut row_pixels,
                    &mut ring_head,
                );
            }
        }

        let ok = if !primed {
            ui::spectrum_screen::render(&mut display.fb, &buf, false);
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
            ring_head = 0;
            presented
        } else {
            if dirty.status {
                SpectrumPaint::status_band(&mut display.fb, &buf, false);
            }
            if dirty.spectrum {
                SpectrumPaint::spectrum_band(&mut display.fb, &buf);
            }
            FrameTiming::record_render(
                display.index(),
                render_started.elapsed().as_micros() as u32,
            );
            SpectrumPartial::present(&mut display, &dirty, ring_head).await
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
            ring_head = 0;
            last_real = None;
            last_arrival_us = None;
            row_clock = WaterfallRowClock::new();
        }
    }
}

struct SpectrumPartial;

impl SpectrumPartial {
    const WATERFALL_PRESENT_CHUNK_ROWS: u16 = 20;

    fn write_newest_row(
        display: &mut crate::hardware::display::Display,
        buf: &WaterfallDisplayBuffer,
        row_pixels: &mut [u16; WIDTH],
        ring_head: &mut u16,
    ) {
        let wf_y = SpectrumLayout::WATERFALL_Y;
        let wf_h = SpectrumLayout::WATERFALL_H;
        buf.fill_newest_waterfall_row(row_pixels);
        let slot = *ring_head as usize;
        display
            .fb
            .write_rgb565_row((wf_y as usize) + slot, row_pixels);
        *ring_head = (*ring_head + 1) % wf_h;
    }

    async fn present_waterfall_span(
        display: &mut crate::hardware::display::Display,
        screen_y: u16,
        fb_y: u16,
        width: u16,
        rows: u16,
    ) -> bool {
        let mut done = 0u16;
        while done < rows {
            let chunk = (rows - done).min(Self::WATERFALL_PRESENT_CHUNK_ROWS);
            if !display
                .present_fb_window(0, screen_y + done, fb_y + done, width, chunk)
                .await
            {
                return false;
            }
            done += chunk;
        }
        true
    }

    async fn present(
        display: &mut crate::hardware::display::Display,
        dirty: &SpectrumDirty,
        ring_head: u16,
    ) -> bool {
        let wf_y = SpectrumLayout::WATERFALL_Y;
        let wf_h = SpectrumLayout::WATERFALL_H;
        let width = SpectrumLayout::WIDTH;

        display.reset_spi_wait_us();
        let present_started = Instant::now();
        {
            let mut bands = [(0u16, 0u16, 0u16, 0u16); 2];
            let mut n = 0usize;
            if dirty.status {
                bands[n] = (0, 0, width, SpectrumLayout::STATUS_H);
                n += 1;
            }
            if dirty.spectrum {
                bands[n] = (
                    0,
                    SpectrumLayout::SPECTRUM_Y,
                    width,
                    SpectrumLayout::SPECTRUM_H,
                );
                n += 1;
            }
            if n > 0 && !display.present_regions(&bands[..n]).await {
                return false;
            }
        }
        if dirty.waterfall {
            let head = ring_head;
            let first = wf_h - head;
            if first > 0
                && !Self::present_waterfall_span(display, wf_y, wf_y + head, width, first)
                    .await
            {
                return false;
            }
            if head > 0
                && !Self::present_waterfall_span(display, wf_y + first, wf_y, width, head)
                    .await
            {
                return false;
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
