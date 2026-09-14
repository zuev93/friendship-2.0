use crate::runtime_stats::TaskId;
use druzhba_common::drivers::wm8940::{Wm8940, Wm8940Config};
use druzhba_common::protocol_types::Wm8940StatusEvent;
use embassy_executor::SendSpawner;
use embassy_stm32::i2c::{self, I2c};
use embassy_stm32::mode;

use druzhba_front_panel_controller::state::input::{Mode, RadioStateSignal, Wm8940Signal};
use druzhba_front_panel_controller::state::output::{OutputEvent, OUTPUT_EVENTS};

pub fn spawn_tasks(
    spawner: SendSpawner,
    wm8940: Wm8940<I2c<'static, mode::Async, i2c::Master>>,
    wm8940_signal: &'static Wm8940Signal,
    radio_state_signal: &'static RadioStateSignal,
) {
    spawner.spawn(wm8940_task(wm8940, wm8940_signal, radio_state_signal).unwrap());
}

#[druzhba_macros::instrumented(TaskId::Wm8940)]
#[embassy_executor::task]
async fn wm8940_task(
    mut wm8940: Wm8940<I2c<'static, mode::Async, i2c::Master>>,
    wm8940_signal: &'static Wm8940Signal,
    radio_state_signal: &'static RadioStateSignal,
) {
    let mut is_initialized = false;
    let mut radio_rx = radio_state_signal.receiver().unwrap();

    loop {
        let state = radio_rx.changed().await;

        match state.mode {
            Mode::WarmUp | Mode::Rx | Mode::Tx | Mode::CoolDown => {
                if !is_initialized {
                    match wm8940.init().await {
                        Ok(_) => {
                            is_initialized = true;
                            druzhba_common::log_info!(mod: "WM8940", "init success");
                            OUTPUT_EVENTS
                                .send(OutputEvent::Wm8940Status(Wm8940StatusEvent {
                                    ready: true,
                                }))
                                .await;
                        }
                        Err(_e) => {
                            druzhba_common::log_error!(mod: "WM8940", "init failed");
                            OUTPUT_EVENTS
                                .send(OutputEvent::Wm8940Status(Wm8940StatusEvent {
                                    ready: false,
                                }))
                                .await;
                            continue;
                        }
                    }
                }

                let config = wm8940_signal.wait().await;

                if config.enable {
                    let cfg = Wm8940Config {
                        dac_volume: config.dac_volume,
                        adc_volume: config.adc_volume,
                        pga_vol: config.pga_vol,
                        pga_boost: config.pga_boost,
                    };
                    if let Err(_e) = wm8940.apply_config(&cfg).await {
                        druzhba_common::log_error!(mod: "WM8940", "apply_config failed");
                    }
                } else {
                    druzhba_common::log_info!(mod: "WM8940", "powering down");
                    if let Err(_e) = wm8940.power_down().await {
                        druzhba_common::log_error!(mod: "WM8940", "power_down failed");
                    }
                    is_initialized = false;
                    OUTPUT_EVENTS
                        .send(OutputEvent::Wm8940Status(Wm8940StatusEvent {
                            ready: false,
                        }))
                        .await;
                }
            }
            Mode::StandBy | Mode::Booting => {
                if is_initialized {
                    if let Err(_e) = wm8940.power_down().await {
                        druzhba_common::log_error!(mod: "WM8940", "power_down failed");
                    }
                    is_initialized = false;
                    OUTPUT_EVENTS
                        .send(OutputEvent::Wm8940Status(Wm8940StatusEvent {
                            ready: false,
                        }))
                        .await;
                }
            }
        }
    }
}
