use druzhba_common::PlatformMutex;
use embassy_sync::{signal::Signal, watch::Watch};

use super::error_log::ErrorLog;
use super::menu::MenuScreenSignal;

pub use druzhba_common::protocol_types::{
    CrashInfoCommand, IfGainMode, KnobState, LedState, Mode, PowerMenuData, PreselectorMode, RfGainMode, SweepStatus,
    TransmitMode, Wm8940Command as Wm8940Config, WATERFALL_BINS,
};

use druzhba_common::error::BsodError;

#[derive(Clone, Copy)]
pub enum FatalError {
    Init(BsodError),
    Crash(CrashInfoCommand),
}

#[derive(Debug, Clone, Copy)]
pub struct LedUpdate {
    pub led_id: u8,
    pub state: LedState,
}

#[derive(Debug, Clone, Copy)]
pub struct RadioState {
    pub rssi_dbm: i8,
    pub forward_power_mw: u16,
    pub vswr_x100: u16,
    pub mode: Mode,
    pub transmit_mode: TransmitMode,
    pub agc_mode: IfGainMode,
    pub rf_gain_mode: RfGainMode,
    pub preselector: PreselectorMode,
    pub filter_bw_hz: u16,
    pub frequency: u32,
    pub band: u8,
    pub nb_active: bool,
    pub clarifier_mode: u8,
    pub clarifier_raw: i16,
    pub rf_power_centipercent: u16,
    pub volume_raw: i16,
    pub squelch_raw: i16,
    pub microphone_raw: i16,
    pub power_enc_mic: bool,
    pub cursor_index: u8,
    pub cursor_editing: bool,
    pub knobs: KnobState,
}

pub type LedSignal = Signal<PlatformMutex, LedUpdate>;

pub type Wm8940Signal = Signal<PlatformMutex, Wm8940Config>;

pub type RadioStateSignal = Watch<PlatformMutex, RadioState, 5>;

#[derive(Clone, Copy)]
pub struct WaterfallLineData {
    pub center_freq: u32,
    pub span_hz: u32,
    pub sweep_status: SweepStatus,
    pub live_start: u8,
    pub live_end: u8,
    pub bins: [i8; WATERFALL_BINS],
}

pub type WaterfallLineSignal = Signal<PlatformMutex, WaterfallLineData>;

pub type PowerMenuDataSignal = Watch<PlatformMutex, PowerMenuData, 2>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FwUiTarget {
    Main,
    Front,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FwUiPhase {
    Erase,
    Write,
    Verify,
    StagedOk,
    Ok,
    Fail,
    Rebooting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FwUiError {
    BadSize,
    BadState,
    BadOffset,
    FlashErase,
    FlashWrite,
    CrcMismatch,
    FlashEcc,
    Busy,
    NotSupported,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwUiState {
    pub target: FwUiTarget,
    pub phase: FwUiPhase,
    pub offset: u32,
    pub size: u32,
    pub error: Option<FwUiError>,
}

pub type FwUiSignal = Watch<PlatformMutex, Option<FwUiState>, 3>;

pub type FatalSignal = Signal<PlatformMutex, FatalError>;

pub struct InputState {
    pub leds: LedSignal,
    pub wm8940: Wm8940Signal,
    pub radio_state: RadioStateSignal,
    pub waterfall_line: WaterfallLineSignal,
    pub menu_screen: MenuScreenSignal,
    pub power_menu_data: PowerMenuDataSignal,
    pub fatal: FatalSignal,
    pub fw_ui: FwUiSignal,
    pub error_log: ErrorLog,
}

impl InputState {
    pub const fn new() -> Self {
        Self {
            leds: Signal::new(),
            wm8940: Signal::new(),
            radio_state: Watch::new(),
            waterfall_line: Signal::new(),
            menu_screen: Watch::new(),
            power_menu_data: Watch::new(),
            fatal: Signal::new(),
            fw_ui: Watch::new(),
            error_log: ErrorLog::new(),
        }
    }
}
