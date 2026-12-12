use druzhba_macros::instrumented;
use embassy_futures::select::{select3, Either3};
use embassy_time::{Instant, Timer};

use crate::app::tasks::arbiters::{
    clarifier_value::CLARIFIER_VALUE_CMD,
    compression::COMPRESSION_CMD,
    cw_keyer::{CwKeyerCommand, CW_KEYER_CMD},
    cw_peak_width::CW_PEAK_WIDTH_CMD,
    cw_pitch::CW_PITCH_CMD,
    dsp_bandwidth::DSP_BANDWIDTH_CMD,
    dsp_shift::DSP_SHIFT_CMD,
    filter::{FilterCommand, FILTER_CMD},
    frequency::{BandCommand, FrequencyCommand, BAND_CMD, FREQUENCY_CMD},
    if_gain::IF_GAIN_CMD,
    microphone::MICROPHONE_CMD,
    nb_level::{NbLevelCommand, NB_LEVEL_CMD},
    nr_level::NR_LEVEL_CMD,
    rf_power::RF_POWER_CMD,
    rx_eq::{RxEqCommand, RX_EQ_CMD},
    scan::{ScanCommand, SCAN_CMD},
    squelch::{SquelchCommand, SQUELCH_CMD},
    tx_eq::{TxEqCommand, TX_EQ_CMD},
    volume::VolumeCmd,
    vox::{VoxCommand, VOX_CMD},
};
use crate::front_panel::events::{KnobCommand, ENCODER_EVENTS, KNOB_CMD, KNOB_STATE};
use crate::front_panel::knobs::{accumulate, detent_units, KnobLayers};
use crate::front_panel::types::EncoderFunction;
use crate::runtime_stats::TaskId;

const STEP_SIZE: i16 = 4;

/// Owns the knob layers: every ring turn is resolved through them, and push
/// actions that change a layer, the mute or the VFO step/lock arrive on `KNOB_CMD`.
#[instrumented(TaskId::Encoder)]
#[embassy_executor::task]
pub async fn encoder_task() {
    let encoder_rx = ENCODER_EVENTS.receiver();
    let knob_rx = KNOB_CMD.receiver();
    let mut knobs = KnobLayers::new();
    let mut mute_restore: i16 = 0;
    KNOB_STATE.sender().send(knobs.snapshot());

    loop {
        let deadline = knobs
            .next_deadline()
            .map(Instant::from_millis)
            .unwrap_or(Instant::MAX);
        let before = knobs.snapshot();
        match select3(encoder_rx.receive(), knob_rx.receive(), Timer::at(deadline))
        .await
        {
            Either3::First(event) => {
                let now = Instant::now().as_millis();
                let Some(function) = knobs.resolve(event.function, now) else {
                    continue;
                };
                if function == EncoderFunction::Volume && knobs.muted {
                    knobs.muted = false;
                    VolumeCmd::set(mute_restore);
                }
                if function == EncoderFunction::Vfo {
                    SCAN_CMD.signal(ScanCommand::Stop);
                    let hz = event.delta as i32 * knobs.vfo_step_hz();
                    FREQUENCY_CMD.signal(FrequencyCommand::Delta(hz));
                } else {
                    apply(function, event.delta as i16);
                }
            }
            Either3::Second(cmd) => {
                let now = Instant::now().as_millis();
                match cmd {
                    KnobCommand::ToggleAlt(k) => knobs.toggle_alt(k, now),
                    KnobCommand::ToggleVfoLock => knobs.vfo_lock = !knobs.vfo_lock,
                    KnobCommand::ToggleVfoStep => knobs.vfo_coarse = !knobs.vfo_coarse,
                    KnobCommand::ToggleMute => {
                        if knobs.muted {
                            VolumeCmd::set(mute_restore);
                        } else {
                            mute_restore = VolumeCmd::current_raw();
                            VolumeCmd::set(0);
                        }
                        knobs.muted = !knobs.muted;
                    }
                }
            }
            Either3::Third(()) => {
                knobs.expire(Instant::now().as_millis());
            }
        }
        let after = knobs.snapshot();
        if after != before {
            KNOB_STATE.sender().send(after);
        }
    }
}

/// Applies `steps` detents of a resolved ring function. The VFO is handled by
/// the encoder task because its step size belongs to the knob layers.
pub fn apply(function: EncoderFunction, steps: i16) {
    let delta = steps * STEP_SIZE;
    let units = steps * detent_units(function);
    let plain = |v: &i16| Some(*v);
    match function {
        EncoderFunction::Band => {
            SCAN_CMD.signal(ScanCommand::Stop);
            if steps > 0 {
                BAND_CMD.signal(BandCommand::Up);
            } else if steps < 0 {
                BAND_CMD.signal(BandCommand::Down);
            }
        }
        EncoderFunction::Vfo | EncoderFunction::Menu => {}
        EncoderFunction::Volume => {
            VolumeCmd::from_encoder(steps.clamp(i8::MIN as i16, i8::MAX as i16) as i8);
        }
        EncoderFunction::Microphone => accumulate(&MICROPHONE_CMD, units, plain, |d| d),
        EncoderFunction::RfPower => accumulate(&RF_POWER_CMD, units, plain, |d| d),
        EncoderFunction::IfGain => accumulate(&IF_GAIN_CMD, units, plain, |d| d),
        EncoderFunction::Clarifier => accumulate(&CLARIFIER_VALUE_CMD, units, plain, |d| d),
        EncoderFunction::Squelch => accumulate(
            &SQUELCH_CMD,
            units,
            |c| match c {
                SquelchCommand::Delta(d) => Some(*d),
                _ => None,
            },
            SquelchCommand::Delta,
        ),
        EncoderFunction::NbLevel => accumulate(
            &NB_LEVEL_CMD,
            units,
            |c| match c {
                NbLevelCommand::Delta(d) => Some(*d),
                _ => None,
            },
            NbLevelCommand::Delta,
        ),
        EncoderFunction::NrLevel => accumulate(&NR_LEVEL_CMD, units, plain, |d| d),
        EncoderFunction::Compression => COMPRESSION_CMD.signal(delta),
        EncoderFunction::DspBandwidth => DSP_BANDWIDTH_CMD.signal(delta),
        EncoderFunction::DspShift => accumulate(&DSP_SHIFT_CMD, units, plain, |d| d),
        EncoderFunction::FilterWidth => accumulate(
            &FILTER_CMD,
            units,
            |c| match c {
                FilterCommand::Step(d) => Some(*d),
                _ => None,
            },
            FilterCommand::Step,
        ),
        EncoderFunction::CwPeakWidth => CW_PEAK_WIDTH_CMD.signal(delta),
        EncoderFunction::CwPitch => CW_PITCH_CMD.signal(delta),
        EncoderFunction::TxEqLow => TX_EQ_CMD.signal(TxEqCommand::SetLow(steps as i8)),
        EncoderFunction::TxEqMid => TX_EQ_CMD.signal(TxEqCommand::SetMid(steps as i8)),
        EncoderFunction::TxEqHigh => TX_EQ_CMD.signal(TxEqCommand::SetHigh(steps as i8)),
        EncoderFunction::RxEqLow => RX_EQ_CMD.signal(RxEqCommand::SetLow(steps as i8)),
        EncoderFunction::RxEqMid => RX_EQ_CMD.signal(RxEqCommand::SetMid(steps as i8)),
        EncoderFunction::RxEqHigh => RX_EQ_CMD.signal(RxEqCommand::SetHigh(steps as i8)),
        EncoderFunction::VoxGain => VOX_CMD.signal(VoxCommand::GainDelta(delta)),
        EncoderFunction::VoxDelay => VOX_CMD.signal(VoxCommand::DelayDelta(delta)),
        EncoderFunction::VoxAntiTrip => VOX_CMD.signal(VoxCommand::AntiTripDelta(delta)),
        EncoderFunction::ScanStep => SCAN_CMD.signal(ScanCommand::StepDelta(delta)),
        EncoderFunction::ScanResume => SCAN_CMD.signal(ScanCommand::ResumeDelta(steps)),
        EncoderFunction::CwWpm => CW_KEYER_CMD.signal(CwKeyerCommand::WpmDelta(steps as i8)),
        EncoderFunction::CwWeight => {
            CW_KEYER_CMD.signal(CwKeyerCommand::WeightDelta(steps as i8))
        }
        EncoderFunction::CwBreakInDelay => {
            CW_KEYER_CMD.signal(CwKeyerCommand::BreakInDelayDelta(delta))
        }
    }
}

