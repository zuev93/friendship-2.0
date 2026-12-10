use crate::{
    app::{events::RF_GAIN_MODE, types::RfGainMode},
    front_panel::{
        types::{ButtonFunction, ControlBusType},
    },
};
use common::protocol_types::{LedCommand, LedState};

use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

use super::find_button_id;

#[instrumented(TaskId::RfGainModeLed)]
#[embassy_executor::task]
pub async fn rf_gain_mode_led_task(control_bus: ControlBusType) {
    let Some(led_id) = find_button_id(ButtonFunction::RfGain) else {
        return;
    };

    let mut rf_gain_mode_rcv = RF_GAIN_MODE.receiver().unwrap();
    loop {
        let rf_gain_mode = rf_gain_mode_rcv.changed().await;

        let state = match rf_gain_mode {
            RfGainMode::Attenuator => LedState::Red,
            RfGainMode::Normal => LedState::Off,
            RfGainMode::Preamp => LedState::Green,
        };

        let led_cmd = LedCommand { led_id, state };

        {
            let mut spi = crate::bus_lock!(control_bus);
            spi.post(&led_cmd).await;
        }
    }
}
