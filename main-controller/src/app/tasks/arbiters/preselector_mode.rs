use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::PRESELECTOR_MODE;
use crate::app::types::PreselectorMode;

pub static PRESELECTOR_MODE_CMD: Signal<PlatformMutex, PreselectorMode> = Signal::new();

#[instrumented(TaskId::PreselectorModeArbiter)]
#[embassy_executor::task]
pub async fn preselector_mode_arbiter_task() {
    PRESELECTOR_MODE.sender().send(PreselectorMode::default());

    loop {
        let mode = PRESELECTOR_MODE_CMD.wait().await;
        PRESELECTOR_MODE.sender().send(mode);
    }
}
