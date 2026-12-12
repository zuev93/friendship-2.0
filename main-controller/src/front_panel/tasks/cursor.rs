use embassy_futures::select::{select, Either};

use common::protocol_types::MenuCommand;

use crate::app::{
    events::{BAND, FILTER, IF_GAIN_MODE, PRESELECTOR_MODE, RF_GAIN_MODE, TRANSMIT_MODE},
    tasks::arbiters::{
        filter::{FilterCommand, FILTER_CMD},
        frequency::{BandCommand, BAND_CMD},
        if_gain_mode::{IfGainModeCommand, IF_GAIN_MODE_CMD},
        preselector_mode::PRESELECTOR_MODE_CMD,
        rf_gain_mode::{RfGainModeCommand, RF_GAIN_MODE_CMD},
        transmit_mode::{TransmitModeCommand, TRANSMIT_MODE_CMD},
        volume::VolumeCmd,
    },
    types::{Band, FilterType, IfGainMode, PreselectorMode, RfGainMode, TransmitMode},
};
use crate::front_panel::cursor_fields::{CursorField, PreselectorControl};
use crate::front_panel::events::{
    CursorCommand, CursorState, EncoderEvent, CURSOR_CMD, CURSOR_STATE, ENCODER_EVENTS,
    MENU_CMD_QUEUE, MENU_ENCODER_EVENTS,
};
use crate::front_panel::types::EncoderFunction;
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

const MENU_OPEN: u8 = 0xFF;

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
    Volume(i16),
    /// Turned through the knob's ring function; reverted by turning back.
    Ring(EncoderFunction),
}

/// MULTI (SW10 inner ring and push). Browse walks the fields in panel order,
/// a short push edits or commits, a long push backs out: edit -> revert,
/// browse -> home, home -> menu, menu -> up a level (the front closes it at the top).
#[instrumented(TaskId::CursorTask)]
#[embassy_executor::task]
pub async fn cursor_task() {
    let mut mode = CursorMode::Browsing;
    let mut cursor_index: u8 = CursorField::HOME;
    let mut saved_value = SavedValue::None;
    let mut turned: i16 = 0;

    let mut menu_encoder_rcv = MENU_ENCODER_EVENTS.receiver().unwrap();

    publish_cursor(cursor_index, false);

    loop {
        let event = select(CURSOR_CMD.receive(), menu_encoder_rcv.changed()).await;
        match (mode, event) {
            (CursorMode::Browsing, Either::First(CursorCommand::Enter)) => {
                saved_value = snapshot_value(cursor_index);
                turned = 0;
                mode = CursorMode::Editing;
                publish_cursor(cursor_index, true);
            }
            (CursorMode::Browsing, Either::First(CursorCommand::Back)) => {
                if cursor_index != CursorField::HOME {
                    cursor_index = CursorField::HOME;
                    publish_cursor(cursor_index, false);
                } else {
                    mode = CursorMode::Menu;
                    MENU_CMD_QUEUE.send(MenuCommand::Ok).await;
                    publish_cursor(MENU_OPEN, false);
                }
            }
            (CursorMode::Browsing, Either::Second(delta)) => {
                cursor_index = CursorField::step(cursor_index, delta);
                publish_cursor(cursor_index, false);
            }
            (CursorMode::Editing, Either::First(CursorCommand::Enter)) => {
                mode = CursorMode::Browsing;
                saved_value = SavedValue::None;
                publish_cursor(cursor_index, false);
            }
            (CursorMode::Editing, Either::First(CursorCommand::Back)) => {
                revert_value(&saved_value, turned).await;
                mode = CursorMode::Browsing;
                saved_value = SavedValue::None;
                publish_cursor(cursor_index, false);
            }
            (CursorMode::Editing, Either::Second(delta)) => {
                dispatch_edit(cursor_index, delta).await;
                turned += delta as i16;
            }
            (CursorMode::Menu, Either::First(CursorCommand::Enter)) => {
                MENU_CMD_QUEUE.send(MenuCommand::Ok).await;
            }
            (CursorMode::Menu, Either::First(CursorCommand::Back)) => {
                MENU_CMD_QUEUE.send(MenuCommand::Cancel).await;
            }
            (CursorMode::Menu, Either::First(CursorCommand::MenuClosed)) => {
                mode = CursorMode::Browsing;
                publish_cursor(cursor_index, false);
            }
            (CursorMode::Menu, Either::Second(delta)) => {
                MENU_CMD_QUEUE.send(MenuCommand::Scroll(delta)).await;
            }
            (_, Either::First(CursorCommand::MenuClosed)) => {}
        }
    }
}

fn publish_cursor(index: u8, editing: bool) {
    CURSOR_STATE.sender().send(CursorState { index, editing });
}

fn snapshot_value(index: u8) -> SavedValue {
    let Some(field) = CursorField::from_index(index) else {
        return SavedValue::None;
    };
    if let Some(ring) = field.ring() {
        return SavedValue::Ring(ring);
    }
    match field {
        CursorField::Band => BAND.try_get().map(SavedValue::Band),
        CursorField::TransmitMode => TRANSMIT_MODE.try_get().map(SavedValue::TransmitMode),
        CursorField::Agc => IF_GAIN_MODE.try_get().map(SavedValue::AgcMode),
        CursorField::RfGain => RF_GAIN_MODE.try_get().map(SavedValue::RfGainMode),
        CursorField::Preselector => PRESELECTOR_MODE.try_get().map(SavedValue::Preselector),
        CursorField::Bandwidth => FILTER.try_get().map(SavedValue::Filter),
        CursorField::Volume => Some(SavedValue::Volume(VolumeCmd::current_raw())),
        _ => None,
    }
    .unwrap_or(SavedValue::None)
}

async fn turn(function: EncoderFunction, delta: i8) {
    ENCODER_EVENTS.send(EncoderEvent { function, delta }).await;
}

async fn dispatch_edit(index: u8, delta: i8) {
    let Some(field) = CursorField::from_index(index) else {
        return;
    };
    if let Some(ring) = field.ring() {
        turn(ring, delta).await;
        return;
    }
    match field {
        CursorField::Band => {
            BAND_CMD.signal(if delta > 0 { BandCommand::Up } else { BandCommand::Down });
        }
        CursorField::TransmitMode => TRANSMIT_MODE_CMD.signal(TransmitModeCommand::Cycle),
        CursorField::Agc => IF_GAIN_MODE_CMD.signal(IfGainModeCommand::Toggle),
        CursorField::RfGain => RF_GAIN_MODE_CMD.signal(RfGainModeCommand::Cycle),
        CursorField::Preselector => {
            let current = PRESELECTOR_MODE.try_get().unwrap_or_default();
            PRESELECTOR_MODE_CMD.signal(PreselectorControl::step(current, delta));
        }
        CursorField::Bandwidth => turn(EncoderFunction::FilterWidth, delta).await,
        CursorField::Volume => turn(EncoderFunction::Volume, delta).await,
        _ => {}
    }
}

async fn revert_value(saved: &SavedValue, turned: i16) {
    match saved {
        SavedValue::Band(band) => BAND_CMD.signal(BandCommand::Set(*band)),
        SavedValue::TransmitMode(tm) => TRANSMIT_MODE_CMD.signal(TransmitModeCommand::Set(*tm)),
        SavedValue::AgcMode(agc) => IF_GAIN_MODE_CMD.signal(IfGainModeCommand::Set(*agc)),
        SavedValue::RfGainMode(rf) => RF_GAIN_MODE_CMD.signal(RfGainModeCommand::Set(*rf)),
        SavedValue::Preselector(p) => PRESELECTOR_MODE_CMD.signal(*p),
        SavedValue::Filter(f) => FILTER_CMD.signal(FilterCommand::Set(*f)),
        SavedValue::Volume(raw) => VolumeCmd::set(*raw),
        SavedValue::Ring(function) => {
            let mut left = -turned;
            while left != 0 {
                let chunk = left.clamp(i8::MIN as i16, i8::MAX as i16);
                turn(*function, chunk as i8).await;
                left -= chunk;
            }
        }
        SavedValue::None => {}
    }
}
