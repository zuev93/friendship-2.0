use common::PlatformMutex;
use embassy_sync::signal::Signal;
use embassy_sync::watch::Watch;

use crate::consts::{ADC_BUFFER_SIZE, AUDIO_BUFFER_SIZE};

use crate::runtime_stats::RamStats;

use super::types::{
    AudioAgcMode, Band, ClarifierMode, ClarifierValue, Compression, CouplerMetrics, CpuPercent,
    CwBreakInDelay, CwKeyMode, CwPeakWidth, CwPitch, CwWeight, CwWpm, DisplayFps, DspBandwidth,
    DspShift, EqGain, FilterType, Frequency, IfGain, IfGainMode, Microphone, Mode, NbLevel,
    NrLevel, PaTemperatures, RfGainMode, RfPower, ScanResume, ScanStep, Squelch, SweepRequest,
    TransmitMode, Volume, VoxAntiTrip, VoxDelay, VoxGain, WaterfallLine,
};
use crate::app::tasks::arbiters::mode::ModeCommand;

pub static MODE: Watch<PlatformMutex, Mode, 16> = Watch::new();
pub static FILTER: Watch<PlatformMutex, FilterType, 4> = Watch::new();
pub static BAND: Watch<PlatformMutex, Band, 2> = Watch::new();
pub static FREQUENCY: Watch<PlatformMutex, Frequency, 6> = Watch::new();
pub static SWEEP_REQUEST: Watch<PlatformMutex, SweepRequest, 2> = Watch::new();
pub static SWEEP_ACTIVE: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static RSSI_FAST_MODE: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static IF_GAIN_MODE: Watch<PlatformMutex, IfGainMode, 4> = Watch::new();
pub static WATERFALL_LINE: Watch<PlatformMutex, WaterfallLine, 2> = Watch::new();
pub static WATERFALL_SPAN: Watch<PlatformMutex, u32, 4> = Watch::new();
pub static SWEEP_DATA: Watch<PlatformMutex, WaterfallLine, 2> = Watch::new();

pub static VOLUME: Watch<PlatformMutex, Volume, 4> = Watch::new();
pub static MICROPHONE: Watch<PlatformMutex, Microphone, 2> = Watch::new();
pub static RF_POWER: Watch<PlatformMutex, RfPower, 4> = Watch::new();
pub static IF_GAIN: Watch<PlatformMutex, IfGain, 2> = Watch::new();
pub static CLARIFIER_MODE: Watch<PlatformMutex, ClarifierMode, 4> = Watch::new();
pub static CLARIFIER_VALUE: Watch<PlatformMutex, ClarifierValue, 3> = Watch::new();
pub static SQUELCH: Watch<PlatformMutex, Squelch, 4> = Watch::new();
pub static SQUELCH_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static NB_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static NB_LEVEL: Watch<PlatformMutex, NbLevel, 2> = Watch::new();
pub static NB_ACTIVE: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static NR_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static NR_LEVEL: Watch<PlatformMutex, NrLevel, 2> = Watch::new();

pub static TX_THERMAL_CONSTRAINT: Watch<PlatformMutex, i32, 2> = Watch::new();
pub static TRANSMIT_MODE: Watch<PlatformMutex, TransmitMode, 6> = Watch::new();
pub static RF_GAIN_MODE: Watch<PlatformMutex, RfGainMode, 4> = Watch::new();
pub static TONE: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static BUTTON_BEEP: Watch<PlatformMutex, (), 2> = Watch::new();

pub static ALC_CONSTRAINT: Watch<PlatformMutex, i32, 2> = Watch::new();
pub static COUPLER_METRICS: Watch<PlatformMutex, CouplerMetrics, 2> = Watch::new();
pub static PA_TEMPERATURES: Watch<PlatformMutex, PaTemperatures, 2> = Watch::new();

pub static COMPRESSION: Watch<PlatformMutex, Compression, 2> = Watch::new();
pub static COMPRESSION_METER: Watch<PlatformMutex, u8, 2> = Watch::new();

pub static ANF_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static DSP_FILTER_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static DSP_BW: Watch<PlatformMutex, DspBandwidth, 2> = Watch::new();
pub static DSP_PBT: Watch<PlatformMutex, DspShift, 2> = Watch::new();
pub static CW_PEAK_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static CW_PEAK_WIDTH: Watch<PlatformMutex, CwPeakWidth, 2> = Watch::new();
pub static CW_PITCH: Watch<PlatformMutex, CwPitch, 2> = Watch::new();
pub static AUDIO_AGC_MODE: Watch<PlatformMutex, AudioAgcMode, 2> = Watch::new();
pub static DEMOD_MODE_OVERRIDE: Watch<PlatformMutex, u8, 2> = Watch::new();
pub static TX_EQ_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static TX_EQ_LOW: Watch<PlatformMutex, EqGain, 2> = Watch::new();
pub static TX_EQ_MID: Watch<PlatformMutex, EqGain, 2> = Watch::new();
pub static TX_EQ_HIGH: Watch<PlatformMutex, EqGain, 2> = Watch::new();
pub static RX_EQ_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static RX_EQ_LOW: Watch<PlatformMutex, EqGain, 2> = Watch::new();
pub static RX_EQ_MID: Watch<PlatformMutex, EqGain, 2> = Watch::new();
pub static RX_EQ_HIGH: Watch<PlatformMutex, EqGain, 2> = Watch::new();

pub static AUDIO_BUFFER_HEADPHONES: Watch<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], 2> =
    Watch::new();
pub static AUDIO_BUFFER_SPEAKERS: Watch<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], 2> = Watch::new();
pub static AUDIO_BUFFER_TX: Watch<PlatformMutex, [u32; ADC_BUFFER_SIZE], 2> = Watch::new();
pub static USB_AUDIO_TX: Watch<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], 2> = Watch::new();

pub static VOX_ENABLED: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static VOX_GAIN: Watch<PlatformMutex, VoxGain, 2> = Watch::new();
pub static VOX_DELAY: Watch<PlatformMutex, VoxDelay, 2> = Watch::new();
pub static VOX_ANTI_TRIP: Watch<PlatformMutex, VoxAntiTrip, 2> = Watch::new();

pub static SCAN_ENABLED: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static SCAN_STEP: Watch<PlatformMutex, ScanStep, 2> = Watch::new();
pub static SCAN_RESUME: Watch<PlatformMutex, ScanResume, 2> = Watch::new();
pub static SCAN_ACTIVE: Watch<PlatformMutex, bool, 4> = Watch::new();

pub static CW_KEY_MODE: Watch<PlatformMutex, CwKeyMode, 2> = Watch::new();
pub static CW_WPM: Watch<PlatformMutex, CwWpm, 2> = Watch::new();
pub static CW_WEIGHT: Watch<PlatformMutex, CwWeight, 2> = Watch::new();
pub static CW_PADDLE_SWAP: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static CW_BREAK_IN_DELAY: Watch<PlatformMutex, CwBreakInDelay, 2> = Watch::new();
pub static CW_SIDETONE_ACTIVE: Watch<PlatformMutex, bool, 2> = Watch::new();

pub static CPU_PERCENT: Watch<PlatformMutex, CpuPercent, 2> = Watch::new();
pub static RAM_STATS: Watch<PlatformMutex, RamStats, 2> = Watch::new();
pub static DISPLAY_FPS: Watch<PlatformMutex, DisplayFps, 2> = Watch::new();

pub static POWER_READY: Signal<PlatformMutex, ()> = Signal::new();
pub static FRONT_PANEL_READY: Signal<PlatformMutex, ()> = Signal::new();
pub static MAIN_BOARD_READY: Signal<PlatformMutex, ()> = Signal::new();
pub static PERIPHERALS_READY: Signal<PlatformMutex, ()> = Signal::new();

pub static MODE_CMD: Signal<PlatformMutex, ModeCommand> = Signal::new();
