use crate::app::events::{FREQUENCY, WATERFALL_LINE, WATERFALL_SPAN};
use crate::app::types::WaterfallLine;
use crate::front_panel::{tasks::spi_receiver::handle_response_packet, types::ControlBusType};
use crate::runtime_stats::TaskId;
use common::protocol_types::{SweepStatus, WaterfallLineCommand};
use druzhba_macros::instrumented;
use embassy_futures::select::{select, Either};

const DEFAULT_SPAN_HZ: u32 = 100_000;

#[instrumented(TaskId::WaterfallSender)]
#[embassy_executor::task]
pub async fn waterfall_sender_task(control_bus: ControlBusType) {
    let mut vfo_freq: u32 = FREQUENCY.try_get().unwrap_or(7_100_000);
    let mut span_hz: u32 = WATERFALL_SPAN.try_get().unwrap_or(DEFAULT_SPAN_HZ);
    let mut last_line = WaterfallLine::new();
    let mut waterfall_rcv = WATERFALL_LINE.receiver().unwrap();
    let mut frequency_rcv = FREQUENCY.receiver().unwrap();
    let mut span_rcv = WATERFALL_SPAN.anon_receiver();

    loop {
        match select(waterfall_rcv.changed(), frequency_rcv.changed()).await {
            Either::First(line) => {
                last_line = line;
                if let Some(freq) = frequency_rcv.try_changed() {
                    vfo_freq = freq;
                }
            }
            Either::Second(freq) => {
                vfo_freq = freq;
            }
        }

        if let Some(s) = span_rcv.try_changed() {
            span_hz = s;
        }

        let cmd = WaterfallLineCommand {
            center_freq: vfo_freq,
            span_hz,
            sweep_status: SweepStatus::Sweeping,
            live_start: last_line.live_start,
            live_end: last_line.live_end,
            bins: last_line.bins,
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
