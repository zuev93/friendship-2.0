use common::PlatformMutex;
use embassy_sync::watch::Watch;
use embassy_sync::signal::Signal;

#[path = "app/types.rs"]
pub mod types;

pub mod events {
    use super::types::*;
    use super::*;
    use crate::consts::{ADC_BUFFER_SIZE, AUDIO_BUFFER_SIZE};
    use crate::runtime_stats::RamStats;

    pub static MODE: Watch<PlatformMutex, Mode, 16> = Watch::new();
    pub static FREQUENCY: Watch<PlatformMutex, Frequency, 6> = Watch::new();
    pub static FILTER: Watch<PlatformMutex, FilterType, 4> = Watch::new();
    pub static TRANSMIT_MODE: Watch<PlatformMutex, TransmitMode, 6> = Watch::new();
    pub static CLARIFIER_MODE: Watch<PlatformMutex, ClarifierMode, 4> = Watch::new();
    pub static CLARIFIER_VALUE: Watch<PlatformMutex, ClarifierValue, 3> = Watch::new();
    pub static RF_GAIN_MODE: Watch<PlatformMutex, RfGainMode, 4> = Watch::new();
    pub static VOLUME: Watch<PlatformMutex, Volume, 4> = Watch::new();
    pub static NB_ENABLED: Watch<PlatformMutex, bool, 3> = Watch::new();
    pub static NB_LEVEL: Watch<PlatformMutex, NbLevel, 2> = Watch::new();
    pub static NB_ACTIVE: Watch<PlatformMutex, bool, 2> = Watch::new();
    pub static IF_GAIN: Watch<PlatformMutex, IfGain, 2> = Watch::new();
    pub static IF_GAIN_MODE: Watch<PlatformMutex, IfGainMode, 4> = Watch::new();
    pub static RF_POWER: Watch<PlatformMutex, RfPower, 4> = Watch::new();
    pub static ALC_CONSTRAINT: Watch<PlatformMutex, i32, 2> = Watch::new();
    pub static COUPLER_METRICS: Watch<PlatformMutex, CouplerMetrics, 2> = Watch::new();
    pub static TX_THERMAL_CONSTRAINT: Watch<PlatformMutex, i32, 2> = Watch::new();
    pub static PA_TEMPERATURES: Watch<PlatformMutex, PaTemperatures, 2> = Watch::new();
    pub static RSSI_FAST_MODE: Watch<PlatformMutex, bool, 2> = Watch::new();
    pub static AUDIO_BUFFER_SPEAKERS: Watch<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], 2> = Watch::new();
    pub static AUDIO_BUFFER_TX: Watch<PlatformMutex, [u32; ADC_BUFFER_SIZE], 2> = Watch::new();
    pub static USB_AUDIO_TX: Watch<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], 2> = Watch::new();
    pub static CPU_PERCENT: Watch<PlatformMutex, CpuPercent, 2> = Watch::new();
    pub static RAM_STATS: Watch<PlatformMutex, RamStats, 2> = Watch::new();
    pub static DISPLAY_FPS: Watch<PlatformMutex, DisplayFps, 2> = Watch::new();
    pub static CW_KEY_MODE: Watch<PlatformMutex, CwKeyMode, 2> = Watch::new();
    pub static CW_WPM: Watch<PlatformMutex, CwWpm, 2> = Watch::new();
    pub static CW_WEIGHT: Watch<PlatformMutex, CwWeight, 2> = Watch::new();
    pub static CW_PADDLE_SWAP: Watch<PlatformMutex, bool, 2> = Watch::new();
    pub static CW_BREAK_IN_DELAY: Watch<PlatformMutex, CwBreakInDelay, 2> = Watch::new();
    pub static CW_SIDETONE_ACTIVE: Watch<PlatformMutex, bool, 2> = Watch::new();
    pub static POWER_READY: Signal<PlatformMutex, ()> = Signal::new();
    pub static MODE_CMD: Signal<PlatformMutex, super::tasks::arbiters::mode::ModeCommand> = Signal::new();
}

pub mod cordic_math {
    pub use crate::cordic_math::*;
}

#[path = "app/cw_keyer.rs"]
pub mod cw_keyer;

pub mod tasks {
    pub mod arbiters {
        pub mod mode {
            pub enum ModeCommand {
                PowerToggle, SetRx,
                PttFrontPress, PttFrontRelease,
                PttRearPress, PttRearRelease,
                PttCatPress, PttCatRelease,
                PttMicPress, PttMicRelease,
                TonePress, ToneRelease,
                VoxActivate, VoxDeactivate,
                CwKeyDown, CwKeyUp,
            }
        }
        pub mod frequency {
            use common::PlatformMutex;
            use embassy_sync::signal::Signal;
            use super::super::super::types::Frequency;

            pub enum FrequencyCommand {
                Delta(i32),
                SetAbsolute(Frequency),
            }
            pub static FREQUENCY_CMD: Signal<PlatformMutex, FrequencyCommand> = Signal::new();
        }
        pub mod transmit_mode {
            use common::PlatformMutex;
            use embassy_sync::signal::Signal;
            use super::super::super::types::TransmitMode;

            pub enum TransmitModeCommand {
                Cycle,
                Set(TransmitMode),
            }
            pub static TRANSMIT_MODE_CMD: Signal<PlatformMutex, TransmitModeCommand> = Signal::new();
        }
    }
}
