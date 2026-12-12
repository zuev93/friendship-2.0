use crate::runtime_stats::TaskId;
use crate::tasks::frame_pace::FramePacer;
use crate::tasks::fw_ui::{FwUiPresenter, FwUiStep};
use embassy_executor::SendSpawner;
use embassy_time::{Duration, Instant, Timer};

use crate::hardware::display::displays_ready;
use crate::hardware::Displays;
use druzhba_front_panel_controller::state::frame_timing::FrameTiming;
use druzhba_front_panel_controller::state::input::{FwUiSignal, RadioState, RadioStateSignal};
use crate::hardware::display::Display;
use druzhba_front_panel_controller::ui::meter_screen::MeterScreen;
use druzhba_front_panel_controller::ui::paint::Regions;
use druzhba_front_panel_controller::ui::theme::{Palette, Theme};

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
    let mut pacer = FramePacer::meter();
    let mut fw = FwUiPresenter::new(fw_ui);
    let mut resume: Option<RadioState> = None;
    let mut theme_seen = Theme::current();

    loop {
        if !displays_ready() {
            Timer::after(Duration::from_millis(50)).await;
            continue;
        }

        match fw.step(slot).await {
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
        PeakHold::observe(&mut peak_dbm, &mut last_peak_decay, &state);
        while let Some(s) = rx.try_changed() {
            PeakHold::observe(&mut peak_dbm, &mut last_peak_decay, &s);
            state = s;
        }

        pacer.wait_frame_slot().await;
        while let Some(s) = rx.try_changed() {
            PeakHold::observe(&mut peak_dbm, &mut last_peak_decay, &s);
            state = s;
        }

        if peak_dbm > state.rssi_dbm && peak_dbm > -120 {
            while last_peak_decay.elapsed() >= Duration::from_millis(PEAK_DECAY_MS)
                && peak_dbm > state.rssi_dbm
                && peak_dbm > -120
            {
                peak_dbm = peak_dbm.saturating_sub(1);
                last_peak_decay += Duration::from_millis(PEAK_DECAY_MS);
            }
        }

        if Theme::current() != theme_seen {
            theme_seen = Theme::current();
            have_base = false;
        }
        let regions = if have_base {
            MeterScreen::dirty(prev_state.as_ref().map(|s| (s, painted_peak)), &state, peak_dbm)
        } else {
            Regions::full()
        };

        if regions.is_empty() {
            prev_state = Some(state);
            continue;
        }

        let mut display = slot.lock().await;

        let render_started = Instant::now();
        MeterScreen::render_regions(&mut display.fb, Palette::active(), &state, peak_dbm, &regions);
        FrameTiming::record_render(
            display.index(),
            render_started.elapsed().as_micros() as u32,
        );

        if MeterPresent::present(&mut display, &regions).await {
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

struct PeakHold;

impl PeakHold {
    fn observe(peak_dbm: &mut i8, last_peak_decay: &mut Instant, sample: &RadioState) {
        if sample.rssi_dbm > *peak_dbm {
            *peak_dbm = sample.rssi_dbm;
            *last_peak_decay = Instant::now();
        }
    }
}

struct MeterPresent;

impl MeterPresent {
    async fn present(display: &mut Display, regions: &Regions) -> bool {
        let mut windows = [(0u16, 0u16, 0u16, 0u16); Regions::MAX];
        let n = regions.windows(&mut windows);
        let regions = &windows;
        display.reset_spi_wait_us();
        let present_started = Instant::now();
        if !display.present_regions(&regions[..n]).await {
            return false;
        }
        FrameTiming::record_present(
            display.index(),
            present_started.elapsed().as_micros() as u32,
            display.take_spi_wait_us(),
        );
        true
    }
}
