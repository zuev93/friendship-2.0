use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::DSP_PBT;
use crate::app::types::DspShift;

pub static DSP_SHIFT_CMD: Signal<PlatformMutex, i16> = Signal::new();

#[instrumented(TaskId::DspShiftArbiter)]
#[embassy_executor::task]
pub async fn dsp_shift_arbiter_task() {
    let mut shift = DspShift::new(0);
    // Boot value: the panel and the hardware start from it, not from their own defaults.
    DSP_PBT.sender().send(shift);

    loop {
        let delta = DSP_SHIFT_CMD.wait().await;
        let new_val = shift.add(delta);
        if new_val != shift {
            shift = new_val;
            DSP_PBT.sender().send(shift);
        }
    }
}
