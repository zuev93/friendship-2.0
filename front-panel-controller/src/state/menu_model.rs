use core::fmt::Write;
use heapless::String;

use druzhba_common::protocol_types::PowerMenuData;

use super::menu::{MenuItemView, MenuScreen};

pub struct MenuItem {
    pub label: &'static str,
    pub kind: MenuItemKind,
}

#[derive(Clone, Copy)]
pub enum MenuItemKind {
    Submenu(&'static [MenuItem]),
    Info(&'static str),
    ErrorLog,
    PowerLine(PowerLineKind),
}

#[derive(Clone, Copy)]
pub enum PowerLineKind {
    PdProfile,
    Vbus,
    Pa,
    Rail3v3,
}

pub static ROOT_ITEMS: &[MenuItem] = &[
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
            kind: MenuItemKind::Info(env!("FW_VERSION")),
        }]),
    },
    MenuItem {
        label: "Error Log",
        kind: MenuItemKind::ErrorLog,
    },
];

pub struct MenuState {
    pub active: bool,
    pub path: heapless::Vec<u8, 4>,
    pub cursor: u8,
    pub in_error_log: bool,
}

impl MenuState {
    pub const fn new() -> Self {
        Self {
            active: false,
            path: heapless::Vec::new(),
            cursor: 0,
            in_error_log: false,
        }
    }
}

pub fn current_items(path: &heapless::Vec<u8, 4>) -> &'static [MenuItem] {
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

pub fn current_title(path: &heapless::Vec<u8, 4>) -> &'static str {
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

pub fn is_power_submenu(path: &heapless::Vec<u8, 4>) -> bool {
    path.len() == 1 && path[0] == 1
}

pub fn format_power_line(data: &PowerMenuData, kind: PowerLineKind) -> String<40> {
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

    let mut s: String<40> = String::new();
    let _ = write!(s, "{:.1}V {:.2}A {:.1}W", voltage_v, current_a, power_w);
    s
}

pub fn build_power_screen(state: &MenuState, data: PowerMenuData) -> MenuScreen {
    let items = current_items(&state.path);
    let title = current_title(&state.path);

    let mut views = heapless::Vec::new();
    for item in items {
        let value = match &item.kind {
            MenuItemKind::PowerLine(kind) => format_power_line(&data, *kind),
            _ => String::new(),
        };
        let _ = views.push(MenuItemView::normal(item.label, value, false));
    }

    MenuScreen {
        title,
        items: views,
        cursor: state.cursor,
        active: state.active,
    }
}

pub fn build_screen(state: &MenuState, error_count: u32) -> MenuScreen {
    let items = current_items(&state.path);
    let title = current_title(&state.path);

    let mut views = heapless::Vec::new();
    for item in items {
        let is_submenu = matches!(item.kind, MenuItemKind::Submenu(_) | MenuItemKind::ErrorLog);
        let value = match &item.kind {
            MenuItemKind::Info(v) => String::try_from(*v).unwrap_or_default(),
            MenuItemKind::Submenu(_) => String::new(),
            MenuItemKind::ErrorLog => {
                let mut s = String::new();
                let _ = write!(s, "{}", error_count);
                s
            }
            MenuItemKind::PowerLine(_) => String::new(),
        };
        let tone = match &item.kind {
            MenuItemKind::ErrorLog if error_count > 0 => super::menu::MenuItemTone::Error,
            _ => super::menu::MenuItemTone::Normal,
        };
        let _ = views.push(MenuItemView {
            label: item.label,
            value,
            is_submenu,
            tone,
        });
    }

    MenuScreen {
        title,
        items: views,
        cursor: state.cursor,
        active: state.active,
    }
}

pub fn build_error_log_screen(
    state: &MenuState,
    entries: &[druzhba_common::log::LogRecord],
) -> MenuScreen {
    use super::menu::MenuItemTone;
    use druzhba_common::log::Severity;

    let mut views = heapless::Vec::new();
    if entries.is_empty() {
        let _ = views.push(MenuItemView::normal("No errors", String::new(), false));
    } else {
        for entry in entries.iter().rev() {
            let mut line: String<64> = String::new();
            entry.format_line(&mut line);
            let mut value: String<40> = String::new();
            let bytes = line.as_bytes();
            let n = bytes.len().min(40);
            for &b in &bytes[..n] {
                let _ = value.push(b as char);
            }
            let tone = match entry.severity {
                Severity::Warn => MenuItemTone::Warn,
                Severity::Error => MenuItemTone::Error,
                Severity::Bsod => MenuItemTone::Bsod,
            };
            let _ = views.push(MenuItemView {
                label: "",
                value,
                is_submenu: false,
                tone,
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
