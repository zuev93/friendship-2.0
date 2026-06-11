use embassy_executor::SendSpawner;
use embassy_time::Timer;

use crate::app::events::MODE_CMD;
use crate::app::tasks::arbiters::mode::ModeCommand;
use crate::control_board::modules::ptt_button::PttButton;
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

const DEBOUNCE_THRESHOLD: u8 = 3;

pub fn create_task(spawner: SendSpawner, button: PttButton) {
    spawner.spawn(ptt_task(button).unwrap());
}

#[instrumented(TaskId::Ptt)]
#[embassy_executor::task]
async fn ptt_task(button: PttButton) {
    let mut stable = false;
    let mut count: u8 = 0;

    loop {
        Timer::after_millis(5).await;

        let raw = button.pressed();
        if raw == stable {
            count = 0;
        } else {
            count += 1;
            if count >= DEBOUNCE_THRESHOLD {
                stable = raw;
                count = 0;
                if stable {
                    MODE_CMD.signal(ModeCommand::PttRearPress);
                } else {
                    MODE_CMD.signal(ModeCommand::PttRearRelease);
                }
            }
        }
    }
}
