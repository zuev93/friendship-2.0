use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::CLARIFIER_VALUE;
use crate::app::types::ClarifierValue;

pub static CLARIFIER_VALUE_CMD: Signal<PlatformMutex, i16> = Signal::new();

#[instrumented(TaskId::ClarifierValueArbiter)]
#[embassy_executor::task]
pub async fn clarifier_value_arbiter_task() {
    let mut clarifier = ClarifierValue::new(ClarifierValue::CENTER);
    // Boot value: the panel and the hardware start from it, not from their own defaults.
    CLARIFIER_VALUE.sender().send(clarifier);

    loop {
        let delta = CLARIFIER_VALUE_CMD.wait().await;
        let new_val = ClarifierValue::new(clarifier.raw() + delta);
        if new_val != clarifier {
            clarifier = new_val;
            CLARIFIER_VALUE.sender().send(clarifier);
        }
    }
}
