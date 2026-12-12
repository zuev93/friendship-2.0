use common::PlatformMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_sync::watch::Watch;

use crate::consts::AUDIO_BUFFER_SIZE;

use crate::runtime_stats::RamStats;

use super::types::{
    AudioAgcMode, Band, ClarifierMode, ClarifierValue, Compression, CouplerMetrics, CpuPercent,
    CwBreakInDelay, CwKeyMode, CwPeakWidth, CwPitch, CwWeight, CwWpm, FrontStats, DspBandwidth,
    DspShift, EqGain, FilterType, Frequency, IfGain, IfGainMode, Microphone, Mode, NbLevel,
    NrLevel, PaTemperatures, PreselectorMode, RfGainMode, RfPower, ScanResume, ScanStep, Squelch, SweepRequest,
    TransmitMode, TxDrive, Volume, VoxAntiTrip, VoxDelay, VoxGain, WaterfallLine,
};
use crate::app::tasks::arbiters::mode::ModeCommand;

pub static MODE: Watch<PlatformMutex, Mode, 32> = Watch::new();
pub static FILTER: Watch<PlatformMutex, FilterType, 8> = Watch::new();
pub static BAND: Watch<PlatformMutex, Band, 4> = Watch::new();
pub static FREQUENCY: Watch<PlatformMutex, Frequency, 12> = Watch::new();
pub static SWEEP_REQUEST: Watch<PlatformMutex, SweepRequest, 4> = Watch::new();
pub static SWEEP_ACTIVE: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static RSSI_FAST_MODE: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static IF_GAIN_MODE: Watch<PlatformMutex, IfGainMode, 8> = Watch::new();
// FREQUENCY, FILTER and IF_GAIN_MODE are the operator's settings: the panel,
// CAT, scan and the sweep scheduler follow them. The hardware follows these
// three, which equal them except while a waterfall sweep retunes the receiver
// (see `arbiters::Swept`). One watch for both made the panel show every sweep
// bin as a frequency jump and the forced Wide filter as a BW jump.
pub static TUNED_FREQUENCY: Watch<PlatformMutex, Frequency, 4> = Watch::new();
pub static ACTIVE_FILTER: Watch<PlatformMutex, FilterType, 4> = Watch::new();
pub static ACTIVE_IF_GAIN_MODE: Watch<PlatformMutex, IfGainMode, 2> = Watch::new();
pub static WATERFALL_LINE: Watch<PlatformMutex, WaterfallLine, 4> = Watch::new();
pub static WATERFALL_SPAN: Watch<PlatformMutex, u32, 4> = Watch::new();
pub static SWEEP_DATA: Watch<PlatformMutex, WaterfallLine, 4> = Watch::new();

pub static VOLUME: Watch<PlatformMutex, Volume, 8> = Watch::new();
pub static MICROPHONE: Watch<PlatformMutex, Microphone, 4> = Watch::new();
pub static RF_POWER: Watch<PlatformMutex, RfPower, 8> = Watch::new();
pub static TX_DRIVE: Watch<PlatformMutex, TxDrive, 4> = Watch::new();
pub static HF_AMP_ENABLED: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static IF_GAIN: Watch<PlatformMutex, IfGain, 4> = Watch::new();
pub static CLARIFIER_MODE: Watch<PlatformMutex, ClarifierMode, 8> = Watch::new();
pub static CLARIFIER_VALUE: Watch<PlatformMutex, ClarifierValue, 8> = Watch::new();
pub static SQUELCH: Watch<PlatformMutex, Squelch, 4> = Watch::new();
pub static SQUELCH_ENABLED: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static NB_LEVEL: Watch<PlatformMutex, NbLevel, 4> = Watch::new();
pub static NB_ACTIVE: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static NR_ENABLED: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static NR_LEVEL: Watch<PlatformMutex, NrLevel, 4> = Watch::new();

pub static TRANSMIT_MODE: Watch<PlatformMutex, TransmitMode, 16> = Watch::new();
pub static RF_GAIN_MODE: Watch<PlatformMutex, RfGainMode, 8> = Watch::new();
pub static PRESELECTOR_MODE: Watch<PlatformMutex, PreselectorMode, 8> = Watch::new();
pub static TONE: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static BUTTON_BEEP: Watch<PlatformMutex, (), 4> = Watch::new();

pub static COUPLER_METRICS: Watch<PlatformMutex, CouplerMetrics, 4> = Watch::new();
pub static PA_TEMPERATURES: Watch<PlatformMutex, PaTemperatures, 4> = Watch::new();

pub static COMPRESSION: Watch<PlatformMutex, Compression, 2> = Watch::new();
pub static COMPRESSION_METER: Watch<PlatformMutex, u8, 2> = Watch::new();

pub static ANF_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static DSP_FILTER_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static DSP_BW: Watch<PlatformMutex, DspBandwidth, 2> = Watch::new();
pub static DSP_PBT: Watch<PlatformMutex, DspShift, 2> = Watch::new();
pub static CW_PEAK_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
pub static CW_PEAK_WIDTH: Watch<PlatformMutex, CwPeakWidth, 2> = Watch::new();
pub static CW_PITCH: Watch<PlatformMutex, CwPitch, 4> = Watch::new();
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

pub static FRONT_PANEL_PCM_OUT: Channel<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], 4> =
    Channel::new();
pub static AUDIO_BUFFER_SPEAKERS: Channel<
    PlatformMutex,
    [u16; AUDIO_BUFFER_SIZE],
    { crate::app::speaker_path::SPEAKER_FIFO_DEPTH },
> = Channel::new();
pub static USB_AUDIO_RX: Channel<PlatformMutex, [u16; AUDIO_BUFFER_SIZE], 8> = Channel::new();

pub static VOX_ENABLED: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static VOX_GAIN: Watch<PlatformMutex, VoxGain, 2> = Watch::new();
pub static VOX_DELAY: Watch<PlatformMutex, VoxDelay, 2> = Watch::new();
pub static VOX_ANTI_TRIP: Watch<PlatformMutex, VoxAntiTrip, 2> = Watch::new();

pub static SCAN_ENABLED: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static SCAN_STEP: Watch<PlatformMutex, ScanStep, 2> = Watch::new();
pub static SCAN_RESUME: Watch<PlatformMutex, ScanResume, 2> = Watch::new();
pub static SCAN_ACTIVE: Watch<PlatformMutex, bool, 4> = Watch::new();

pub static CW_KEY_MODE: Watch<PlatformMutex, CwKeyMode, 4> = Watch::new();
pub static CW_WPM: Watch<PlatformMutex, CwWpm, 4> = Watch::new();
pub static CW_WEIGHT: Watch<PlatformMutex, CwWeight, 4> = Watch::new();
pub static CW_PADDLE_SWAP: Watch<PlatformMutex, bool, 4> = Watch::new();
pub static CW_BREAK_IN_DELAY: Watch<PlatformMutex, CwBreakInDelay, 4> = Watch::new();
pub static CW_SIDETONE_ACTIVE: Watch<PlatformMutex, bool, 4> = Watch::new();

pub static CPU_PERCENT: Watch<PlatformMutex, CpuPercent, 2> = Watch::new();
pub static RAM_STATS: Watch<PlatformMutex, RamStats, 2> = Watch::new();
pub static FRONT_STATS: Watch<PlatformMutex, FrontStats, 2> = Watch::new();

pub static POWER_READY: Signal<PlatformMutex, ()> = Signal::new();
pub static FRONT_PANEL_LINK_READY: Signal<PlatformMutex, ()> = Signal::new();

pub static MODE_CMD: Signal<PlatformMutex, ModeCommand> = Signal::new();

/// The switched 3V3 settled during WarmUp. Separate from `MODE_CMD` so later
/// button, PTT or CLI commands cannot overwrite it before the arbiter reads it.
pub static RAIL_SETTLED: Signal<PlatformMutex, ()> = Signal::new();
