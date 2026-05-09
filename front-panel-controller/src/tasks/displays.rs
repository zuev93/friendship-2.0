use druzhba_common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_sync::mutex::Mutex;

use crate::hardware::Displays;
use druzhba_front_panel_controller::state::input::{Mode, RadioStateSignal};

pub fn spawn_tasks(
    spawner: SendSpawner,
    displays: &'static Mutex<PlatformMutex, Displays>,
    radio_state_signal: &'static RadioStateSignal,
) {
    spawner.spawn(init_task(displays, radio_state_signal).unwrap());
}

#[embassy_executor::task]
async fn init_task(
    displays: &'static Mutex<PlatformMutex, Displays>,
    radio_state_signal: &'static RadioStateSignal,
) {
    let mut is_initialized = false;
    let mut rx = radio_state_signal.receiver().unwrap();

    loop {
        let state = rx.changed().await;

        match state.mode {
            Mode::WarmUp | Mode::Rx | Mode::Tx => {
                if !is_initialized {
                    let mut d = displays.lock().await;
                    d.init().await;
                    is_initialized = true;
                }
            }
            Mode::StandBy | Mode::Booting => {
                is_initialized = false;
            }
        }
    }
}
