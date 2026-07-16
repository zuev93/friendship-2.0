use druzhba_common::PlatformMutex;
use embassy_sync::channel::Channel;
use embassy_sync::watch::Watch;
use heapless::String;

pub use druzhba_common::protocol_types::MenuCommand;

pub static MENU_EVENTS: Channel<PlatformMutex, MenuCommand, 8> = Channel::new();

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuItemTone {
    Normal,
    Warn,
    Error,
    Bsod,
}

#[derive(Clone)]
pub struct MenuItemView {
    pub label: &'static str,
    pub value: String<40>,
    pub is_submenu: bool,
    pub tone: MenuItemTone,
}

impl MenuItemView {
    pub fn normal(label: &'static str, value: String<40>, is_submenu: bool) -> Self {
        Self {
            label,
            value,
            is_submenu,
            tone: MenuItemTone::Normal,
        }
    }
}

pub struct MenuScreen {
    pub title: &'static str,
    pub items: heapless::Vec<MenuItemView, 16>,
    pub cursor: u8,
    pub active: bool,
}

impl Clone for MenuScreen {
    fn clone(&self) -> Self {
        let mut items = heapless::Vec::new();
        for item in &self.items {
            if items.push(item.clone()).is_err() {
                break;
            }
        }
        Self {
            title: self.title,
            items,
            cursor: self.cursor,
            active: self.active,
        }
    }
}

pub type MenuScreenSignal = Watch<PlatformMutex, MenuScreen, 2>;
