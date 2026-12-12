use crate::runtime_stats::TaskId;
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, Either};

use druzhba_front_panel_controller::state::error_log::ErrorLog;
use druzhba_front_panel_controller::state::input::{PowerMenuDataSignal, RadioStateSignal};
use druzhba_front_panel_controller::state::output::{MenuStateEvent, OutputEvent, OUTPUT_EVENTS};
use druzhba_front_panel_controller::state::menu::{MenuCommand, MenuScreenSignal, MENU_EVENTS};
use druzhba_front_panel_controller::state::menu_model::{
    MenuItemKind, MenuState, build_error_log_screen, build_power_screen, build_screen,
    current_items, is_power_submenu,
};

pub fn spawn_tasks(
    spawner: SendSpawner,
    menu_screen_signal: &'static MenuScreenSignal,
    error_log: &'static ErrorLog,
    power_menu_data: &'static PowerMenuDataSignal,
    radio_state: &'static RadioStateSignal,
) {
    spawner.spawn(menu_task(menu_screen_signal, error_log, power_menu_data, radio_state).unwrap());
}

#[druzhba_macros::instrumented(TaskId::Menu)]
#[embassy_executor::task]
async fn menu_task(
    menu_screen_signal: &'static MenuScreenSignal,
    error_log: &'static ErrorLog,
    power_menu_data: &'static PowerMenuDataSignal,
    radio_state: &'static RadioStateSignal,
) {
    let mut state = MenuState::new();
    let mut last_power_data = None;
    let mut power_rx = power_menu_data.receiver().unwrap();

    loop {
        let event = select(MENU_EVENTS.receive(), power_rx.changed()).await;

        match event {
            Either::First(menu_cmd) => {
                let was_active = state.active;
                let changed = match menu_cmd {
                    MenuCommand::Ok => {
                        if !state.active {
                            state.active = true;
                            state.cursor = 0;
                            state.path.clear();
                            state.in_error_log = false;
                        } else if !state.in_error_log {
                            let items = current_items(&state.path);
                            if let Some(item) = items.get(state.cursor as usize) {
                                match item.kind {
                                    MenuItemKind::Submenu(_) => {
                                        let _ = state.path.push(state.cursor);
                                        state.cursor = 0;
                                    }
                                    MenuItemKind::ErrorLog => {
                                        state.in_error_log = true;
                                        state.cursor = 0;
                                    }
                                    MenuItemKind::Setting(setting) => {
                                        if setting.step() {
                                            // Wake every screen so it repaints in the new theme.
                                            if let Some(s) = radio_state.try_get() {
                                                radio_state.sender().send(s);
                                            }
                                        }
                                    }
                                    MenuItemKind::Info(_) | MenuItemKind::PowerLine(_) => {}
                                }
                            }
                        }
                        true
                    }
                    MenuCommand::Cancel => {
                        if !state.active {
                            false
                        } else if state.in_error_log {
                            state.in_error_log = false;
                            true
                        } else if state.path.is_empty() {
                            state.active = false;
                            true
                        } else {
                            state.cursor = state.path.pop().unwrap_or(0);
                            true
                        }
                    }
                    MenuCommand::Scroll(delta) => {
                        if !state.active {
                            false
                        } else {
                            let items = current_items(&state.path);
                            let count = items.len() as u8;
                            if count == 0 {
                                false
                            } else {
                                let new_cursor = state.cursor as i8 + delta;
                                if new_cursor < 0 {
                                    state.cursor = 0;
                                } else if new_cursor >= count as i8 {
                                    state.cursor = count - 1;
                                } else {
                                    state.cursor = new_cursor as u8;
                                }
                                true
                            }
                        }
                    }
                };

                if state.active != was_active {
                    // Main mirrors this to know when MULTI leaves the menu.
                    OUTPUT_EVENTS
                        .send(OutputEvent::MenuState(MenuStateEvent { open: state.active }))
                        .await;
                }
                if changed {
                    if state.in_error_log {
                        let mut entries = [druzhba_common::log::LogRecord::new(
                            druzhba_common::log::Severity::Warn,
                            druzhba_common::log::Source::Front,
                            "",
                            0,
                            "",
                        ); 16];
                        let count = error_log.recent(&mut entries).await;
                        menu_screen_signal
                            .sender()
                            .send(build_error_log_screen(&state, &entries[..count]));
                    } else if is_power_submenu(&state.path) {
                        menu_screen_signal.sender().send(build_power_screen(
                            &state,
                            last_power_data.unwrap_or_default(),
                        ));
                    } else {
                        menu_screen_signal
                            .sender()
                            .send(build_screen(&state, error_log.total()));
                    }
                }
            }
            Either::Second(data) => {
                last_power_data = Some(data);
                if state.active && is_power_submenu(&state.path) {
                    menu_screen_signal.sender().send(build_power_screen(
                        &state,
                        last_power_data.unwrap_or_default(),
                    ));
                }
            }
        }
    }
}
