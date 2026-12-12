#![no_std]
#![no_main]

mod boot_guard;
mod constants;
mod fw_update;
mod hardware;
mod runtime_stats;
mod tasks;

use defmt as _;
use defmt_rtt as _;
use druzhba_front_panel_controller::state::input::InputState;
use embassy_executor::Spawner;
use embassy_time::Timer;
use panic_probe as _;
use static_cell::StaticCell;

static INPUT_STATE: StaticCell<InputState> = StaticCell::new();

#[cortex_m_rt::pre_init]
unsafe fn boot_trial_step() {
    boot_guard::BootGuard::pre_init_step();
}

#[cortex_m_rt::exception]
unsafe fn NonMaskableInt() {
    boot_guard::BootGuard::on_nmi()
}

#[export_name = "_defmt_panic"]
fn defmt_panic() -> ! {
    panic!("defmt panic")
}

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    druzhba_common::log::init_source(druzhba_common::log::Source::Front);
    druzhba_common::log_info!(mod: "Boot", "HELLO WORLD - STARTING");

    boot_guard::BootGuard::run_at_boot();

    let input_state = INPUT_STATE.init(InputState::new());

    let hw = hardware::init();

    let spawner_high = hw.spawner_high;
    let spawner_ui = hw.spawner_ui;

    tasks::monitor::spawn_tasks(spawner_high);
    tasks::buttons::spawn_tasks(spawner_high, hw.buttons, hw.icom_up_down);
    tasks::encoders::spawn_tasks(spawner_high, hw.qei_encoders, hw.software_encoders);
    tasks::leds::spawn_tasks(spawner_high, hw.leds, &input_state.leds);
    tasks::headphones_detect::spawn_tasks(spawner_high, hw.headphones_detect);
    tasks::mic_codec::spawn_tasks(
        spawner_high,
        hw.mic_codec,
        &input_state.wm8940,
        &input_state.radio_state,
    );
    tasks::spi_link::spawn_tasks(spawner_high, hw.spi_link, input_state);
    tasks::displays::spawn_tasks(spawner_high, hw.displays, &input_state.radio_state);

    tasks::menu::spawn_tasks(
        spawner_ui,
        &input_state.menu_screen,
        &input_state.error_log,
        &input_state.power_menu_data,
        &input_state.radio_state,
    );
    tasks::render_meter::spawn_tasks(
        spawner_ui,
        hw.displays,
        &input_state.radio_state,
        &input_state.fw_ui,
        0,
    );
    tasks::render_spectrum::spawn_tasks(
        spawner_ui,
        hw.displays,
        &input_state.waterfall_line,
        &input_state.radio_state,
        &input_state.fw_ui,
        2,
    );
    tasks::render_main::spawn_tasks(
        spawner_ui,
        hw.displays,
        &input_state.radio_state,
        &input_state.menu_screen,
        &input_state.error_log,
        &input_state.fw_ui,
        1,
    );
    tasks::error_display::spawn_tasks(
        spawner_ui,
        hw.displays,
        &input_state.fatal,
        &input_state.error_log,
    );
    tasks::fps_task::spawn_tasks(spawner_ui);

    loop {
        Timer::after_secs(60).await;
    }
}
