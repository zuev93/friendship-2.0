use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::usb::Driver;

use crate::app::events::USB_AUDIO_RX;
use crate::consts::AUDIO_BUFFER_SIZE;
use crate::control_board::usb::uac_mic::{ControlMonitor, Stream, SAMPLES_PER_PACKET};
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

type UsbDriver = Driver<'static, stm_peripherals::USB>;

const PACKET_BYTES: usize = SAMPLES_PER_PACKET * 2;
const RING_LEN: usize = AUDIO_BUFFER_SIZE * 2;

struct SampleRing {
    buf: [u16; RING_LEN],
    head: usize,
    tail: usize,
    count: usize,
}

impl SampleRing {
    fn new() -> Self {
        Self {
            buf: [32768; RING_LEN],
            head: 0,
            tail: 0,
            count: 0,
        }
    }

    fn push_buffer(&mut self, samples: &[u16; AUDIO_BUFFER_SIZE]) {
        for &s in samples.iter() {
            if self.count == RING_LEN {
                self.tail = (self.tail + 1) % RING_LEN;
                self.count -= 1;
            }
            self.buf[self.head] = s;
            self.head = (self.head + 1) % RING_LEN;
            self.count += 1;
        }
    }

    fn available(&self) -> usize {
        self.count
    }

    fn pop_packet(&mut self, out: &mut [u8; PACKET_BYTES], muted: bool) {
        for i in 0..SAMPLES_PER_PACKET {
            let sample = if self.count > 0 {
                let s = self.buf[self.tail];
                self.tail = (self.tail + 1) % RING_LEN;
                self.count -= 1;
                s
            } else {
                32768u16
            };
            let signed = if muted {
                0i16
            } else {
                (sample as i32 - 32768) as i16
            };
            out[i * 2] = signed as u8;
            out[i * 2 + 1] = (signed >> 8) as u8;
        }
    }
}

#[instrumented(TaskId::MicTask)]
#[embassy_executor::task]
pub async fn mic_task(mut stream: Stream<'static, UsbDriver>, control: ControlMonitor) {
    let mut packet = [0u8; PACKET_BYTES];

    loop {
        stream.wait_connection().await;
        let mut ring = SampleRing::new();

        loop {
            while let Ok(buf) = USB_AUDIO_RX.try_receive() {
                ring.push_buffer(&buf);
            }

            if ring.available() < SAMPLES_PER_PACKET {
                match embassy_time::with_timeout(
                    embassy_time::Duration::from_millis(2),
                    USB_AUDIO_RX.receive(),
                )
                .await
                {
                    Ok(buf) => ring.push_buffer(&buf),
                    Err(_) => {}
                }
            }

            ring.pop_packet(&mut packet, control.muted());

            if stream.write_packet(&packet).await.is_err() {
                break;
            }
        }
    }
}
