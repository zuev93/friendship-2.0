use crate::front_panel::{
    events::MENU_CMD_QUEUE,
    types::ControlBusType,
};
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

#[instrumented(TaskId::MenuSender)]
#[embassy_executor::task]
pub async fn menu_sender_task(control_bus: ControlBusType) {
    // Only forwards: the cursor task alone turns MULTI detents into menu
    // scrolls, and only while the menu is open.
    loop {
        let cmd = MENU_CMD_QUEUE.receive().await;

        {
            let mut spi = crate::bus_lock!(control_bus);
            spi.post(&cmd).await;
        }
    }
}
