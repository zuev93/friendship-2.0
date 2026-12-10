use embassy_futures::select::{select, Either};
use embassy_time::Instant;

use common::protocol_types::MenuCommand;

use crate::app::{
    events::{BAND, FILTER, IF_GAIN_MODE, PRESELECTOR_MODE, RF_GAIN_MODE, TRANSMIT_MODE, VOLUME},
    tasks::arbiters::{
        filter::{FilterCommand, FILTER_CMD},
        frequency::{BandCommand, BAND_CMD},
        if_gain_mode::{IfGainModeCommand, IF_GAIN_MODE_CMD},
        preselector_mode::PRESELECTOR_MODE_CMD,
        rf_gain_mode::{RfGainModeCommand, RF_GAIN_MODE_CMD},
        rf_power::RF_POWER_CMD,
        squelch::{SquelchCommand, SQUELCH_CMD},
        transmit_mode::{TransmitModeCommand, TRANSMIT_MODE_CMD},
        volume::VolumeCmd,
    },
    types::{Band, FilterType, IfGainMode, PreselectorMode, RfGainMode, TransmitMode},
};
use crate::front_panel::cursor_fields::{CursorField, PreselectorControl};
use crate::front_panel::events::{
    CursorCommand, CursorState, CURSOR_CMD, CURSOR_STATE, MENU_CMD_QUEUE, MENU_ENCODER_EVENTS,
};
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

const ITEM_COUNT: u8 = CursorField::COUNT;
const LONG_PRESS_MS: u64 = 1000;
const STEP_SIZE: i16 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
enum CursorMode {
    Browsing,
    Editing,
    Menu,
}

enum SavedValue {
    None,
    Band(Band),
    TransmitMode(TransmitMode),
    AgcMode(IfGainMode),
    RfGainMode(RfGainMode),
    Preselector(PreselectorMode),
    Filter(FilterType),
    Continuous,
    Volume(i16),
}

#[instrumented(TaskId::CursorTask)]
#[embassy_executor::task]
pub async fn cursor_task() {
    let mut mode = CursorMode::Browsing;
    let mut cursor_index: u8 = 0;
    let mut press_time = Instant::now();
    let mut saved_value = SavedValue::None;
    let mut accumulated_delta: i16 = 0;
    let mut menu_depth: u8 = 0;

    let mut menu_encoder_rcv = MENU_ENCODER_EVENTS.receiver().unwrap();

    publish_cursor(cursor_index, false);

    loop {
        match mode {
            CursorMode::Browsing => {
                match select(CURSOR_CMD.receive(), menu_encoder_rcv.changed()).await {
                    Either::First(cmd) => match cmd {
                        CursorCommand::OkPress => {
                            press_time = Instant::now();
                        }
                        CursorCommand::OkRelease => {
                            let held_ms = Instant::now().duration_since(press_time).as_millis();
                            if held_ms >= LONG_PRESS_MS {
                                mode = CursorMode::Menu;
                                menu_depth = 0;
                                MENU_CMD_QUEUE.send(MenuCommand::Ok).await;
                                publish_cursor(0xFF, false);
                            } else {
                                saved_value = snapshot_value(cursor_index);
                                accumulated_delta = 0;
                                mode = CursorMode::Editing;
                                publish_cursor(cursor_index, true);
                            }
                        }
                        CursorCommand::Cancel => {}
                    },
                    Either::Second(delta) => {
                        cursor_index = ((cursor_index + ITEM_COUNT) as i8 + delta)
                            .rem_euclid(ITEM_COUNT as i8)
                            as u8;
                        publish_cursor(cursor_index, false);
                    }
                }
            }
            CursorMode::Editing => {
                match select(CURSOR_CMD.receive(), menu_encoder_rcv.changed()).await {
                    Either::First(cmd) => match cmd {
                        CursorCommand::OkPress | CursorCommand::OkRelease => {
                            mode = CursorMode::Browsing;
                            saved_value = SavedValue::None;
                            publish_cursor(cursor_index, false);
                        }
                        CursorCommand::Cancel => {
                            revert_value(&saved_value, accumulated_delta, cursor_index);
                            mode = CursorMode::Browsing;
                            saved_value = SavedValue::None;
                            publish_cursor(cursor_index, false);
                        }
                    },
                    Either::Second(delta) => {
                        dispatch_edit(cursor_index, delta);
                        if CursorField::from_index(cursor_index) != Some(CursorField::Volume) {
                            accumulated_delta += delta as i16 * STEP_SIZE;
                        }
                    }
                }
            }
            CursorMode::Menu => {
                match select(CURSOR_CMD.receive(), menu_encoder_rcv.changed()).await {
                    Either::First(cmd) => match cmd {
                        CursorCommand::OkPress => {
                            menu_depth += 1;
                            MENU_CMD_QUEUE.send(MenuCommand::Ok).await;
                        }
                        CursorCommand::OkRelease => {}
                        CursorCommand::Cancel => {
                            if menu_depth == 0 {
                                MENU_CMD_QUEUE.send(MenuCommand::Cancel).await;
                                mode = CursorMode::Browsing;
                                publish_cursor(cursor_index, false);
                            } else {
                                menu_depth -= 1;
                                MENU_CMD_QUEUE.send(MenuCommand::Cancel).await;
                            }
                        }
                    },
                    Either::Second(delta) => {
                        MENU_CMD_QUEUE.send(MenuCommand::Scroll(delta)).await;
                    }
                }
            }
        }
    }
}

fn publish_cursor(index: u8, editing: bool) {
    CURSOR_STATE.sender().send(CursorState { index, editing });
}

fn snapshot_value(index: u8) -> SavedValue {
    match CursorField::from_index(index) {
        Some(CursorField::Band) => BAND
            .try_get()
            .map(SavedValue::Band)
            .unwrap_or(SavedValue::None),
        Some(CursorField::TransmitMode) => TRANSMIT_MODE
            .try_get()
            .map(SavedValue::TransmitMode)
            .unwrap_or(SavedValue::None),
        Some(CursorField::Agc) => IF_GAIN_MODE
            .try_get()
            .map(SavedValue::AgcMode)
            .unwrap_or(SavedValue::None),
        Some(CursorField::RfGain) => RF_GAIN_MODE
            .try_get()
            .map(SavedValue::RfGainMode)
            .unwrap_or(SavedValue::None),
        Some(CursorField::Preselector) => PRESELECTOR_MODE
            .try_get()
            .map(SavedValue::Preselector)
            .unwrap_or(SavedValue::None),
        Some(CursorField::Filter) => FILTER
            .try_get()
            .map(SavedValue::Filter)
            .unwrap_or(SavedValue::None),
        Some(CursorField::RfPower) | Some(CursorField::Squelch) => SavedValue::Continuous,
        Some(CursorField::Volume) => VOLUME
            .try_get()
            .map(|v| SavedValue::Volume(v.raw()))
            .unwrap_or(SavedValue::Volume(500)),
        None => SavedValue::None,
    }
}

fn dispatch_edit(index: u8, delta: i8) {
    match CursorField::from_index(index) {
        Some(CursorField::Band) => {
            if delta > 0 {
                BAND_CMD.signal(BandCommand::Up);
            } else {
                BAND_CMD.signal(BandCommand::Down);
            }
        }
        Some(CursorField::TransmitMode) => {
            TRANSMIT_MODE_CMD.signal(TransmitModeCommand::Cycle);
        }
        Some(CursorField::Agc) => {
            IF_GAIN_MODE_CMD.signal(IfGainModeCommand::Toggle);
        }
        Some(CursorField::RfGain) => {
            RF_GAIN_MODE_CMD.signal(RfGainModeCommand::Cycle);
        }
        Some(CursorField::Preselector) => {
            let current = PRESELECTOR_MODE.try_get().unwrap_or_default();
            PRESELECTOR_MODE_CMD.signal(PreselectorControl::step(current, delta));
        }
        Some(CursorField::Filter) => {
            FILTER_CMD.signal(FilterCommand::Cycle);
        }
        Some(CursorField::RfPower) => {
            RF_POWER_CMD.signal(delta as i16 * STEP_SIZE);
        }
        Some(CursorField::Volume) => {
            VolumeCmd::from_encoder(delta);
        }
        Some(CursorField::Squelch) => {
            SQUELCH_CMD.signal(SquelchCommand::Delta(delta as i16 * STEP_SIZE));
        }
        None => {}
    }
}

fn revert_value(saved: &SavedValue, accumulated_delta: i16, cursor_index: u8) {
    match saved {
        SavedValue::Band(band) => {
            BAND_CMD.signal(BandCommand::Set(*band));
        }
        SavedValue::TransmitMode(tm) => {
            TRANSMIT_MODE_CMD.signal(TransmitModeCommand::Set(*tm));
        }
        SavedValue::AgcMode(agc) => {
            IF_GAIN_MODE_CMD.signal(IfGainModeCommand::Set(*agc));
        }
        SavedValue::RfGainMode(rf) => {
            RF_GAIN_MODE_CMD.signal(RfGainModeCommand::Set(*rf));
        }
        SavedValue::Preselector(p) => {
            PRESELECTOR_MODE_CMD.signal(*p);
        }
        SavedValue::Filter(f) => {
            FILTER_CMD.signal(FilterCommand::Set(*f));
        }
        SavedValue::Continuous => match CursorField::from_index(cursor_index) {
            Some(CursorField::RfPower) => RF_POWER_CMD.signal(-accumulated_delta),
            Some(CursorField::Squelch) => {
                SQUELCH_CMD.signal(SquelchCommand::Delta(-accumulated_delta))
            }
            _ => {}
        },
        SavedValue::Volume(raw) => VolumeCmd::set(*raw),
        SavedValue::None => {}
    }
}
