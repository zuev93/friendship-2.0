use embassy_futures::select::{select, Either};
use embassy_sync::watch::Receiver;
use embassy_time::{Duration, Instant, Timer};

use crate::hardware::display::DisplaySlot;
use crate::tasks::frame_pace::FramePacer;
use druzhba_common::PlatformMutex;
use druzhba_front_panel_controller::state::input::{FwUiSignal, FwUiState};
use druzhba_front_panel_controller::ui::fw_screen::{FwScreen, FwUiTracker};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FwUiStep {
    Idle,
    Showing,
    Exited,
}

pub struct FwUiPresenter {
    rx: Receiver<'static, PlatformMutex, Option<FwUiState>, 3>,
    tracker: FwUiTracker,
    painted: Option<FwUiState>,
    pacer: FramePacer,
}

impl FwUiPresenter {
    pub fn new(signal: &'static FwUiSignal) -> Self {
        Self {
            rx: signal.receiver().unwrap(),
            tracker: FwUiTracker::new(),
            painted: None,
            pacer: FramePacer::new(),
        }
    }

    fn now_ms() -> u64 {
        Instant::now().as_millis()
    }

    pub async fn step(&mut self, slot: &'static DisplaySlot) -> FwUiStep {
        while let Some(v) = self.rx.try_changed() {
            self.tracker.update(v, Self::now_ms());
        }
        let now = Self::now_ms();
        let Some(state) = self.tracker.active(now) else {
            return if self.painted.take().is_some() {
                FwUiStep::Exited
            } else {
                FwUiStep::Idle
            };
        };

        if self.painted != Some(state) {
            self.pacer.wait_frame_slot().await;
            let mut display = slot.lock().await;
            FwScreen::render(&mut display.fb, &state);
            if display.present_back().await {
                display.count_frame();
                self.pacer.mark_frame_done();
                self.painted = Some(state);
            } else {
                drop(display);
                druzhba_common::log_error!(mod: "FwUi", "FW screen draw failed");
                Timer::after(Duration::from_millis(50)).await;
            }
            return FwUiStep::Showing;
        }

        let wait = self
            .tracker
            .deadline_ms(now)
            .map_or(0, |d| d.saturating_sub(now));
        match select(self.rx.changed(), Timer::after_millis(wait)).await {
            Either::First(v) => self.tracker.update(v, Self::now_ms()),
            Either::Second(_) => {}
        }
        FwUiStep::Showing
    }
}
