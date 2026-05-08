use druzhba_common::error;
use druzhba_common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_sync::mutex::Mutex;
use embassy_time::Instant;
use embassy_time::Timer;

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

    let mut cnt1 = 0;
    let mut cnt2 = 0;
    let mut last = Instant::now();

    loop {
        let state = radio_state_signal.wait().await;

        cnt1 = cnt1 + 1;

        let dif = (Instant::now() - last).as_millis();
        if (dif > 1000) {
            last = Instant::now();
            defmt::debug!("SPI init {}/s {}/s", cnt1, cnt2);
            cnt1 = 0;
            cnt2 = 0;
        }

        match state.mode {
            Mode::WarmUp | Mode::Rx | Mode::Tx => {
                if !is_initialized {
                    cnt2 = cnt2 + 1;
                    let mut d = displays.lock().await;
                    d.init().await;
                    is_initialized = true;
                }
            }
            Mode::StandBy | Mode::Booting => {
                if is_initialized {
                    let _d = displays.lock().await;
                    is_initialized = false;
                }
            }
        }
    }
}
