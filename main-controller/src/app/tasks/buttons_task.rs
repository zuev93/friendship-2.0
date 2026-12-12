use druzhba_macros::instrumented;

use crate::app::{
    events::MODE_CMD,
    tasks::arbiters::{
        anf::{AnfCommand, ANF_CMD},
        audio_agc::{AudioAgcCommand, AUDIO_AGC_CMD},
        clarifier_mode::{ClarifierModeCommand, CLARIFIER_MODE_CMD},
        cw_keyer::{CwKeyerCommand, CW_KEYER_CMD},
        cw_peak::{CwPeakCommand, CW_PEAK_CMD},
        dsp_filter::{DspFilterCommand, DSP_FILTER_CMD},
        filter::{FilterCommand, FILTER_CMD},
        frequency::{BandCommand, BAND_CMD},
        if_gain_mode::{IfGainModeCommand, IF_GAIN_MODE_CMD},
        mode::ModeCommand,
        nr::{NrCommand, NR_CMD},
        rf_gain_mode::{RfGainModeCommand, RF_GAIN_MODE_CMD},
        rx_eq::{RxEqCommand, RX_EQ_CMD},
        scan::{ScanCommand, SCAN_CMD},
        squelch::{SquelchCommand, SQUELCH_CMD},
        tone::{ToneCommand, TONE_CMD},
        transmit_mode::{TransmitModeCommand, TRANSMIT_MODE_CMD},
        tx_eq::{TxEqCommand, TX_EQ_CMD},
        vox::{VoxCommand, VOX_CMD},
    },
};
use crate::front_panel::{
    events::{
        ButtonEvent, CursorCommand, KnobCommand, BUTTON_EVENTS, CURSOR_CMD, KNOB_CMD,
    },
    knobs::{Knob, Push, PushClassifier},
    types::ButtonFunction,
};
use crate::runtime_stats::TaskId;
use embassy_futures::select::{select, Either};
use embassy_time::{Instant, Timer};

#[instrumented(TaskId::Buttons)]
#[embassy_executor::task]
pub async fn buttons_task() {
    let button_rx = BUTTON_EVENTS.receiver();
    let mut pushes = PushClassifier::new();

    loop {
        let deadline = pushes
            .next_deadline()
            .map(Instant::from_millis)
            .unwrap_or(Instant::MAX);
        let event = match select(button_rx.receive(), Timer::at(deadline)).await {
            Either::First(event) => event,
            Either::Second(()) => {
                if let Some(push) = pushes.poll(Instant::now().as_millis()) {
                    knob_push(push).await;
                }
                continue;
            }
        };
        match event {
            ButtonEvent::Press(f) if PushClassifier::is_knob_push(f) => {
                pushes.press(f, Instant::now().as_millis());
            }
            ButtonEvent::Release(f) if PushClassifier::is_knob_push(f) => {
                if let Some(push) = pushes.release(f, Instant::now().as_millis()) {
                    knob_push(push).await;
                }
            }
            ButtonEvent::Release(ButtonFunction::Power) => {
                MODE_CMD.signal(ModeCommand::PowerToggle);
            }
            ButtonEvent::Press(ButtonFunction::Transmit) => {
                SCAN_CMD.signal(ScanCommand::Stop);
                MODE_CMD.signal(ModeCommand::PttFrontPress);
            }
            ButtonEvent::Release(ButtonFunction::Transmit) => {
                MODE_CMD.signal(ModeCommand::PttFrontRelease);
            }
            ButtonEvent::Press(ButtonFunction::Tone) => {
                SCAN_CMD.signal(ScanCommand::Stop);
                MODE_CMD.signal(ModeCommand::TonePress);
                TONE_CMD.signal(ToneCommand::Press);
            }
            ButtonEvent::Release(ButtonFunction::Tone) => {
                MODE_CMD.signal(ModeCommand::ToneRelease);
                TONE_CMD.signal(ToneCommand::Release);
            }
            ButtonEvent::Press(ButtonFunction::TransmitMode) => {
                TRANSMIT_MODE_CMD.signal(TransmitModeCommand::Cycle);
            }
            ButtonEvent::Press(ButtonFunction::Filter) => {
                FILTER_CMD.signal(FilterCommand::Cycle);
            }
            ButtonEvent::Press(ButtonFunction::RfGain) => {
                RF_GAIN_MODE_CMD.signal(RfGainModeCommand::Cycle);
            }
            ButtonEvent::Press(ButtonFunction::Agc) => {
                IF_GAIN_MODE_CMD.signal(IfGainModeCommand::Toggle);
            }
            ButtonEvent::Press(ButtonFunction::NoiseReduction) => {
                NR_CMD.signal(NrCommand::Toggle);
            }

            ButtonEvent::Press(ButtonFunction::AutoNotch) => {
                ANF_CMD.signal(AnfCommand::Toggle);
            }
            ButtonEvent::Press(ButtonFunction::CwPeak) => {
                CW_PEAK_CMD.signal(CwPeakCommand::Toggle);
            }
            ButtonEvent::Press(ButtonFunction::AudioAgc) => {
                AUDIO_AGC_CMD.signal(AudioAgcCommand::Cycle);
            }
            ButtonEvent::Press(ButtonFunction::DspFilter) => {
                DSP_FILTER_CMD.signal(DspFilterCommand::Toggle);
            }
            ButtonEvent::Press(ButtonFunction::TxEqualizer) => {
                TX_EQ_CMD.signal(TxEqCommand::Toggle);
            }
            ButtonEvent::Press(ButtonFunction::RxEqualizer) => {
                RX_EQ_CMD.signal(RxEqCommand::Toggle);
            }

            ButtonEvent::Press(ButtonFunction::Vox) => {
                VOX_CMD.signal(VoxCommand::Toggle);
            }

            ButtonEvent::Press(ButtonFunction::Scan) => {
                SCAN_CMD.signal(ScanCommand::Toggle);
            }

            ButtonEvent::Press(ButtonFunction::CwKeyMode) => {
                CW_KEYER_CMD.signal(CwKeyerCommand::CycleMode);
            }
            ButtonEvent::Press(ButtonFunction::CwPaddleSwap) => {
                CW_KEYER_CMD.signal(CwKeyerCommand::ToggleSwap);
            }

            ButtonEvent::Press(ButtonFunction::Power)
            | ButtonEvent::Press(ButtonFunction::NoiseBlanker)
            | ButtonEvent::Release(ButtonFunction::TransmitMode)
            | ButtonEvent::Release(ButtonFunction::Filter)
            | ButtonEvent::Release(ButtonFunction::RfGain)
            | ButtonEvent::Release(ButtonFunction::Agc)
            | ButtonEvent::Release(ButtonFunction::NoiseBlanker)
            | ButtonEvent::Release(ButtonFunction::NoiseReduction)
            | ButtonEvent::Release(ButtonFunction::AutoNotch)
            | ButtonEvent::Release(ButtonFunction::CwPeak)
            | ButtonEvent::Release(ButtonFunction::AudioAgc)
            | ButtonEvent::Release(ButtonFunction::DspFilter)
            | ButtonEvent::Release(ButtonFunction::TxEqualizer)
            | ButtonEvent::Release(ButtonFunction::RxEqualizer)
            | ButtonEvent::Release(ButtonFunction::Vox)
            | ButtonEvent::Release(ButtonFunction::Scan)
            | ButtonEvent::Release(ButtonFunction::CwKeyMode)
            | ButtonEvent::Release(ButtonFunction::CwPaddleSwap) => {}

            ButtonEvent::Press(ButtonFunction::IcomPtt) => {
                SCAN_CMD.signal(ScanCommand::Stop);
                MODE_CMD.signal(ModeCommand::PttMicPress);
            }
            ButtonEvent::Release(ButtonFunction::IcomPtt) => {
                MODE_CMD.signal(ModeCommand::PttMicRelease);
            }
            ButtonEvent::Press(ButtonFunction::IcomSql) => {
                SQUELCH_CMD.signal(SquelchCommand::Toggle);
            }
            ButtonEvent::Press(ButtonFunction::IcomUpDown)
            | ButtonEvent::PressUp(ButtonFunction::IcomUpDown) => {
                BAND_CMD.signal(BandCommand::Up);
            }
            ButtonEvent::PressDown(ButtonFunction::IcomUpDown) => {
                BAND_CMD.signal(BandCommand::Down);
            }

            ButtonEvent::Release(ButtonFunction::IcomSql)
            | ButtonEvent::Release(ButtonFunction::IcomUpDown)
            | ButtonEvent::PressUp(_)
            | ButtonEvent::PressDown(_) => {}

            ButtonEvent::Press(ButtonFunction::MultiPush)
            | ButtonEvent::Release(ButtonFunction::MultiPush)
            | ButtonEvent::Press(ButtonFunction::VfoPush)
            | ButtonEvent::Release(ButtonFunction::VfoPush)
            | ButtonEvent::Press(ButtonFunction::DspPush)
            | ButtonEvent::Release(ButtonFunction::DspPush)
            | ButtonEvent::Press(ButtonFunction::ClarifierPush)
            | ButtonEvent::Release(ButtonFunction::ClarifierPush)
            | ButtonEvent::Press(ButtonFunction::AfPush)
            | ButtonEvent::Release(ButtonFunction::AfPush) => {}
        }
    }
}

/// Short push = the knob's switch, long push = the knob's alternate
/// (docs/controls/README.md 3.1 rule 2 and 3).
async fn knob_push(push: Push) {
    match push {
        Push::Short(ButtonFunction::MultiPush) => CURSOR_CMD.send(CursorCommand::Enter).await,
        Push::Long(ButtonFunction::MultiPush) => CURSOR_CMD.send(CursorCommand::Back).await,
        Push::Short(ButtonFunction::VfoPush) => KNOB_CMD.send(KnobCommand::ToggleVfoStep).await,
        Push::Long(ButtonFunction::VfoPush) => KNOB_CMD.send(KnobCommand::ToggleVfoLock).await,
        Push::Short(ButtonFunction::DspPush) => DSP_FILTER_CMD.signal(DspFilterCommand::Toggle),
        Push::Long(ButtonFunction::DspPush) => {
            KNOB_CMD.send(KnobCommand::ToggleAlt(Knob::Shift)).await
        }
        Push::Short(ButtonFunction::ClarifierPush) => {
            CLARIFIER_MODE_CMD.signal(ClarifierModeCommand::Toggle)
        }
        Push::Long(ButtonFunction::ClarifierPush) => {
            KNOB_CMD.send(KnobCommand::ToggleAlt(Knob::Power)).await
        }
        Push::Short(ButtonFunction::AfPush) => KNOB_CMD.send(KnobCommand::ToggleMute).await,
        Push::Long(ButtonFunction::AfPush) => {
            KNOB_CMD.send(KnobCommand::ToggleAlt(Knob::Squelch)).await
        }
        Push::Short(_) | Push::Long(_) => {}
    }
}
