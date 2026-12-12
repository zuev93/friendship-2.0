use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::NR_LEVEL;
use crate::app::types::NrLevel;

pub static NR_LEVEL_CMD: Signal<PlatformMutex, i16> = Signal::new();

#[instrumented(TaskId::NrLevelArbiter)]
#[embassy_executor::task]
pub async fn nr_level_arbiter_task() {
    let mut nr_level = NrLevel::new(0);
    // Boot value: the panel and the hardware start from it, not from their own defaults.
    NR_LEVEL.sender().send(nr_level);

    loop {
        let delta = NR_LEVEL_CMD.wait().await;
        let new_val = NrLevel::new(nr_level.raw() + delta);
        if new_val != nr_level {
            nr_level = new_val;
            NR_LEVEL.sender().send(nr_level);
        }
    }
}
