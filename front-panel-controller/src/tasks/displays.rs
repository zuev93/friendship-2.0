use crate::runtime_stats::TaskId;
use embassy_executor::SendSpawner;

use crate::hardware::Displays;
use druzhba_front_panel_controller::state::input::{Mode, RadioStateSignal};

pub fn spawn_tasks(
    spawner: SendSpawner,
    displays: &'static Displays,
    radio_state_signal: &'static RadioStateSignal,
) {
    spawner.spawn(init_task(displays, radio_state_signal).unwrap());
}

#[druzhba_macros::instrumented(TaskId::Displays)]
#[embassy_executor::task]
async fn init_task(displays: &'static Displays, radio_state_signal: &'static RadioStateSignal) {
    let mut is_initialized = false;
    let mut rx = radio_state_signal.receiver().unwrap();

    loop {
        let state = rx.changed().await;

        match state.mode {
            Mode::WarmUp(_) | Mode::Rx | Mode::Tx | Mode::Degraded => {
                if !is_initialized {
                    displays.init().await;
                    is_initialized = true;
                }
            }
            Mode::CoolDown | Mode::StandBy | Mode::Booting => {
                is_initialized = false;
                if displays.mark_not_ready().await.is_err() {
                    druzhba_common::log_error!(mod: "Disp", "sleep failed");
                }
            }
        }
    }
}
