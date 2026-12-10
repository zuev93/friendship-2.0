use crate::{
    app::events::TONE,
    front_panel::{
        types::{ButtonFunction, ControlBusType},
    },
};
use common::protocol_types::{LedCommand, LedState};

use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

use super::find_button_id;

#[instrumented(TaskId::ToneLed)]
#[embassy_executor::task]
pub async fn tone_led_task(control_bus: ControlBusType) {
    let Some(led_id) = find_button_id(ButtonFunction::Tone) else {
        return;
    };

    let mut tone_rcv = TONE.receiver().unwrap();
    loop {
        let tone_active = tone_rcv.changed().await;

        let state = if tone_active {
            LedState::Green
        } else {
            LedState::Off
        };

        let led_cmd = LedCommand { led_id, state };

        {
            let mut spi = crate::bus_lock!(control_bus);
            spi.post(&led_cmd).await;
        }
    }
}
