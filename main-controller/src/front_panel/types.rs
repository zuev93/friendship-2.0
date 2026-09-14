#[cfg(target_os = "none")]
use common::PlatformMutex;
#[cfg(target_os = "none")]
use embassy_sync::mutex::Mutex;

#[cfg(target_os = "none")]
use crate::front_panel::modules::control_bus::ControlBus;

// Physical button mapping to logical functions
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonFunction {
    Power,          // Button 0 - StandBy / On
    Transmit,       // Button 1 - PTT
    Tone,           // Button 2 - Tone / No Tone
    TransmitMode,   // Button 3 - cycles SSB -> CW -> AM
    Rit,            // Button 4 - toggles RIT on/off
    RfGain,         // Button 5 - cycles Attenuator -> Normal -> RF Amp
    Agc,            // Button 6 - toggles AGC on/off
    IcomPtt,        // Button 7 - ICOM PTT
    IcomSql,        // Button 8 - ICOM Squelch
    NoiseBlanker,   // Noise blanker on/off
    NoiseReduction, // Noise reduction on/off
    IcomUpDown,     // Button 9 - ICOM Up/Down
    Filter,         // Cycles crystal filter: Single -> DoubleWide -> DoubleNarrow
    Cancel,         // Button 10 - Cancel/Back
    Ok,             // Button 11 - OK/Select
    AutoNotch,
    CwPeak,
    AudioAgc,
    DspFilter,
    TxEqualizer,
    RxEqualizer,
    Vox,
    Scan,
    CwKeyMode,
    CwPaddleSwap,
    MicGainSelect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EncoderFunction {
    Band,
    Vfo,
    Volume,
    RfPower,
    Microphone,
    IfGain,
    Clarifier,
    Squelch,
    NbLevel,
    NrLevel,
    Compression,
    Menu,
    DspBandwidth,
    DspShift,
    CwPeakWidth,
    CwPitch,
    TxEqLow,
    TxEqMid,
    TxEqHigh,
    RxEqLow,
    RxEqMid,
    RxEqHigh,
    VoxGain,
    VoxDelay,
    VoxAntiTrip,
    ScanStep,
    ScanResume,
    CwWpm,
    CwWeight,
    CwBreakInDelay,
}

#[cfg(target_os = "none")]
pub type ControlBusType = &'static Mutex<PlatformMutex, ControlBus>;
