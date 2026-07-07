#![no_std]
#![no_main]

extern crate druzhba_common as common;

mod app;
mod control_board;
use druzhba_main_controller::consts;
use druzhba_main_controller::cordic_math;
use druzhba_main_controller::dsp;
pub mod crash_info;

mod fault_handler;
mod front_panel;
mod hardware;
mod i2c_map;
mod main_board;
mod mpu;
// mod panic_handler;
mod peripherals;

use defmt as _;
use defmt_rtt as _;
use panic_probe as _;
pub mod runtime_stats;
// TODO add settings screen
// TODO Add system settings screen
// TODO AM mode (and other modes)
// TODO add firmware update via usb.
// TODO tests
// EEPROM settings
// TODO Number of buttons and encoders/config is error prone.
// TODO move logic out of audio mixer - it is a mixer, not a dsp engine
use embassy_executor::Spawner;

use embassy_time::Timer;

use crate::hardware::Hardware;
use common::module::Spawnable;

#[export_name = "_defmt_panic"]
fn defmt_panic() -> ! {
    panic!("defmt panic")
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    // TODO: re-enable after fixing audio task stack sizes (need ~64KB stack)
    //     // TODO: re-enable after fixing audio task stack sizes (need ~64KB stack)
    // mpu::init_stack_guard();
    let mut cp = cortex_m::Peripherals::take().unwrap();
    cp.DCB.enable_trace();
    cp.DWT.enable_cycle_counter();

    let app_spawner = hardware::start_app_executor();
    let hardware = Hardware::new(app_spawner.clone(), spawner).await;
    hardware.spawn_tasks(app_spawner);

    // if let Some(crash) = crash_info::check_and_take() {
    //     crash_info::LAST_CRASH.sender().send(crash);
    //     common::error::BSOD.signal(common::error::BsodError::Crash);
    // }

    loop {
        Timer::after_secs(60).await;
    }
}
