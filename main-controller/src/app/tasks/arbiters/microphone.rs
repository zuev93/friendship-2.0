use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::MICROPHONE;
use crate::app::types::Microphone;

pub static MICROPHONE_CMD: Signal<PlatformMutex, i16> = Signal::new();

#[instrumented(TaskId::MicrophoneArbiter)]
#[embassy_executor::task]
pub async fn microphone_arbiter_task() {
    let mut microphone = Microphone::new(300);
    MICROPHONE.sender().send(microphone);

    loop {
        let delta = MICROPHONE_CMD.wait().await;
        let new_val = Microphone::new(microphone.raw() + delta);
        if new_val != microphone {
            microphone = new_val;
            MICROPHONE.sender().send(microphone);
        }
    }
}
