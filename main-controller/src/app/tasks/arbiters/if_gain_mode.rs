use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use embassy_futures::select::{select, Either};
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::{ACTIVE_IF_GAIN_MODE, IF_GAIN_MODE, SWEEP_ACTIVE};
use crate::app::tasks::arbiters::Swept;
use crate::app::types::IfGainMode;

pub enum IfGainModeCommand {
    Toggle,
    Set(IfGainMode),
}

pub static IF_GAIN_MODE_CMD: Signal<PlatformMutex, IfGainModeCommand> = Signal::new();

#[instrumented(TaskId::IfGainModeArbiter)]
#[embassy_executor::task]
pub async fn if_gain_mode_arbiter_task() {
    let mut mode = Swept::new(IfGainMode::Manual);
    let mut sweep_active_rcv = SWEEP_ACTIVE.receiver().unwrap();

    IF_GAIN_MODE.sender().send(mode.shown());
    ACTIVE_IF_GAIN_MODE.sender().send(mode.active());

    loop {
        let before = mode;
        match select(IF_GAIN_MODE_CMD.wait(), sweep_active_rcv.changed()).await {
            Either::First(IfGainModeCommand::Toggle) => mode.set(mode.shown().toggle()),
            Either::First(IfGainModeCommand::Set(m)) => mode.set(m),
            // The sweep reads RSSI at a fixed gain.
            Either::Second(active) => mode.sweep(active.then_some(IfGainMode::Manual)),
        }
        if mode.shown() != before.shown() {
            IF_GAIN_MODE.sender().send(mode.shown());
        }
        if mode.active() != before.active() {
            ACTIVE_IF_GAIN_MODE.sender().send(mode.active());
        }
    }
}
