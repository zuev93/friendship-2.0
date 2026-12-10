use crate::runtime_stats::TaskId;
use crate::tasks::frame_pace::FramePacer;
use crate::tasks::fw_ui::{FwUiPresenter, FwUiStep};
use embassy_executor::SendSpawner;
use embassy_time::{Duration, Instant, Timer};
use embedded_graphics::prelude::*;

use crate::hardware::display::displays_ready;
use crate::hardware::Displays;
use druzhba_front_panel_controller::state::input::{FwUiSignal, RadioState, RadioStateSignal};
use druzhba_front_panel_controller::ui::meter_screen::{self, dirty};
use druzhba_front_panel_controller::ui::BLACK;

const PEAK_DECAY_MS: u64 = 80;

pub fn spawn_tasks(
    spawner: SendSpawner,
    displays: &'static Displays,
    radio_state_signal: &'static RadioStateSignal,
    fw_ui: &'static FwUiSignal,
    display_index: usize,
) {
    spawner.spawn(render_meter_task(displays, radio_state_signal, fw_ui, display_index).unwrap());
}

#[druzhba_macros::instrumented(TaskId::RenderMeter)]
#[embassy_executor::task]
async fn render_meter_task(
    displays: &'static Displays,
    radio_state_signal: &'static RadioStateSignal,
    fw_ui: &'static FwUiSignal,
    display_index: usize,
) {
    let mut peak_dbm: i8 = -120;
    let mut painted_peak: i8 = -120;
    let mut last_peak_decay = Instant::now();
    let mut prev_state: Option<RadioState> = None;
    let mut have_base = false;
    let mut rx = radio_state_signal.receiver().unwrap();
    let slot = displays.slot(display_index);
    let mut pacer = FramePacer::new();
    let mut fw = FwUiPresenter::new(fw_ui);
    let mut resume: Option<RadioState> = None;

    loop {
        if !displays_ready() {
            Timer::after(Duration::from_millis(50)).await;
            continue;
        }

        match fw.step(slot, &mut pacer).await {
            FwUiStep::Showing => continue,
            FwUiStep::Exited => {
                have_base = false;
                resume = prev_state;
            }
            FwUiStep::Idle => {}
        }

        let mut state = match resume.take() {
            Some(s) => s,
            None => match rx.try_changed() {
                Some(s) => s,
                None => rx.changed().await,
            },
        };
        while let Some(s) = rx.try_changed() {
            state = s;
        }

        pacer.wait_frame_slot().await;
        while let Some(s) = rx.try_changed() {
            state = s;
        }

        if state.rssi_dbm > peak_dbm {
            peak_dbm = state.rssi_dbm;
            last_peak_decay = Instant::now();
        } else if peak_dbm > state.rssi_dbm && peak_dbm > -120 {
            while last_peak_decay.elapsed() >= Duration::from_millis(PEAK_DECAY_MS)
                && peak_dbm > state.rssi_dbm
                && peak_dbm > -120
            {
                peak_dbm = peak_dbm.saturating_sub(1);
                last_peak_decay += Duration::from_millis(PEAK_DECAY_MS);
            }
        }

        let mut mask = if have_base {
            meter_screen::dirty_mask(prev_state.as_ref(), &state, painted_peak, peak_dbm)
        } else {
            dirty::ALL
        };
        if painted_peak != peak_dbm {
            mask |= dirty::SMETER;
        }

        if mask == 0 {
            prev_state = Some(state);
            continue;
        }

        let mut display = slot.lock().await;
        let full = mask == dirty::ALL || !have_base;

        if full {
            let _ = display.fb.clear(BLACK);
            mask = dirty::ALL;
        }

        let _ = meter_screen::render_content(&mut display.fb, &state, peak_dbm, mask);

        if display.present_back().await {
            display.count_frame();
            have_base = true;
            painted_peak = peak_dbm;
            prev_state = Some(state);
            pacer.mark_frame_done();
        } else {
            have_base = false;
            druzhba_common::log_error!(mod: "RMeter", "SPI draw failed");
        }
    }
}
