use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::{SQUELCH, SQUELCH_ENABLED};
use crate::app::types::Squelch;

pub enum SquelchCommand {
    Delta(i16),
    Toggle,
}

pub static SQUELCH_CMD: Signal<PlatformMutex, SquelchCommand> = Signal::new();

#[instrumented(TaskId::SquelchArbiter)]
#[embassy_executor::task]
pub async fn squelch_arbiter_task() {
    let mut squelch = Squelch::new(0);
    let mut enabled = false;
    // Boot value: the panel and the hardware start from it, not from their own defaults.
    SQUELCH.sender().send(squelch);
    SQUELCH_ENABLED.sender().send(enabled);

    loop {
        let cmd = SQUELCH_CMD.wait().await;
        match cmd {
            SquelchCommand::Delta(delta) => {
                let new_val = Squelch::new(squelch.raw() + delta);
                if new_val != squelch {
                    squelch = new_val;
                    SQUELCH.sender().send(squelch);
                }
            }
            SquelchCommand::Toggle => {
                enabled = !enabled;
                SQUELCH_ENABLED.sender().send(enabled);
            }
        }
    }
}
