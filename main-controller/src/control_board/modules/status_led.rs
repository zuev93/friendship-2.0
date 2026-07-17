use embassy_executor::SendSpawner;
use embassy_futures::select::{select4, Either4};
use embassy_stm32::gpio::{Level, Output, Pin, Speed};
use embassy_stm32::Peri;
use embassy_time::{Duration, Timer};

use crate::app::events::MODE;
use crate::runtime_stats::TaskId;
use common::log::{BSOD, LOG_NOTIFY};
use common::protocol_types::Mode;
use druzhba_macros::instrumented;

const SLOW_BLINK: Duration = Duration::from_millis(500);
const FAST_BLINK: Duration = Duration::from_millis(50);

#[derive(Debug, defmt::Format)]
pub enum StatusLedError {}

enum LedState {
    Booting,
    Normal,
    ErrorBurst(u8),
    Fatal,
}

pub struct StatusLed {
    led: Option<Output<'static>>,
}

pub static STATUS_LED_READY: embassy_sync::signal::Signal<common::PlatformMutex, ()> =
    embassy_sync::signal::Signal::new();

impl StatusLed {
    pub fn new(pin: Peri<'static, impl Pin>) -> Self {
        Self {
            led: Some(Output::new(pin, Level::High, Speed::Low)),
        }
    }

    pub fn signal_ready() {
        STATUS_LED_READY.signal(());
    }

    pub fn reset_ready() {
        STATUS_LED_READY.reset();
    }

    pub async fn wait_ready() {
        STATUS_LED_READY.wait().await;
    }
}

impl common::module::Module for StatusLed {
    type Error = StatusLedError;
    type Change = ();

    fn update(
        &mut self,
        _change: Self::Change,
    ) -> impl core::future::Future<Output = Result<(), Self::Error>> + Send {
        async { Ok(()) }
    }
}

#[cfg(target_os = "none")]
impl common::module::Spawnable for StatusLed {
    fn spawn_tasks(mut self, spawner: SendSpawner) {
        Self::signal_ready();
        if let Some(led) = self.led.take() {
            spawner.spawn(status_led_task(led).unwrap());
        }
    }
}

#[cfg(target_os = "none")]
#[instrumented(TaskId::StatusLed)]
#[embassy_executor::task]
async fn status_led_task(mut led: Output<'static>) {
    let mut state = LedState::Booting;
    let mut led_on = true;
    let mut mode_rcv = MODE.receiver().unwrap();

    loop {
        match state {
            LedState::Booting => {
                match select4(
                    Timer::after(SLOW_BLINK),
                    BSOD.wait(),
                    LOG_NOTIFY.wait(),
                    mode_rcv.changed(),
                )
                .await
                {
                    Either4::First(_) => {
                        led_on = !led_on;
                        if led_on {
                            led.set_high();
                        } else {
                            led.set_low();
                        }
                    }
                    Either4::Second(_) => {
                        state = LedState::Fatal;
                    }
                    Either4::Third(_) => {
                        state = LedState::ErrorBurst(6);
                    }
                    Either4::Fourth(mode) => match mode {
                        Mode::Rx | Mode::Tx | Mode::StandBy | Mode::WarmUp => {
                            led.set_low();
                            led_on = false;
                            state = LedState::Normal;
                        }
                        Mode::Booting => {}
                    },
                }
            }
            LedState::Normal => {
                match embassy_futures::select::select3(
                    BSOD.wait(),
                    LOG_NOTIFY.wait(),
                    mode_rcv.changed(),
                )
                .await
                {
                    embassy_futures::select::Either3::First(_) => {
                        state = LedState::Fatal;
                    }
                    embassy_futures::select::Either3::Second(_) => {
                        state = LedState::ErrorBurst(6);
                    }
                    embassy_futures::select::Either3::Third(mode) => match mode {
                        Mode::Booting | Mode::WarmUp => {
                            led.set_high();
                            led_on = true;
                            state = LedState::Booting;
                        }
                        Mode::StandBy | Mode::Rx | Mode::Tx => {}
                    },
                }
            }
            LedState::ErrorBurst(remaining) => {
                if remaining == 0 {
                    if led_on {
                        led.set_low();
                        led_on = false;
                    }
                    state = LedState::Normal;
                    continue;
                }
                led_on = !led_on;
                if led_on {
                    led.set_high();
                } else {
                    led.set_low();
                }
                match embassy_futures::select::select(Timer::after(FAST_BLINK), BSOD.wait()).await {
                    embassy_futures::select::Either::First(_) => {
                        state = LedState::ErrorBurst(remaining - 1);
                    }
                    embassy_futures::select::Either::Second(_) => {
                        state = LedState::Fatal;
                    }
                }
            }
            LedState::Fatal => {
                led_on = !led_on;
                if led_on {
                    led.set_high();
                } else {
                    led.set_low();
                }
                Timer::after(FAST_BLINK).await;
            }
        }
    }
}
