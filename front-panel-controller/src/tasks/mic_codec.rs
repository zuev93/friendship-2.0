use crate::runtime_stats::TaskId;
use druzhba_common::protocol_types::Wm8940StatusEvent;
use embassy_executor::SendSpawner;

use crate::hardware::mic_codec::MicCodec;
use druzhba_front_panel_controller::state::input::{Mode, RadioStateSignal, Wm8940Signal};
use druzhba_front_panel_controller::state::output::{OutputEvent, OUTPUT_EVENTS};

pub fn spawn_tasks(
    spawner: SendSpawner,
    mic_codec: MicCodec,
    wm8940_signal: &'static Wm8940Signal,
    radio_state_signal: &'static RadioStateSignal,
) {
    spawner
        .spawn(mic_codec_task(mic_codec, wm8940_signal, radio_state_signal).unwrap());
}

#[druzhba_macros::instrumented(TaskId::Wm8940)]
#[embassy_executor::task]
async fn mic_codec_task(
    mut mic_codec: MicCodec,
    wm8940_signal: &'static Wm8940Signal,
    radio_state_signal: &'static RadioStateSignal,
) {
    let mut is_initialized = false;
    let mut radio_rx = radio_state_signal.receiver().unwrap();

    loop {
        let state = radio_rx.changed().await;

        match state.mode {
            Mode::WarmUp(_) | Mode::Rx | Mode::Tx | Mode::CoolDown | Mode::Degraded => {
                if !is_initialized {
                    match mic_codec.power_up().await {
                        Ok(_) => {
                            is_initialized = true;
                            druzhba_common::log_info!(mod: "MicCodec", "power_up ok");
                            OUTPUT_EVENTS
                                .send(OutputEvent::Wm8940Status(Wm8940StatusEvent {
                                    ready: true,
                                }))
                                .await;
                        }
                        Err(_e) => {
                            druzhba_common::log_error!(mod: "MicCodec", "power_up failed");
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
                    if let Err(_e) = mic_codec
                        .set_gains(config.mic_gain, config.dac_volume)
                        .await
                    {
                        druzhba_common::log_error!(mod: "MicCodec", "set_gains failed");
                    }
                } else {
                    druzhba_common::log_info!(mod: "MicCodec", "power_down");
                    if let Err(_e) = mic_codec.power_down().await {
                        druzhba_common::log_error!(mod: "MicCodec", "power_down failed");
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
                    if let Err(_e) = mic_codec.power_down().await {
                        druzhba_common::log_error!(mod: "MicCodec", "power_down failed");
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
