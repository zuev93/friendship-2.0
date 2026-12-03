use crate::{
    app::{events::CLARIFIER_MODE, types::ClarifierMode},
    front_panel::{
        tasks::spi_receiver::handle_response_packet,
        types::{ButtonFunction, ControlBusType},
    },
};
use common::protocol_types::{LedCommand, LedState};

use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

use super::find_button_id;

#[instrumented(TaskId::RitModeLed)]
#[embassy_executor::task]
pub async fn rit_mode_led_task(control_bus: ControlBusType) {
    let Some(led_id) = find_button_id(ButtonFunction::Rit) else {
        return;
    };

    let mut clarifier_mode_rcv = CLARIFIER_MODE.receiver().unwrap();
    loop {
        let clarifier_mode = clarifier_mode_rcv.changed().await;

        let state = match clarifier_mode {
            ClarifierMode::Off => LedState::Off,
            ClarifierMode::Rit => LedState::Red,
            ClarifierMode::XIT => LedState::Green,
        };

        let led_cmd = LedCommand { led_id, state };

        let response = {
            let mut spi = crate::bus_lock!(control_bus);
            spi.send(&led_cmd).await
        };

        if let Ok(response_packet) = response {
            handle_response_packet(&response_packet).await;
        }
    }
}
