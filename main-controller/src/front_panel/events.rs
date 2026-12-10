use common::PlatformMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_sync::watch::Watch;

use crate::front_panel::types::{ButtonFunction, EncoderFunction};

pub static HEADPHONES_CONNECTED: Watch<PlatformMutex, bool, 2> = Watch::new();

pub static POWER_ENCODER_MIC_MODE: Watch<PlatformMutex, bool, 4> = Watch::new();

pub struct PowerEncoderMode;

impl PowerEncoderMode {
    pub fn toggle_mic() -> bool {
        let cur = POWER_ENCODER_MIC_MODE.try_get().unwrap_or(false);
        let next = !cur;
        POWER_ENCODER_MIC_MODE.sender().send(next);
        next
    }

    pub fn is_mic() -> bool {
        POWER_ENCODER_MIC_MODE.try_get().unwrap_or(false)
    }
}

#[derive(Debug, Clone, Copy)]
pub enum ButtonEvent {
    Press(ButtonFunction),
    Release(ButtonFunction),
    PressUp(ButtonFunction),
    PressDown(ButtonFunction),
}

#[derive(Debug, Clone, Copy)]
pub struct EncoderEvent {
    pub function: EncoderFunction,
    pub delta: i8,
}

pub static BUTTON_EVENTS: Channel<PlatformMutex, ButtonEvent, 16> = Channel::new();

pub static ENCODER_EVENTS: Channel<PlatformMutex, EncoderEvent, 16> = Channel::new();

pub static MENU_ENCODER_EVENTS: Watch<PlatformMutex, i8, 2> = Watch::new();

pub static FRONT_PANEL_AUDIO_SAI_GO: Signal<PlatformMutex, ()> = Signal::new();

pub static WM8940_CODEC_READY: Signal<PlatformMutex, bool> = Signal::new();

pub static MENU_CMD_QUEUE: Channel<PlatformMutex, common::protocol_types::MenuCommand, 8> =
    Channel::new();

pub static FW_UI_QUEUE: Channel<PlatformMutex, common::protocol_types::FwUiCommand, 4> =
    Channel::new();

#[derive(Debug, Clone, Copy)]
pub enum CursorCommand {
    OkPress,
    OkRelease,
    Cancel,
}

pub static CURSOR_CMD: Channel<PlatformMutex, CursorCommand, 8> = Channel::new();

#[derive(Debug, Clone, Copy)]
pub struct CursorState {
    pub index: u8,
    pub editing: bool,
}

pub static CURSOR_STATE: Watch<PlatformMutex, CursorState, 2> = Watch::new();
