use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;

use crate::PlatformMutex;

#[derive(Clone, Copy, PartialEq)]
pub enum BsodError {
    FrontPanelInitFailed,
    DisplayInitFailed,
    MainBoardInitFailed,
    PowerInitFailed,
    Crash,
}

pub static BSOD: Signal<PlatformMutex, BsodError> = Signal::new();

pub static ERROR_MESSAGES: Channel<PlatformMutex, &'static str, 16> = Channel::new();

pub async fn error(message: &'static str) {
    defmt::error!("Error {}", message);
    ERROR_MESSAGES.send(message).await;
}

pub async fn error_with_cause<E: defmt::Format>(message: &'static str, cause: E) {
    defmt::error!("{}: {:?}", message, cause);
    ERROR_MESSAGES.send(message).await;
}
