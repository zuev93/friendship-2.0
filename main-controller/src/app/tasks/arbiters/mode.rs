#[cfg(target_os = "none")]
use crate::runtime_stats::TaskId;
#[cfg(target_os = "none")]
use druzhba_macros::instrumented;
#[cfg(target_os = "none")]
use embassy_futures::join::join;
#[cfg(target_os = "none")]
use embassy_futures::select::{select, select3, select4, Either, Either3, Either4};

#[cfg(target_os = "none")]
use crate::app::events::{FRONT_PANEL_LINK_READY, MODE, MODE_CMD, POWER_READY, RAIL_SETTLED};
#[cfg(target_os = "none")]
use crate::control_board::events::{
    EmergencyReason, PA_EMERGENCY, POWER_EMERGENCY, RAIL_3V3_ENABLED,
};
use crate::app::types::{Mode, WarmUpPhase};

/// Time for the switched 3V3 to come up (telemetry above the enable
/// threshold plus the power-up delay) before the power-on is abandoned.
#[cfg(target_os = "none")]
const POWER_SETTLE_TIMEOUT: embassy_time::Duration = embassy_time::Duration::from_secs(2);

pub enum ModeCommand {
    PowerToggle,
    /// Switched rails are up and the chips have had their power-up time.
    RailSettled,
    /// The rails did not settle in time.
    SettleTimeout,
    SetRx,
    /// Supply fault: straight to StandBy.
    PowerFault,
    PttFrontPress,
    PttFrontRelease,
    PttRearPress,
    PttRearRelease,
    PttCatPress,
    PttCatRelease,
    PttMicPress,
    PttMicRelease,
    TonePress,
    ToneRelease,
    VoxActivate,
    VoxDeactivate,
    CwKeyDown,
    CwKeyUp,
}

/// The mode transitions, free of side effects.
pub struct ModeMachine;

impl ModeMachine {
    /// `rail_enabled`: the switched 3V3 is on right now. `degraded`: a module
    /// failed its init.
    pub fn next(
        mode: Mode,
        cmd: &ModeCommand,
        degraded: bool,
        rail_enabled: bool,
        any_tx: bool,
    ) -> Mode {
        let power_settle = Mode::WarmUp(WarmUpPhase::PowerSettle);
        match cmd {
            ModeCommand::PowerFault => Mode::StandBy,
            ModeCommand::SettleTimeout => {
                if mode == power_settle {
                    Mode::StandBy
                } else {
                    mode
                }
            }
            ModeCommand::PowerToggle => match mode {
                Mode::StandBy => power_settle,
                Mode::CoolDown | Mode::WarmUp(WarmUpPhase::PowerSettle) => Mode::StandBy,
                _ => Mode::CoolDown,
            },
            ModeCommand::RailSettled => {
                if mode == power_settle && rail_enabled {
                    Mode::WarmUp(WarmUpPhase::Init)
                } else {
                    mode
                }
            }
            ModeCommand::SetRx => match mode {
                Mode::CoolDown => Mode::StandBy,
                Mode::WarmUp(WarmUpPhase::Init) if degraded => Mode::Degraded,
                Mode::WarmUp(WarmUpPhase::Init) | Mode::StandBy | Mode::Tx => Mode::Rx,
                _ => mode,
            },
            ModeCommand::PttFrontPress
            | ModeCommand::PttRearPress
            | ModeCommand::PttCatPress
            | ModeCommand::PttMicPress
            | ModeCommand::TonePress
            | ModeCommand::VoxActivate
            | ModeCommand::CwKeyDown => {
                if mode == Mode::Rx {
                    Mode::Tx
                } else {
                    mode
                }
            }
            ModeCommand::PttFrontRelease
            | ModeCommand::PttRearRelease
            | ModeCommand::PttCatRelease
            | ModeCommand::PttMicRelease
            | ModeCommand::ToneRelease
            | ModeCommand::VoxDeactivate
            | ModeCommand::CwKeyUp => {
                if mode == Mode::Tx && !any_tx {
                    Mode::Rx
                } else {
                    mode
                }
            }
        }
    }
}

/// An amp fault drops to Rx; a supply fault goes to StandBy.
#[cfg(target_os = "none")]
enum Emergency {
    Pa(EmergencyReason),
    Power(EmergencyReason),
}

#[cfg(target_os = "none")]
impl Emergency {
    async fn wait() -> Self {
        match select(PA_EMERGENCY.wait(), POWER_EMERGENCY.wait()).await {
            Either::First(reason) => Self::Pa(reason),
            Either::Second(reason) => Self::Power(reason),
        }
    }

    /// During PowerSettle no amp is running, so any emergency is a supply fault.
    fn fault_command(self) -> ModeCommand {
        match self {
            Self::Pa(reason) | Self::Power(reason) => reason.log(),
        }
        ModeCommand::PowerFault
    }

    fn command(self) -> ModeCommand {
        match self {
            Self::Pa(reason) => {
                reason.log();
                ModeCommand::SetRx
            }
            Self::Power(reason) => {
                reason.log();
                ModeCommand::PowerFault
            }
        }
    }
}

#[cfg(target_os = "none")]
#[instrumented(TaskId::ModeArbiter)]
#[embassy_executor::task]
pub async fn mode_arbiter_task() {
    let mut mode = Mode::Booting;
    let mut ptt_front = false;
    let mut ptt_rear = false;
    let mut ptt_cat = false;
    let mut ptt_mic = false;
    let mut tone_held = false;
    let mut vox_active = false;
    let mut cw_key_active = false;
    let mut settle_deadline = embassy_time::Instant::now();

    MODE.sender().send(mode);

    join(POWER_READY.wait(), FRONT_PANEL_LINK_READY.wait()).await;
    mode = Mode::StandBy;
    MODE.sender().send(mode);
    MODE_CMD.reset();

    loop {
        let cmd = match mode {
            Mode::StandBy => {
                match select(MODE_CMD.wait(), Emergency::wait()).await {
                    Either::First(c) => {
                        MODE_CMD.reset();
                        match c {
                            ModeCommand::PowerToggle => c,
                            _ => continue,
                        }
                    }
                    Either::Second(emergency) => {
                        emergency.command();
                        continue;
                    }
                }
            }
            Mode::WarmUp(WarmUpPhase::PowerSettle) => {
                match select4(
                    MODE_CMD.wait(),
                    RAIL_SETTLED.wait(),
                    embassy_time::Timer::at(settle_deadline),
                    Emergency::wait(),
                )
                .await
                {
                    Either4::First(c) => {
                        MODE_CMD.reset();
                        c
                    }
                    Either4::Second(()) => ModeCommand::RailSettled,
                    Either4::Third(()) => {
                        common::log_error!(
                            mod: "Power",
                            "3V3 not enabled: no telemetry >= 2700 mV after power-on"
                        );
                        ModeCommand::SettleTimeout
                    }
                    Either4::Fourth(emergency) => emergency.fault_command(),
                }
            }
            Mode::WarmUp(WarmUpPhase::Init) => {
                match select3(
                    MODE_CMD.wait(),
                    crate::hardware::Hardware::wait_ready(),
                    Emergency::wait(),
                )
                .await
                {
                    Either3::First(c) => {
                        MODE_CMD.reset();
                        c
                    }
                    Either3::Third(emergency) => {
                        ptt_front = false;
                        ptt_rear = false;
                        ptt_cat = false;
                        ptt_mic = false;
                        tone_held = false;
                        vox_active = false;
                        cw_key_active = false;
                        emergency.command()
                    }
                    Either3::Second(_) => {
                        if common::module::is_degraded() {
                            common::log_error!(mod: "Mode", "hardware degraded");
                            ModeCommand::SetRx
                        } else {
                            common::log_info!(mod: "Mode", "Hardware ready - transitioning to RX");
                            ModeCommand::SetRx
                        }
                    }
                }
            }
            Mode::CoolDown => {
                match select3(
                    MODE_CMD.wait(),
                    crate::hardware::Hardware::wait_shutdown(),
                    Emergency::wait(),
                )
                .await
                {
                    Either3::First(c) => {
                        MODE_CMD.reset();
                        c
                    }
                    Either3::Third(emergency) => {
                        ptt_front = false;
                        ptt_rear = false;
                        ptt_cat = false;
                        ptt_mic = false;
                        tone_held = false;
                        vox_active = false;
                        cw_key_active = false;
                        emergency.command()
                    }
                    Either3::Second(_) => {
                        common::log_info!(mod: "Mode", "Shutdown done - StandBy");
                        ModeCommand::SetRx
                    }
                }
            }
            _ => match select(MODE_CMD.wait(), Emergency::wait()).await {
                Either::First(c) => {
                    MODE_CMD.reset();
                    c
                }
                Either::Second(emergency) => {
                    ptt_front = false;
                    ptt_rear = false;
                    ptt_cat = false;
                    ptt_mic = false;
                    tone_held = false;
                    vox_active = false;
                    cw_key_active = false;
                    emergency.command()
                }
            },
        };

        match cmd {
            ModeCommand::PttFrontPress => ptt_front = true,
            ModeCommand::PttFrontRelease => ptt_front = false,
            ModeCommand::PttRearPress => ptt_rear = true,
            ModeCommand::PttRearRelease => ptt_rear = false,
            ModeCommand::PttCatPress => ptt_cat = true,
            ModeCommand::PttCatRelease => ptt_cat = false,
            ModeCommand::PttMicPress => ptt_mic = true,
            ModeCommand::PttMicRelease => ptt_mic = false,
            ModeCommand::TonePress => tone_held = true,
            ModeCommand::ToneRelease => tone_held = false,
            ModeCommand::VoxActivate => vox_active = true,
            ModeCommand::VoxDeactivate => vox_active = false,
            ModeCommand::CwKeyDown => cw_key_active = true,
            ModeCommand::CwKeyUp => cw_key_active = false,
            ModeCommand::PowerToggle
            | ModeCommand::RailSettled
            | ModeCommand::SettleTimeout
            | ModeCommand::SetRx
            | ModeCommand::PowerFault => {}
        }

        let any_tx =
            ptt_front || ptt_rear || ptt_cat || ptt_mic || tone_held || vox_active || cw_key_active;

        let rail_enabled = RAIL_3V3_ENABLED.try_get() == Some(true);
        let new_mode = ModeMachine::next(
            mode,
            &cmd,
            common::module::is_degraded(),
            rail_enabled,
            any_tx,
        );

        match (mode, new_mode) {
            (Mode::StandBy, Mode::WarmUp(WarmUpPhase::PowerSettle)) => {
                common::module::clear_degraded();
                crate::hardware::Hardware::reset_ready();
                RAIL_SETTLED.reset();
                settle_deadline = embassy_time::Instant::now() + POWER_SETTLE_TIMEOUT;
            }
            (_, Mode::CoolDown) if mode != Mode::CoolDown => {
                crate::hardware::Hardware::reset_shutdown();
            }
            (_, Mode::Rx) if matches!(cmd, ModeCommand::SetRx) => {
                ptt_front = false;
                ptt_rear = false;
                ptt_cat = false;
                ptt_mic = false;
                tone_held = false;
                vox_active = false;
                cw_key_active = false;
            }
            _ => {}
        }

        if new_mode != mode {
            mode = new_mode;
            MODE.sender().send(mode);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLE: Mode = Mode::WarmUp(WarmUpPhase::PowerSettle);
    const INIT: Mode = Mode::WarmUp(WarmUpPhase::Init);

    fn next(mode: Mode, cmd: ModeCommand) -> Mode {
        ModeMachine::next(mode, &cmd, false, true, false)
    }

    #[test]
    fn power_toggle_walks_standby_settle_standby_and_init_cooldown() {
        assert_eq!(next(Mode::StandBy, ModeCommand::PowerToggle), SETTLE);
        assert_eq!(next(SETTLE, ModeCommand::PowerToggle), Mode::StandBy);
        assert_eq!(next(INIT, ModeCommand::PowerToggle), Mode::CoolDown);
    }

    #[test]
    fn rail_settled_enters_init_only_from_settle_with_the_rail_on() {
        assert_eq!(next(SETTLE, ModeCommand::RailSettled), INIT);
        assert_eq!(next(Mode::Rx, ModeCommand::RailSettled), Mode::Rx);
        assert_eq!(next(INIT, ModeCommand::RailSettled), INIT);
        assert_eq!(
            ModeMachine::next(SETTLE, &ModeCommand::RailSettled, false, false, false),
            SETTLE
        );
    }

    #[test]
    fn settle_timeout_and_faults_return_to_standby() {
        assert_eq!(next(SETTLE, ModeCommand::SettleTimeout), Mode::StandBy);
        assert_eq!(next(Mode::Rx, ModeCommand::SettleTimeout), Mode::Rx);
        assert_eq!(next(SETTLE, ModeCommand::PowerFault), Mode::StandBy);
    }

    #[test]
    fn set_rx_is_ignored_in_settle_and_degrades_after_a_failed_init() {
        assert_eq!(next(SETTLE, ModeCommand::SetRx), SETTLE);
        assert_eq!(next(INIT, ModeCommand::SetRx), Mode::Rx);
        assert_eq!(
            ModeMachine::next(INIT, &ModeCommand::SetRx, true, true, false),
            Mode::Degraded
        );
    }
}
