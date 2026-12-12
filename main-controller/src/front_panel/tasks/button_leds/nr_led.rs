use crate::{
    app::events::NR_ENABLED,
    front_panel::types::{ButtonFunction, ControlBusType},
};
use common::protocol_types::{LedCommand, LedState};

use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

use super::find_button_id;

/// BTN5 lamp: green while noise reduction is on (docs/controls/README.md 3.2).
#[instrumented(TaskId::NrLed)]
#[embassy_executor::task]
pub async fn nr_led_task(control_bus: ControlBusType) {
    let Some(led_id) = find_button_id(ButtonFunction::NoiseReduction) else {
        return;
    };

    let mut nr_rcv = NR_ENABLED.receiver().unwrap();
    loop {
        let on = nr_rcv.changed().await;
        let state = if on { LedState::Green } else { LedState::Off };
        let led_cmd = LedCommand { led_id, state };
        {
            let mut spi = crate::bus_lock!(control_bus);
            spi.post(&led_cmd).await;
        }
    }
}
