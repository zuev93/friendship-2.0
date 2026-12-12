use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::NR_ENABLED;

pub enum NrCommand {
    Toggle,
}

pub static NR_CMD: Signal<PlatformMutex, NrCommand> = Signal::new();

#[instrumented(TaskId::NrArbiter)]
#[embassy_executor::task]
pub async fn nr_arbiter_task() {
    let mut nr_enabled = false;
    // Boot value: the panel and the hardware start from it, not from their own defaults.
    NR_ENABLED.sender().send(nr_enabled);

    loop {
        let cmd = NR_CMD.wait().await;
        match cmd {
            NrCommand::Toggle => {
                nr_enabled = !nr_enabled;
                NR_ENABLED.sender().send(nr_enabled);
            }
        }
    }
}
