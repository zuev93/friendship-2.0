use crate::runtime_stats::TaskId;
use core::sync::atomic::Ordering;
use embassy_executor::SendSpawner;
use embassy_time::Timer;

use druzhba_front_panel_controller::state::fps::FPS_COUNTER;
use druzhba_front_panel_controller::state::output::{DisplayFpsEvent, OutputEvent, OUTPUT_EVENTS};

pub fn spawn_tasks(spawner: SendSpawner) {
    spawner.spawn(fps_task().unwrap());
}

#[druzhba_macros::instrumented(TaskId::Fps)]
#[embassy_executor::task]
async fn fps_task() {
    loop {
        Timer::after_secs(1).await;
        let fps = [
            FPS_COUNTER[0].swap(0, Ordering::Relaxed) as u16,
            FPS_COUNTER[1].swap(0, Ordering::Relaxed) as u16,
            FPS_COUNTER[2].swap(0, Ordering::Relaxed) as u16,
        ];
        OUTPUT_EVENTS
            .send(OutputEvent::DisplayFps(DisplayFpsEvent { fps }))
            .await;
    }
}
