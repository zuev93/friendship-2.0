use common::PlatformMutex;
use embassy_sync::{signal::Signal, watch::Watch};

use crate::consts::ADC_BUFFER_SIZE;
use crate::main_board::types::RssiDbm;

pub static CURRENT_RSSI1: Watch<PlatformMutex, RssiDbm, 2> = Watch::new();
pub static CURRENT_RSSI2: Watch<PlatformMutex, RssiDbm, 6> = Watch::new();
pub static AUDIO_RX_BUFFER: Watch<PlatformMutex, [u32; ADC_BUFFER_SIZE], 2> = Watch::new();
#[allow(dead_code)]
pub static AUDIO_BUFFER_TX: Watch<PlatformMutex, [u32; ADC_BUFFER_SIZE], 2> = Watch::new();

pub static MIXER_READY: Signal<PlatformMutex, ()> = Signal::new();
pub static CRYSTAL_FILTER_READY: Signal<PlatformMutex, ()> = Signal::new();
pub static IF_AMPLIFIER_READY: Signal<PlatformMutex, ()> = Signal::new();
