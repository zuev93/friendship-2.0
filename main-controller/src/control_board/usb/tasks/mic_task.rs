use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::usb::Driver;

use crate::app::events::USB_AUDIO_RX;
use crate::control_board::usb::mic_ring::{MicRing, PACKET_BYTES};
use crate::control_board::usb::uac_mic::{ControlMonitor, Stream};
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

type UsbDriver = Driver<'static, stm_peripherals::USB>;

#[instrumented(TaskId::MicTask)]
#[embassy_executor::task]
pub async fn mic_task(mut stream: Stream<'static, UsbDriver>, control: ControlMonitor) {
    let mut packet = [0u8; PACKET_BYTES];

    loop {
        stream.wait_connection().await;
        let mut ring = MicRing::new();
        while USB_AUDIO_RX.try_receive().is_ok() {}

        loop {
            while let Ok(buf) = USB_AUDIO_RX.try_receive() {
                ring.push_buffer(&buf);
            }

            ring.pop_packet(&mut packet, control.muted());

            if stream.write_packet(&packet).await.is_err() {
                break;
            }
        }
    }
}
