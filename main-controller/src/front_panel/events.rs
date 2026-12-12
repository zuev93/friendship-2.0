use common::PlatformMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_sync::watch::Watch;

use crate::front_panel::knobs::{Knob, KnobSnapshot};
use crate::front_panel::types::{ButtonFunction, EncoderFunction};

pub static HEADPHONES_CONNECTED: Watch<PlatformMutex, bool, 2> = Watch::new();

/// Push actions that change a knob's layer or switch; the encoder task owns the state.
#[derive(Debug, Clone, Copy)]
pub enum KnobCommand {
    ToggleAlt(Knob),
    ToggleMute,
    ToggleVfoLock,
    ToggleVfoStep,
}

pub static KNOB_CMD: Channel<PlatformMutex, KnobCommand, 8> = Channel::new();

pub static KNOB_STATE: Watch<PlatformMutex, KnobSnapshot, 2> = Watch::new();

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

/// MULTI (SW10 inner) detents. One consumer, the cursor task, routes each to
/// the cursor, an edit or the menu. A channel, not a watch: a watch kept only
/// the latest delta, and a second subscriber (the menu sender) turned the same
/// detent into a second menu scroll.
pub static MENU_ENCODER_EVENTS: Channel<PlatformMutex, i8, 16> = Channel::new();

pub static FRONT_PANEL_AUDIO_SAI_GO: Signal<PlatformMutex, ()> = Signal::new();

pub static WM8940_CODEC_READY: Signal<PlatformMutex, bool> = Signal::new();

pub static MENU_CMD_QUEUE: Channel<PlatformMutex, common::protocol_types::MenuCommand, 8> =
    Channel::new();

pub static FW_UI_QUEUE: Channel<PlatformMutex, common::protocol_types::FwUiCommand, 4> =
    Channel::new();

#[derive(Debug, Clone, Copy)]
pub enum CursorCommand {
    /// MULTI short push: browse -> edit, edit -> commit, menu -> enter item.
    Enter,
    /// MULTI long push: edit -> revert, browse -> home (then menu), menu -> up/close.
    Back,
    /// The front closed its menu.
    MenuClosed,
}

pub static CURSOR_CMD: Channel<PlatformMutex, CursorCommand, 8> = Channel::new();

#[derive(Debug, Clone, Copy)]
pub struct CursorState {
    pub index: u8,
    pub editing: bool,
}

pub static CURSOR_STATE: Watch<PlatformMutex, CursorState, 2> = Watch::new();
