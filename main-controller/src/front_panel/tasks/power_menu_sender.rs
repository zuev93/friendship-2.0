use common::protocol_types::PowerMenuData;
use embassy_futures::select::{select, Either};
use embassy_time::Ticker;

use crate::control_board::events::{PdContract, PowerTelemetry, PD_CONTRACT, POWER_TELEMETRY};
use crate::front_panel::{
    tasks::spi_receiver::handle_response_packet,
    types::ControlBusType,
};

const POWER_UPDATE_INTERVAL: embassy_time::Duration = embassy_time::Duration::from_millis(100);

#[embassy_executor::task]
pub async fn power_menu_sender_task(control_bus: ControlBusType) {
    let mut telemetry_rcv = POWER_TELEMETRY.receiver().unwrap();
    let mut contract_rcv = PD_CONTRACT.receiver().unwrap();
    let mut ticker = Ticker::every(POWER_UPDATE_INTERVAL);

    let mut last_telemetry = PowerTelemetry::default();
    let mut last_contract = PdContract::default();

    loop {
        match select(
            ticker.next(),
            select(telemetry_rcv.changed(), contract_rcv.changed()),
        )
        .await
        {
            Either::First(_) => {
                let data = PowerMenuData {
                    pd_voltage_mv: last_contract.voltage_mv,
                    pd_current_ma: last_contract.current_ma,
                    pd_power_mw: last_contract.power_mw,
                    vbus_voltage_mv: last_telemetry.vbus_voltage_mv,
                    vbus_current_ma: last_telemetry.vbus_current_ma,
                    vbus_power_mw: last_telemetry.vbus_power_mw,
                    pa_voltage_mv: last_telemetry.pa_voltage_mv,
                    pa_current_ma: last_telemetry.pa_current_ma,
                    pa_power_mw: last_telemetry.pa_power_mw,
                    rail_3v3_voltage_mv: last_telemetry.rail_3v3_voltage_mv,
                    rail_3v3_current_ma: last_telemetry.rail_3v3_current_ma,
                    rail_3v3_power_mw: last_telemetry.rail_3v3_power_mw,
                };

                let response = {
                    let mut spi = crate::bus_lock!(control_bus);
                    spi.send(&data).await
                };

                if let Ok(response_packet) = response {
                    handle_response_packet(&response_packet).await;
                }
            }
            Either::Second(Either::First(telemetry)) => {
                last_telemetry = telemetry;
            }
            Either::Second(Either::Second(contract)) => {
                last_contract = contract;
            }
        }
    }
}