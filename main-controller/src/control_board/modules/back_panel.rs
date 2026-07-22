use embassy_executor::SendSpawner;
use embassy_stm32::gpio::{Input, Pin, Pull};
use embassy_stm32::Peri;
use embassy_time::Timer;

use crate::app::cw_keyer::CwKeyer;
use crate::app::events::{
    CW_BREAK_IN_DELAY, CW_KEY_MODE, CW_PADDLE_SWAP, CW_SIDETONE_ACTIVE, CW_WEIGHT, CW_WPM, MODE_CMD,
    TRANSMIT_MODE,
};
use crate::app::tasks::arbiters::mode::ModeCommand;
use crate::app::types::TransmitMode;
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

const PTT_DEBOUNCE_THRESHOLD: u8 = 3;

#[derive(Debug, defmt::Format)]
pub enum BackPanelError {}

#[druzhba_macros::module(error = BackPanelError)]
pub struct BackPanel {
    dit: Option<Input<'static>>,
    dah: Option<Input<'static>>,
    ptt: Option<Input<'static>>,
}

impl BackPanel {
    pub fn new(
        dit_pin: Peri<'static, impl Pin>,
        dah_pin: Peri<'static, impl Pin>,
        ptt_pin: Peri<'static, impl Pin>,
    ) -> Self {
        Self {
            dit: Some(Input::new(dit_pin, Pull::Up)),
            dah: Some(Input::new(dah_pin, Pull::Up)),
            ptt: Some(Input::new(ptt_pin, Pull::Up)),
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(mut self, spawner: SendSpawner) {
        if let (Some(dit), Some(dah)) = (self.dit.take(), self.dah.take()) {
            spawner.spawn(cw_keyer_task(dit, dah).unwrap());
        }
        if let Some(ptt) = self.ptt.take() {
            spawner.spawn(ptt_task(ptt).unwrap());
        }
    }
}

struct PaddleDebounce {
    dit_count: u8,
    dah_count: u8,
    dit_stable: bool,
    dah_stable: bool,
}

impl PaddleDebounce {
    fn new() -> Self {
        Self {
            dit_count: 0,
            dah_count: 0,
            dit_stable: false,
            dah_stable: false,
        }
    }

    fn update(&mut self, dit_raw: bool, dah_raw: bool) {
        if dit_raw == self.dit_stable {
            self.dit_count = 0;
        } else {
            self.dit_count += 1;
            if self.dit_count >= 2 {
                self.dit_stable = dit_raw;
                self.dit_count = 0;
            }
        }
        if dah_raw == self.dah_stable {
            self.dah_count = 0;
        } else {
            self.dah_count += 1;
            if self.dah_count >= 2 {
                self.dah_stable = dah_raw;
                self.dah_count = 0;
            }
        }
    }
}

#[cfg(target_os = "none")]
#[instrumented(TaskId::CwKeyer)]
#[embassy_executor::task]
async fn cw_keyer_task(dit: Input<'static>, dah: Input<'static>) {
    let mut keyer = CwKeyer::new();
    let mut debounce = PaddleDebounce::new();
    let mut swap = false;

    let mut mode_rcv = CW_KEY_MODE.receiver().unwrap();
    let mut wpm_rcv = CW_WPM.receiver().unwrap();
    let mut weight_rcv = CW_WEIGHT.receiver().unwrap();
    let mut swap_rcv = CW_PADDLE_SWAP.receiver().unwrap();
    let mut delay_rcv = CW_BREAK_IN_DELAY.receiver().unwrap();
    let mut tx_mode_rcv = TRANSMIT_MODE.receiver().unwrap();

    let mut cw_active = false;

    loop {
        if let Some(m) = mode_rcv.try_changed() {
            keyer.set_mode(m);
        }
        if let Some(w) = wpm_rcv.try_changed() {
            keyer.set_wpm(w.raw());
        }
        if let Some(w) = weight_rcv.try_changed() {
            keyer.set_weight(w.raw());
        }
        if let Some(s) = swap_rcv.try_changed() {
            swap = s;
        }
        if let Some(d) = delay_rcv.try_changed() {
            keyer.set_hang_ticks(d.ms());
        }
        if let Some(tm) = tx_mode_rcv.try_changed() {
            cw_active = tm == TransmitMode::Cw;
        }

        if !cw_active {
            Timer::after_millis(50).await;
            continue;
        }

        Timer::after_millis(1).await;

        let dit_raw = dit.is_low();
        let dah_raw = dah.is_low();

        let (dit_in, dah_in) = if swap {
            (dah_raw, dit_raw)
        } else {
            (dit_raw, dah_raw)
        };

        debounce.update(dit_in, dah_in);

        let output = keyer.tick(debounce.dit_stable, debounce.dah_stable);

        if let Some(key_on) = output.key_changed {
            CW_SIDETONE_ACTIVE.sender().send(key_on);
        }
        if let Some(tx_on) = output.tx_changed {
            if tx_on {
                MODE_CMD.signal(ModeCommand::CwKeyDown);
            } else {
                MODE_CMD.signal(ModeCommand::CwKeyUp);
            }
        }
    }
}

#[cfg(target_os = "none")]
#[instrumented(TaskId::Ptt)]
#[embassy_executor::task]
async fn ptt_task(ptt: Input<'static>) {
    let mut stable = false;
    let mut count: u8 = 0;

    loop {
        Timer::after_millis(5).await;

        let raw = ptt.is_low();
        if raw == stable {
            count = 0;
        } else {
            count += 1;
            if count >= PTT_DEBOUNCE_THRESHOLD {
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
