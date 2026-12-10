use embassy_futures::select::{
    select4, select6, Either4, Either6,
};

use crate::runtime_stats::TaskId;
use crate::{
    app::events::{
        BAND, CLARIFIER_MODE, CLARIFIER_VALUE, COUPLER_METRICS, FILTER, FREQUENCY, IF_GAIN_MODE,
        MICROPHONE, MODE, NB_ACTIVE, PRESELECTOR_MODE, RF_GAIN_MODE, RF_POWER, SQUELCH, TRANSMIT_MODE, VOLUME,
    },
    app::types::{Band, ClarifierMode, IfGainMode, Mode, PreselectorMode, RfGainMode, TransmitMode},
    front_panel::{
        events::{CURSOR_STATE, POWER_ENCODER_MIC_MODE},
        tasks::spi_receiver::handle_response_packet,
        types::ControlBusType,
    },
    main_board::events::CURRENT_RSSI2,
};
use common::protocol_types::RadioStateCommand;
use druzhba_macros::instrumented;

#[instrumented(TaskId::RadioState)]
#[embassy_executor::task]
pub async fn radio_state_task(control_bus: ControlBusType) {
    let mut rssi_dbm: i8 = -120;
    let mut forward_power_mw: u16 = 0;
    let mut vswr_x100: u16 = 100;
    let mut mode = Mode::StandBy;
    let mut transmit_mode = TransmitMode::Usb;
    let mut agc_mode = IfGainMode::Manual;
    let mut rf_gain_mode = RfGainMode::Normal;
    let mut preselector = PreselectorMode::default();
    let mut filter_bw_hz: u16 = 2400;
    let mut frequency: u32 = 7_100_000;
    let mut band = Band::Band40m;
    let mut nb_active = false;
    let mut clarifier_mode = ClarifierMode::Off;
    let mut clarifier_raw: i16 = 500;
    let mut rf_power_centipercent: u16 = 5000;
    let mut volume_raw: i16 = 500;
    let mut squelch_raw: i16 = 0;
    let mut microphone_raw: i16 = 300;
    let mut power_enc_mic: bool = false;
    let mut cursor_index: u8 = 0xFF;
    let mut cursor_editing: bool = false;

    let mut rssi_rcv = CURRENT_RSSI2.receiver().unwrap();
    let mut coupler_rcv = COUPLER_METRICS.receiver().unwrap();
    let mut mode_rcv = MODE.receiver().unwrap();
    let mut transmit_mode_rcv = TRANSMIT_MODE.receiver().unwrap();
    let mut if_gain_mode_rcv = IF_GAIN_MODE.receiver().unwrap();
    let mut rf_gain_mode_rcv = RF_GAIN_MODE.receiver().unwrap();
    let mut preselector_rcv = PRESELECTOR_MODE.receiver().unwrap();
    let mut filter_rcv = FILTER.receiver().unwrap();
    let mut frequency_rcv = FREQUENCY.receiver().unwrap();
    let mut band_rcv = BAND.receiver().unwrap();
    let mut nb_active_rcv = NB_ACTIVE.receiver().unwrap();
    let mut clarifier_mode_rcv = CLARIFIER_MODE.receiver().unwrap();
    let mut clarifier_value_rcv = CLARIFIER_VALUE.receiver().unwrap();
    let mut rf_power_rcv = RF_POWER.receiver().unwrap();
    let mut volume_rcv = VOLUME.receiver().unwrap();
    let mut squelch_rcv = SQUELCH.receiver().unwrap();
    let mut mic_rcv = MICROPHONE.receiver().unwrap();
    let mut power_enc_mic_rcv = POWER_ENCODER_MIC_MODE.receiver().unwrap();
    let mut cursor_state_rcv = CURSOR_STATE.receiver().unwrap();

    loop {
        match select4(
            select6(
                rssi_rcv.changed(),
                coupler_rcv.changed(),
                mode_rcv.changed(),
                transmit_mode_rcv.changed(),
                if_gain_mode_rcv.changed(),
                rf_gain_mode_rcv.changed(),
            ),
            select6(
                filter_rcv.changed(),
                frequency_rcv.changed(),
                band_rcv.changed(),
                nb_active_rcv.changed(),
                clarifier_mode_rcv.changed(),
                clarifier_value_rcv.changed(),
            ),
            select6(
                rf_power_rcv.changed(),
                volume_rcv.changed(),
                squelch_rcv.changed(),
                cursor_state_rcv.changed(),
                mic_rcv.changed(),
                power_enc_mic_rcv.changed(),
            ),
            preselector_rcv.changed(),
        )
        .await
        {
            Either4::First(first) => match first {
                Either6::First(rssi) => {
                    rssi_dbm = rssi.dbm;
                }
                Either6::Second(metrics) => {
                    forward_power_mw = (metrics.forward_w * 1000.0) as u16;
                    vswr_x100 = (metrics.vswr * 100.0) as u16;
                }
                Either6::Third(m) => {
                    mode = m;
                }
                Either6::Fourth(tm) => {
                    transmit_mode = tm;
                }
                Either6::Fifth(agc) => {
                    agc_mode = agc;
                }
                Either6::Sixth(rf) => {
                    rf_gain_mode = rf;
                }
            },
            Either4::Second(second) => match second {
                Either6::First(f) => {
                    filter_bw_hz = f.bandwidth_hz() as u16;
                }
                Either6::Second(f) => {
                    frequency = f;
                }
                Either6::Third(b) => {
                    band = b;
                }
                Either6::Fourth(nb) => {
                    nb_active = nb;
                }
                Either6::Fifth(cm) => {
                    clarifier_mode = cm;
                }
                Either6::Sixth(cv) => {
                    clarifier_raw = cv.raw();
                }
            },
            Either4::Third(third) => match third {
                Either6::First(rp) => {
                    rf_power_centipercent = rp.centipercent;
                }
                Either6::Second(vol) => {
                    volume_raw = vol.raw();
                }
                Either6::Third(sql) => {
                    squelch_raw = sql.raw();
                }
                Either6::Fourth(cs) => {
                    cursor_index = cs.index;
                    cursor_editing = cs.editing;
                }
                Either6::Fifth(mic) => {
                    microphone_raw = mic.raw();
                }
                Either6::Sixth(mic_mode) => {
                    power_enc_mic = mic_mode;
                }
            },
            Either4::Fourth(p) => {
                preselector = p;
            }
        }

        let band_u8 = match band {
            Band::Band160m => 0,
            Band::Band80m => 1,
            Band::Band40m => 2,
            Band::Band30m => 3,
            Band::Band20m => 4,
            Band::Band17m => 5,
            Band::Band15m => 6,
            Band::Band12m => 7,
            Band::Band10m => 8,
        };

        let clarifier_mode_u8 = match clarifier_mode {
            ClarifierMode::Off => 0,
            ClarifierMode::Rit => 1,
            ClarifierMode::XIT => 2,
        };

        let cmd = RadioStateCommand {
            rssi_dbm,
            forward_power_mw,
            vswr_x100,
            mode,
            transmit_mode,
            agc_mode,
            rf_gain_mode,
            preselector,
            filter_bw_hz,
            frequency,
            band: band_u8,
            nb_active,
            clarifier_mode: clarifier_mode_u8,
            clarifier_raw,
            rf_power_centipercent,
            volume_raw,
            squelch_raw,
            microphone_raw,
            power_enc_mic,
            cursor_index,
            cursor_editing,
        };

        let response = {
            let mut spi = crate::bus_lock!(control_bus);
            spi.send(&cmd).await
        };

        if let Ok(response_packet) = response {
            handle_response_packet(&response_packet).await;
        }
    }
}
