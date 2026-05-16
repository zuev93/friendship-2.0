use common::PlatformMutex;
use embassy_sync::channel::Channel;
use embassy_sync::watch::Watch;

use crate::{
    consts::AUDIO_BUFFER_SIZE,
    front_panel::types::{ButtonFunction, EncoderFunction},
};

pub static HEADPHONES_CONNECTED: Watch<PlatformMutex, bool, 2> = Watch::new();

#[derive(Debug, Clone, Copy)]
pub enum ButtonEvent {
    Press(ButtonFunction),
    Release(ButtonFunction),
}

#[derive(Debug, Clone, Copy)]
pub struct EncoderEvent {
    pub function: EncoderFunction,
    pub delta: i8,
}

pub static BUTTON_EVENTS: Channel<PlatformMutex, ButtonEvent, 16> = Channel::new();

pub static ENCODER_EVENTS: Channel<PlatformMutex, EncoderEvent, 16> = Channel::new();

pub static MENU_ENCODER_EVENTS: Watch<PlatformMutex, i8, 2> = Watch::new();

pub static AUDIO_MIC_BUFFER: Watch<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], 2> = Watch::new();

pub static MENU_CMD_QUEUE: Channel<PlatformMutex, common::protocol_types::MenuCommand, 8> =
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
