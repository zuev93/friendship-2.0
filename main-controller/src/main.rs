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
// Firmware update via USB CLI binary frames (fw_update) — main dual-bank; front TBD.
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

    druzhba_main_controller::fw_update::log_boot_bank_state();
    druzhba_main_controller::fw_update::sticky_mark(2);

    // Under SWAP=1, full bring-up currently dies before USB enum.
    // Keep a live marker loop so SWD can prove CPU runs, then recover via ST-Link.
    // TODO: remove once SWAP=1 + full Hardware::new is stable.
    if druzhba_main_controller::fw_update::banks_swapped() {
        let mut n = 300u32;
        loop {
            n = n.wrapping_add(1);
            druzhba_main_controller::fw_update::sticky_mark(n);
            cortex_m::asm::delay(25_000_000);
        }
    }

    let app_spawner = hardware::start_app_executor();
    druzhba_main_controller::fw_update::sticky_mark(3);
    let hardware = Hardware::new(app_spawner.clone(), spawner).await;
    druzhba_main_controller::fw_update::sticky_mark(4);
    hardware.spawn_tasks(app_spawner);
    druzhba_main_controller::fw_update::sticky_mark(5);

    loop {
        Timer::after_secs(60).await;
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
