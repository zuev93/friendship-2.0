use common::PlatformMutex;
use embassy_sync::signal::Signal;
use embassy_sync::watch::Watch;

#[derive(Clone, Copy, Debug, PartialEq, Eq, defmt::Format)]
pub enum EmergencyReason {
    VbusOvercurrent,
    PaOvercurrent,
    /// PA rail draws power outside TX: it should be off.
    PaLeak,
    Thermal,
    VswrCritical,
    VbusUndervoltage,
    Rail3v3Overcurrent,
}

impl EmergencyReason {
    pub fn log(self) {
        match self {
            Self::VbusOvercurrent => {
                common::log_error!(mod: "Mode", "emergency VBUS overcurrent");
            }
            Self::PaOvercurrent => {
                common::log_error!(mod: "Mode", "emergency PA overcurrent");
            }
            Self::PaLeak => common::log_error!(mod: "Mode", "emergency PA power outside TX"),
            Self::Thermal => common::log_error!(mod: "Mode", "emergency thermal"),
            Self::VswrCritical => common::log_error!(mod: "Mode", "emergency VSWR"),
            Self::VbusUndervoltage => {
                common::log_error!(mod: "Mode", "emergency VBUS undervoltage");
            }
            Self::Rail3v3Overcurrent => {
                common::log_error!(mod: "Mode", "emergency 3V3 overcurrent");
            }
        }
    }
}

/// Largest 3V3 supply current (INA228 0x45, 10 mohm shunt R20 between
/// +3.3V_STNDBY and +3.3V_STNDBY_RAW, so it counts the standby and the switched
/// loads together) before the supply is treated as faulty.
///
/// Source: control_schem U2 LGS5160C (L2 to +3.3V_STNDBY_RAW) is rated 3 A
/// output with a 3.7 A typ high-side peak limit (LGS5160C datasheet, features and
/// electrical characteristics lPeak_HS). The limit stays below that rating; the
/// TMI6240 switch (OCP 4 A, TMI6240 V1.8) does not limit first. The INA228
/// full scale (`RAIL_3V3_MAX_CURRENT_MA`, 3 A) must stay above this limit.
pub const RAIL_3V3_MAX_MA: i32 = 2500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerTelemetry {
    pub vbus_voltage_mv: u32,
    pub vbus_current_ma: i32,
    pub vbus_power_mw: u32,
    pub pa_voltage_mv: u32,
    pub pa_current_ma: i32,
    pub pa_power_mw: u32,
    pub rail_3v3_voltage_mv: u32,
    pub rail_3v3_current_ma: i32,
    pub rail_3v3_power_mw: u32,
}

impl PowerTelemetry {
    pub fn power_budget(&self, contract: &PdContract) -> i32 {
        let max_current = contract.current_ma as i32;
        if max_current <= 0 {
            return -10000;
        }
        let current = self.vbus_current_ma.max(0) as i32;
        let headroom = max_current - current;
        (headroom * 10000 / max_current).clamp(-10000, 10000)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PdContract {
    pub voltage_mv: u32,
    pub current_ma: u32,
    pub power_mw: u32,
}

impl Default for PdContract {
    fn default() -> Self {
        Self {
            voltage_mv: 5000,
            current_ma: 900,
            power_mw: 4500,
        }
    }
}

pub static POWER_TELEMETRY: Watch<PlatformMutex, PowerTelemetry, 6> = Watch::new();
pub static PD_CONTRACT: Watch<PlatformMutex, PdContract, 6> = Watch::new();
/// Switched 3V3 wanted on; decided by the rail_3v3 arbiter.
pub static RAIL_3V3_ENABLED: Watch<PlatformMutex, bool, 2> = Watch::new();
/// The amp misbehaves (thermal, PA overcurrent, VSWR): the mode arbiter drops to Rx.
pub static PA_EMERGENCY: Signal<PlatformMutex, EmergencyReason> = Signal::new();
/// Supply fault (VBUS, PA rail live outside TX): the mode arbiter goes to StandBy.
pub static POWER_EMERGENCY: Signal<PlatformMutex, EmergencyReason> = Signal::new();
