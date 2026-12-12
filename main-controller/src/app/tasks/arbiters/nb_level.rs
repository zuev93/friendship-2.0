use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::NB_LEVEL;
use crate::app::types::NbLevel;

pub enum NbLevelCommand {
    Delta(i16),
    Set(i16),
}

pub static NB_LEVEL_CMD: Signal<PlatformMutex, NbLevelCommand> = Signal::new();

#[instrumented(TaskId::NbLevelArbiter)]
#[embassy_executor::task]
pub async fn nb_level_arbiter_task() {
    let mut nb_level = NbLevel::new(0);
    // Boot value: the panel and the hardware start from it, not from their own defaults.
    NB_LEVEL.sender().send(nb_level);

    loop {
        let new_val = match NB_LEVEL_CMD.wait().await {
            NbLevelCommand::Delta(delta) => NbLevel::new(nb_level.raw() + delta),
            NbLevelCommand::Set(raw) => NbLevel::new(raw),
        };
        if new_val != nb_level {
            nb_level = new_val;
            NB_LEVEL.sender().send(nb_level);
        }
    }
}
