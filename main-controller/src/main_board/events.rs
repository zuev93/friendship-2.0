use common::PlatformMutex;
use embassy_sync::signal::Signal;
use embassy_sync::watch::Watch;

use crate::main_board::types::RssiDbm;

pub static CURRENT_RSSI1: Watch<PlatformMutex, RssiDbm, 2> = Watch::new();
pub static CURRENT_RSSI2: Watch<PlatformMutex, RssiDbm, 6> = Watch::new();
pub static AUDIO_PANEL_SAI_GO: Signal<PlatformMutex, ()> = Signal::new();
