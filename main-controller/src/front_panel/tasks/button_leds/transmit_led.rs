use crate::app::{events::MODE, types::Mode};
use crate::front_panel::tasks::spi_receiver::handle_response_packet;
use crate::front_panel::types::ControlBusType;
use crate::runtime_stats::TaskId;
use common::protocol_types::{LedCommand, LedState};
use druzhba_macros::instrumented;

#[instrumented(TaskId::TransmitLed)]
#[embassy_executor::task]
pub async fn transmit_led_task(control_bus: ControlBusType) {
    const LED_ID: u8 = 1;

    let mut mode_rcv = MODE.receiver().unwrap();
    loop {
        let mode = mode_rcv.changed().await;

        let state = match mode {
            Mode::Tx => LedState::Green,
            Mode::Booting | Mode::StandBy | Mode::CoolDown | Mode::WarmUp | Mode::Rx | Mode::Degraded => {
                LedState::Off
            }
        };

        let led_cmd = LedCommand {
            led_id: LED_ID,
            state,
        };

        let response = {
            let mut spi = crate::bus_lock!(control_bus);
            spi.send(&led_cmd).await
        };

        if let Ok(response_packet) = response {
            handle_response_packet(&response_packet).await;
        }
    }
}
