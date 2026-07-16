#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(target_os = "none")]
use defmt as _;
#[cfg(target_os = "none")]
use defmt_rtt as _;
#[cfg(target_os = "none")]
use panic_probe as _;
// TODO add settings screen
// TODO Add system settings screen
// TODO AM mode (and other modes)
// TODO add firmware update via usb.
// TODO tests
// EEPROM settings
// TODO Number of buttons and encoders/config is error prone.
// TODO move logic out of audio mixer - it is a mixer, not a dsp engine

#[cfg(target_os = "none")]
use common::module::Spawnable;
#[cfg(target_os = "none")]
use druzhba_main_controller::hardware::{self, Hardware};
#[cfg(target_os = "none")]
use embassy_executor::Spawner;
#[cfg(target_os = "none")]
use embassy_time::Timer;

#[cfg(target_os = "none")]
#[export_name = "_defmt_panic"]
fn defmt_panic() -> ! {
    panic!("defmt panic")
}

#[cfg(target_os = "none")]
#[embassy_executor::main]
async fn main(spawner: Spawner) {
    // TODO: re-enable after fixing audio task stack sizes (need ~64KB stack)
    // druzhba_main_controller::mpu::init_stack_guard();
    let mut cp = cortex_m::Peripherals::take().unwrap();
    cp.DCB.enable_trace();
    cp.DWT.enable_cycle_counter();

    let app_spawner = hardware::start_app_executor();
    let hardware = Hardware::new(app_spawner.clone(), spawner).await;
    hardware.spawn_tasks(app_spawner);

    // if let Some(crash) = druzhba_main_controller::crash_info::check_and_take() {
    //     druzhba_main_controller::crash_info::LAST_CRASH.sender().send(crash);
    //     common::error::BSOD.signal(common::error::BsodError::Crash);
    // }

    loop {
        Timer::after_secs(60).await;
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
