use druzhba_common::drivers::wm8940::{Register, Wm8940};
use druzhba_common::error::error;
use embassy_executor::SendSpawner;
use embassy_stm32::i2c::{self, I2c};
use embassy_stm32::mode;

use druzhba_front_panel_controller::state::input::{Mode, RadioStateSignal, Wm8940Signal};

pub fn spawn_tasks(
    spawner: SendSpawner,
    wm8940: Wm8940<I2c<'static, mode::Async, i2c::Master>>,
    wm8940_signal: &'static Wm8940Signal,
    radio_state_signal: &'static RadioStateSignal,
) {
    spawner.spawn(wm8940_task(wm8940, wm8940_signal, radio_state_signal).unwrap());
}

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
            Mode::WarmUp | Mode::Rx | Mode::Tx => {
                if !is_initialized {
                    match wm8940.init().await {
                        Ok(_) => {
                            is_initialized = true;
                        }
                        Err(e) => {
                            defmt::error!("WM8940: init failed: {:?}", e);
                            error("WM8940: init failed").await;
                            continue;
                        }
                    }
                }

                let config = wm8940_signal.wait().await;

                if config.enable {
                    if let Err(e) = wm8940
                        .set_volume(Register::DacVolume, config.dac_volume)
                        .await
                    {
                        defmt::error!("WM8940: dac_volume failed: {:?}", e);
                        error("WM8940: dac_volume failed").await
                    }
                    if let Err(e) = wm8940
                        .set_volume(Register::AdcVolume, config.adc_volume)
                        .await
                    {
                        defmt::error!("WM8940: adc_volume failed: {:?}", e);
                        error("WM8940: adc_volume failed").await;
                    }
                } else {
                    defmt::info!("WM8940: powering down");
                    if let Err(e) = wm8940.power_down().await {
                        defmt::error!("WM8940: power_down failed: {:?}", e);
                        error("WM8940: power_down failed").await;
                    }
                }
            }
            Mode::StandBy | Mode::Booting => {
                if is_initialized {
                    if let Err(e) = wm8940.power_down().await {
                        defmt::error!("WM8940: power_down failed: {:?}", e);
                        error("WM8940: power_down failed").await;
                    }
                    is_initialized = false;
                }
            }
        }
    }
}
