use druzhba_common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, Either};
use embassy_sync::mutex::Mutex;

use crate::hardware::Displays;
use druzhba_front_panel_controller::state::error_log::ErrorLog;
use druzhba_front_panel_controller::state::input::RadioStateSignal;
use druzhba_front_panel_controller::state::menu::MenuScreenSignal;
use druzhba_front_panel_controller::ui;

pub fn spawn_tasks(
    spawner: SendSpawner,
    displays: &'static Mutex<PlatformMutex, Displays>,
    radio_state_signal: &'static RadioStateSignal,
    menu_screen_signal: &'static MenuScreenSignal,
    error_log: &'static ErrorLog,
    display_index: usize,
) {
    spawner.spawn(
        render_main_task(
            displays,
            radio_state_signal,
            menu_screen_signal,
            error_log,
            display_index,
        )
        .unwrap(),
    );
}

#[embassy_executor::task]
async fn render_main_task(
    displays: &'static Mutex<PlatformMutex, Displays>,
    radio_state_signal: &'static RadioStateSignal,
    menu_screen_signal: &'static MenuScreenSignal,
    error_log: &'static ErrorLog,
    display_index: usize,
) {
    let mut menu_active = false;
    let mut last_radio_state = None;

    let mut radio_rx = radio_state_signal.receiver().unwrap();
    let mut menu_rx = menu_screen_signal.receiver().unwrap();
    loop {
        match select(radio_rx.changed(), menu_rx.changed()).await {
            Either::First(state) => {
                last_radio_state = Some(state);
                if menu_active {
                    continue;
                }
                let error_count = error_log.total();
                let mut d = displays.lock().await;
                let display = &mut d.displays[display_index];
                ui::main_screen::render(&mut display.fb, &state, error_count);
                let front = display.fb.swap();
                if display.driver.draw(front).await.is_ok() {
                    display.count_frame();
                }
            }
            Either::Second(menu) => {
                menu_active = menu.active;
                let mut d = displays.lock().await;
                let display = &mut d.displays[display_index];
                if menu.active {
                    ui::menu_screen::render(&mut display.fb, &menu);
                } else if let Some(state) = &last_radio_state {
                    let error_count = error_log.total();
                    ui::main_screen::render(&mut display.fb, state, error_count);
                } else {
                    continue;
                }
                let front = display.fb.swap();
                if display.driver.draw(front).await.is_ok() {
                    display.count_frame();
                }
            }
        }
    }
}
