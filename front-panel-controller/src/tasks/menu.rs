use core::fmt::Write;
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, Either};
use heapless::String;

use druzhba_common::protocol_types::PowerMenuData;
use druzhba_front_panel_controller::state::error_log::ErrorLog;
use druzhba_front_panel_controller::state::input::PowerMenuDataSignal;
use druzhba_front_panel_controller::state::menu::{
    MenuCommand, MenuItemView, MenuScreen, MenuScreenSignal, MENU_EVENTS,
};

struct MenuItem {
    label: &'static str,
    kind: MenuItemKind,
}

#[derive(Clone, Copy)]
enum MenuItemKind {
    Submenu(&'static [MenuItem]),
    Info(&'static str),
    ErrorLog,
    PowerLine(PowerLineKind),
}

#[derive(Clone, Copy)]
enum PowerLineKind {
    PdProfile,
    Vbus,
    Pa,
    Rail3v3,
}

static ROOT_ITEMS: &[MenuItem] = &[
    MenuItem {
        label: "Radio Info",
        kind: MenuItemKind::Submenu(&[
            MenuItem {
                label: "Frequency",
                kind: MenuItemKind::Info(""),
            },
            MenuItem {
                label: "Mode",
                kind: MenuItemKind::Info(""),
            },
            MenuItem {
                label: "Band",
                kind: MenuItemKind::Info(""),
            },
        ]),
    },
    MenuItem {
        label: "Power Info",
        kind: MenuItemKind::Submenu(&[
            MenuItem {
                label: "PD Profile",
                kind: MenuItemKind::PowerLine(PowerLineKind::PdProfile),
            },
            MenuItem {
                label: "VBUS",
                kind: MenuItemKind::PowerLine(PowerLineKind::Vbus),
            },
            MenuItem {
                label: "PA",
                kind: MenuItemKind::PowerLine(PowerLineKind::Pa),
            },
            MenuItem {
                label: "3V3 Rail",
                kind: MenuItemKind::PowerLine(PowerLineKind::Rail3v3),
            },
        ]),
    },
    MenuItem {
        label: "Hardware",
        kind: MenuItemKind::Submenu(&[MenuItem {
            label: "FW Version",
            kind: MenuItemKind::Info("0.1.0"),
        }]),
    },
    MenuItem {
        label: "Error Log",
        kind: MenuItemKind::ErrorLog,
    },
];

struct MenuState {
    active: bool,
    path: heapless::Vec<u8, 4>,
    cursor: u8,
    in_error_log: bool,
}

impl MenuState {
    const fn new() -> Self {
        Self {
            active: false,
            path: heapless::Vec::new(),
            cursor: 0,
            in_error_log: false,
        }
    }
}

fn current_items(path: &heapless::Vec<u8, 4>) -> &'static [MenuItem] {
    let mut items: &[MenuItem] = ROOT_ITEMS;
    let mut i = 0;
    while i < path.len() {
        let idx = path[i] as usize;
        match &items[idx].kind {
            MenuItemKind::Submenu(sub) => items = sub,
            MenuItemKind::Info(_) | MenuItemKind::ErrorLog | MenuItemKind::PowerLine(_) => break,
        }
        i += 1;
    }
    items
}

fn current_title(path: &heapless::Vec<u8, 4>) -> &'static str {
    if path.is_empty() {
        return "Menu";
    }
    let mut items: &[MenuItem] = ROOT_ITEMS;
    let mut title = "Menu";
    let mut i = 0;
    while i < path.len() {
        let idx = path[i] as usize;
        title = items[idx].label;
        match &items[idx].kind {
            MenuItemKind::Submenu(sub) => items = sub,
            MenuItemKind::Info(_) | MenuItemKind::ErrorLog | MenuItemKind::PowerLine(_) => break,
        }
        i += 1;
    }
    title
}

fn is_power_submenu(path: &heapless::Vec<u8, 4>) -> bool {
    path.len() == 1 && path[0] == 1
}

fn format_power_line(data: &PowerMenuData, kind: PowerLineKind) -> String<16> {
    let (voltage_mv, current_ma, power_mw) = match kind {
        PowerLineKind::PdProfile => (data.pd_voltage_mv, data.pd_current_ma, data.pd_power_mw),
        PowerLineKind::Vbus => (
            data.vbus_voltage_mv,
            data.vbus_current_ma as u32,
            data.vbus_power_mw,
        ),
        PowerLineKind::Pa => (
            data.pa_voltage_mv,
            data.pa_current_ma as u32,
            data.pa_power_mw,
        ),
        PowerLineKind::Rail3v3 => (
            data.rail_3v3_voltage_mv,
            data.rail_3v3_current_ma as u32,
            data.rail_3v3_power_mw,
        ),
    };

    let voltage_v = voltage_mv as f32 / 1000.0;
    let current_a = current_ma as f32 / 1000.0;
    let power_w = power_mw as f32 / 1000.0;

    let mut s = String::new();
    let _ = write!(s, "{:.1}V {:.2}A {:.1}W", voltage_v, current_a, power_w);
    s
}

async fn build_power_screen(state: &MenuState, data: PowerMenuData) -> MenuScreen {
    let items = current_items(&state.path);
    let title = current_title(&state.path);

    let mut views = heapless::Vec::new();
    for item in items {
        let value = match &item.kind {
            MenuItemKind::PowerLine(kind) => format_power_line(&data, *kind),
            _ => String::new(),
        };
        let _ = views.push(MenuItemView {
            label: item.label,
            value,
            is_submenu: false,
        });
    }

    MenuScreen {
        title,
        items: views,
        cursor: state.cursor,
        active: state.active,
    }
}

async fn build_screen(state: &MenuState, error_log: &ErrorLog) -> MenuScreen {
    let items = current_items(&state.path);
    let title = current_title(&state.path);

    if state.in_error_log {
        return build_error_log_screen(state, error_log).await;
    }

    let mut views = heapless::Vec::new();
    for item in items {
        let is_submenu = matches!(item.kind, MenuItemKind::Submenu(_) | MenuItemKind::ErrorLog);
        let value = match &item.kind {
            MenuItemKind::Info(v) => String::try_from(*v).unwrap_or_default(),
            MenuItemKind::Submenu(_) => String::new(),
            MenuItemKind::ErrorLog => {
                let mut s = String::new();
                let _ = write!(s, "{}", error_log.total());
                s
            }
            MenuItemKind::PowerLine(_) => String::new(),
        };
        let _ = views.push(MenuItemView {
            label: item.label,
            value,
            is_submenu,
        });
    }

    MenuScreen {
        title,
        items: views,
        cursor: state.cursor,
        active: state.active,
    }
}

async fn build_error_log_screen(state: &MenuState, error_log: &ErrorLog) -> MenuScreen {
    let mut entries = [""; 16];
    let count = error_log.recent(&mut entries).await;

    let mut views = heapless::Vec::new();
    if count == 0 {
        let _ = views.push(MenuItemView {
            label: "No errors",
            value: String::new(),
            is_submenu: false,
        });
    } else {
        for entry in entries[..count].iter().rev() {
            let _ = views.push(MenuItemView {
                label: entry,
                value: String::new(),
                is_submenu: false,
            });
        }
    }

    MenuScreen {
        title: "Error Log",
        items: views,
        cursor: state.cursor,
        active: state.active,
    }
}

pub fn spawn_tasks(
    spawner: SendSpawner,
    menu_screen_signal: &'static MenuScreenSignal,
    error_log: &'static ErrorLog,
    power_menu_data: &'static PowerMenuDataSignal,
) {
    spawner.spawn(menu_task(menu_screen_signal, error_log, power_menu_data).unwrap());
}

#[embassy_executor::task]
async fn menu_task(
    menu_screen_signal: &'static MenuScreenSignal,
    error_log: &'static ErrorLog,
    power_menu_data: &'static PowerMenuDataSignal,
) {
    let mut state = MenuState::new();
    let mut last_power_data = None;
    let mut power_rx = power_menu_data.receiver().unwrap();

    loop {
        let event = select(MENU_EVENTS.receive(), power_rx.changed()).await;

        match event {
            Either::First(menu_cmd) => {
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

                if changed {
                    if is_power_submenu(&state.path) {
                        menu_screen_signal.sender().send(
                            build_power_screen(&state, last_power_data.unwrap_or_default()).await,
                        );
                    } else {
                        menu_screen_signal
                            .sender()
                            .send(build_screen(&state, error_log).await);
                    }
                }
            }
            Either::Second(data) => {
                last_power_data = Some(data);
                if state.active && is_power_submenu(&state.path) {
                    menu_screen_signal.sender().send(
                        build_power_screen(&state, last_power_data.unwrap_or_default()).await,
                    );
                }
            }
        }
    }
}
