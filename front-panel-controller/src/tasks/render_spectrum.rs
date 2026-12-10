use crate::runtime_stats::TaskId;
use crate::tasks::frame_pace::FramePacer;
use crate::tasks::fw_ui::{FwUiPresenter, FwUiStep};
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, Either};
use embassy_time::Timer;

use crate::hardware::display::displays_ready;
use crate::hardware::Displays;
use druzhba_front_panel_controller::state::input::{FwUiSignal, WaterfallLineSignal};
use druzhba_front_panel_controller::ui;
use druzhba_front_panel_controller::ui::spectrum_screen::WaterfallDisplayBuffer;
use embassy_time::Duration;

pub fn spawn_tasks(
    spawner: SendSpawner,
    displays: &'static Displays,
    waterfall_signal: &'static WaterfallLineSignal,
    fw_ui: &'static FwUiSignal,
    display_index: usize,
) {
    spawner.spawn(render_spectrum_task(displays, waterfall_signal, fw_ui, display_index).unwrap());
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
    let mut need_draw = false;
    let mut stale = false;
    let mut fw = FwUiPresenter::new(fw_ui);

    loop {
        if !displays_ready() {
            Timer::after(Duration::from_millis(50)).await;
            need_draw = false;
            continue;
        }

        match fw.step(slot, &mut pacer).await {
            FwUiStep::Showing => continue,
            FwUiStep::Exited => need_draw = true,
            FwUiStep::Idle => {}
        }

        if !need_draw {
            match select(waterfall_signal.wait(), Timer::after_millis(5000)).await {
                Either::First(data) => {
                    buf.push(&data);
                    stale = false;
                    need_draw = true;
                }
                Either::Second(_) => {
                    stale = true;
                    need_draw = true;
                }
            }
        }

        while let Some(data) = try_take_waterfall(waterfall_signal) {
            buf.push(&data);
            stale = false;
            need_draw = true;
        }

        if !need_draw {
            continue;
        }

        pacer.wait_frame_slot().await;

        while let Some(data) = try_take_waterfall(waterfall_signal) {
            buf.push(&data);
            stale = false;
        }

        let mut display = slot.lock().await;
        ui::spectrum_screen::render(&mut display.fb, &buf, stale);
        if display.present_back().await {
            display.count_frame();
            pacer.mark_frame_done();
            need_draw = false;
            stale = false;
        } else {
            druzhba_common::log_error!(mod: "RSpect", "SPI draw failed");
        }
    }
}

fn try_take_waterfall(
    signal: &'static WaterfallLineSignal,
) -> Option<druzhba_front_panel_controller::state::input::WaterfallLineData> {
    signal.try_take()
}
