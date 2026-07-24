use crate::runtime_stats::TaskId;
use embassy_executor::SendSpawner;

use crate::hardware::{Led, Leds};
use druzhba_front_panel_controller::state::input::{LedSignal, LedState};

pub fn spawn_tasks(spawner: SendSpawner, leds: Leds, leds_signal: &'static LedSignal) {
    spawner.spawn(leds_task(leds, leds_signal).unwrap());
}

fn set_led(state: LedState, led: &mut Led) {
    match state {
        LedState::Off => {
            led.pin_x.set_low();
            led.pin_y.set_low();
        }
        LedState::Red => {
            led.pin_x.set_low();
            led.pin_y.set_high();
        }
        LedState::Green => {
            led.pin_x.set_high();
            led.pin_y.set_low();
        }
    }
}

#[druzhba_macros::instrumented(TaskId::Leds)]
#[embassy_executor::task]
async fn leds_task(mut leds: Leds, signal: &'static LedSignal) {
    loop {
        let update = signal.wait().await;
        if (update.led_id as usize) < leds.leds.len() {
            set_led(update.state, &mut leds.leds[update.led_id as usize]);
        }
    }
}
