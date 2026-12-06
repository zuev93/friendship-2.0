#[cfg(target_os = "none")]
use crate::runtime_stats::TaskId;
#[cfg(target_os = "none")]
use druzhba_macros::instrumented;
#[cfg(target_os = "none")]
use embassy_futures::join::join;
#[cfg(target_os = "none")]
use embassy_futures::select::{select, select3, Either, Either3};

#[cfg(target_os = "none")]
use crate::app::events::{FRONT_PANEL_LINK_READY, MODE, MODE_CMD, POWER_READY};
#[cfg(target_os = "none")]
use crate::control_board::events::{EmergencyReason, PA_EMERGENCY, POWER_EMERGENCY};
#[cfg(target_os = "none")]
use crate::app::types::Mode;

pub enum ModeCommand {
    PowerToggle,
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
            Mode::WarmUp => {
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
            ModeCommand::PowerToggle | ModeCommand::SetRx | ModeCommand::PowerFault => {}
        }

        let any_tx =
            ptt_front || ptt_rear || ptt_cat || ptt_mic || tone_held || vox_active || cw_key_active;

        let new_mode = match cmd {
            ModeCommand::PowerFault => Mode::StandBy,
            ModeCommand::PowerToggle => {
                if mode == Mode::StandBy {
                    common::module::clear_degraded();
                    crate::hardware::Hardware::reset_ready();
                    Mode::WarmUp
                } else if mode == Mode::CoolDown {
                    Mode::StandBy
                } else {
                    crate::hardware::Hardware::reset_shutdown();
                    Mode::CoolDown
                }
            }
            ModeCommand::SetRx => {
                if mode == Mode::CoolDown {
                    Mode::StandBy
                } else if mode == Mode::WarmUp && common::module::is_degraded() {
                    Mode::Degraded
                } else if mode == Mode::WarmUp || mode == Mode::StandBy || mode == Mode::Tx {
                    ptt_front = false;
                    ptt_rear = false;
                    ptt_cat = false;
                    ptt_mic = false;
                    tone_held = false;
                    vox_active = false;
                    cw_key_active = false;
                    Mode::Rx
                } else {
                    mode
                }
            }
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
        };

        if new_mode != mode {
            mode = new_mode;
            MODE.sender().send(mode);
        }
    }
}
