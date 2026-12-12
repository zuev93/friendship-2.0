use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::events::TRANSMIT_MODE;
use crate::app::types::TransmitMode;

pub enum TransmitModeCommand {
    Cycle,
    Set(TransmitMode),
}

pub static TRANSMIT_MODE_CMD: Signal<PlatformMutex, TransmitModeCommand> = Signal::new();

#[instrumented(TaskId::TransmitModeArbiter)]
#[embassy_executor::task]
pub async fn transmit_mode_arbiter_task() {
    let mut transmit_mode = TransmitMode::Usb;
    // Boot value: the panel and the hardware start from it, not from their own defaults.
    TRANSMIT_MODE.sender().send(transmit_mode);

    loop {
        let cmd = TRANSMIT_MODE_CMD.wait().await;
        match cmd {
            TransmitModeCommand::Cycle => {
                transmit_mode = transmit_mode.next();
            }
            TransmitModeCommand::Set(mode) => {
                transmit_mode = mode;
            }
        }
        TRANSMIT_MODE.sender().send(transmit_mode);
    }
}
