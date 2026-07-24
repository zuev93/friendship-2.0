use crate::runtime_stats::TaskId;
use embassy_executor::SendSpawner;
use embassy_stm32::exti::ExtiInput;
use embassy_stm32::mode::Async;

use druzhba_front_panel_controller::state::output::{HeadphonesEvent, OutputEvent, OUTPUT_EVENTS};

pub fn spawn_tasks(spawner: SendSpawner, headphones_detect: ExtiInput<'static, Async>) {
    spawner.spawn(headphones_detect_task(headphones_detect).unwrap());
}

#[druzhba_macros::instrumented(TaskId::HeadphonesDetect)]
#[embassy_executor::task]
async fn headphones_detect_task(mut headphones_detect: ExtiInput<'static, Async>) {
    let mut prev_state = headphones_detect.is_low();

    OUTPUT_EVENTS
        .send(OutputEvent::Headphones(HeadphonesEvent {
            connected: prev_state,
        }))
        .await;

    loop {
        headphones_detect.wait_for_any_edge().await;

        let current_state = headphones_detect.is_low();

        if current_state != prev_state {
            OUTPUT_EVENTS
                .send(OutputEvent::Headphones(HeadphonesEvent {
                    connected: current_state,
                }))
                .await;
            prev_state = current_state;
        }
    }
}
