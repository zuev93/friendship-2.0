use crate::runtime_stats::TaskId;
use embassy_executor::SendSpawner;
use embassy_stm32::gpio::Input;
use embassy_time::{Duration, Timer};

use druzhba_front_panel_controller::state::output::{HeadphonesEvent, OutputEvent, OUTPUT_EVENTS};

const POLL_MS: u64 = 50;

pub fn spawn_tasks(spawner: SendSpawner, headphones_detect: Input<'static>) {
    spawner.spawn(headphones_detect_task(headphones_detect).unwrap());
}

#[druzhba_macros::instrumented(TaskId::HeadphonesDetect)]
#[embassy_executor::task]
async fn headphones_detect_task(headphones_detect: Input<'static>) {
    let mut connected = headphones_detect.is_low();

    OUTPUT_EVENTS
        .send(OutputEvent::Headphones(HeadphonesEvent { connected }))
        .await;

    loop {
        Timer::after(Duration::from_millis(POLL_MS)).await;
        let now = headphones_detect.is_low();
        if now != connected {
            connected = now;
            OUTPUT_EVENTS
                .send(OutputEvent::Headphones(HeadphonesEvent { connected }))
                .await;
        }
    }
}
