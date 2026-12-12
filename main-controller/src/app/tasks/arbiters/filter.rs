use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use embassy_futures::select::{select3, Either3};
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::{ACTIVE_FILTER, FILTER, SWEEP_ACTIVE, TRANSMIT_MODE};
use crate::app::tasks::arbiters::Swept;
use crate::app::types::FilterType;

pub enum FilterCommand {
    Cycle,
    Set(FilterType),
    /// Positive steps widen, negative narrow; stops at the ends.
    Step(i16),
}

pub static FILTER_CMD: Signal<PlatformMutex, FilterCommand> = Signal::new();

#[instrumented(TaskId::FilterArbiter)]
#[embassy_executor::task]
pub async fn filter_arbiter_task() {
    let mut filter = Swept::new(FilterType::Narrow);
    let mut transmit_mode_rcv = TRANSMIT_MODE.receiver().unwrap();
    let mut sweep_active_rcv = SWEEP_ACTIVE.receiver().unwrap();

    FILTER.sender().send(filter.shown());
    ACTIVE_FILTER.sender().send(filter.active());

    loop {
        let before = filter;
        match select3(
            FILTER_CMD.wait(),
            transmit_mode_rcv.changed(),
            sweep_active_rcv.changed(),
        )
        .await
        {
            Either3::First(cmd) => match cmd {
                FilterCommand::Cycle => filter.set(filter.shown().next()),
                FilterCommand::Set(f) => filter.set(f),
                FilterCommand::Step(steps) => filter.set(filter.shown().step(steps)),
            },
            Either3::Second(transmit_mode) => {
                filter.set(FilterType::default_for_mode(transmit_mode))
            }
            // The sweep listens wide.
            Either3::Third(active) => filter.sweep(active.then_some(FilterType::Wide)),
        }
        if filter.shown() != before.shown() {
            FILTER.sender().send(filter.shown());
        }
        if filter.active() != before.active() {
            ACTIVE_FILTER.sender().send(filter.active());
        }
    }
}
