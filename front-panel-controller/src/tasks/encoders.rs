use embassy_executor::SendSpawner;
use embassy_time::Timer;

use crate::constants::QEI_POLL_INTERVAL;
use crate::hardware::{QeiEncoder, QeiEncoders, SoftwareEncoder, SoftwareEncoders};
use druzhba_front_panel_controller::state::output::{
    EncoderDirection, EncoderEvent, OutputEvent, OUTPUT_EVENTS,
};

pub fn spawn_tasks(
    spawner: SendSpawner,
    mut qei_encoders: QeiEncoders,
    mut software_encoders: SoftwareEncoders,
) {
    for i in 0..qei_encoders.encoders.len() {
        if let Some(encoder) = qei_encoders.encoders[i].take() {
            spawner.spawn(qei_encoder_task(i as u8, encoder).unwrap());
        }
    }

    for i in 0..software_encoders.encoders.len() {
        if let Some(encoder) = software_encoders.encoders[i].take() {
            spawner.spawn(
                software_encoder_task((i + qei_encoders.encoders.len()) as u8, encoder).unwrap(),
            );
        }
    }
}

#[embassy_executor::task(pool_size = 4)]
async fn qei_encoder_task(encoder_id: u8, encoder: QeiEncoder) {
    let mut last_count: u16 = encoder.count();
    let mut accumulator: i16 = 0;

    loop {
        Timer::after(QEI_POLL_INTERVAL).await;

        let current = encoder.count();
        let delta = current.wrapping_sub(last_count) as i16;

        if delta == 0 {
            continue;
        }

        last_count = current;
        accumulator += delta;

        let steps = -(accumulator / 2) as i8;
        if steps == 0 {
            continue;
        }
        OUTPUT_EVENTS
            .send(OutputEvent::Encoder(EncoderEvent {
                id: encoder_id,
                direction: if steps > 0 {
                    EncoderDirection::Clockwise
                } else {
                    EncoderDirection::CounterClockwise
                },
                steps: steps.abs(),
            }))
            .await;

        accumulator %= 2;
    }
}

#[embassy_executor::task(pool_size = 6)]
async fn software_encoder_task(encoder_id: u8, encoder: SoftwareEncoder) {
    let mut last_stable = encoder.channel_a.is_high();
    let mut direction: EncoderDirection = EncoderDirection::Clockwise;
    let mut middle_passed = false;

    loop {
        Timer::after_micros(2000).await;

        let clk = encoder.channel_a.is_high();
        let dt = encoder.channel_b.is_high();

        if clk == dt {
            if middle_passed {
                OUTPUT_EVENTS
                    .send(OutputEvent::Encoder(EncoderEvent {
                        id: encoder_id,
                        direction,
                        steps: 1,
                    }))
                    .await;
                last_stable = clk;
                middle_passed = false;
            }
        } else {
            middle_passed = true;
            if clk != last_stable {
                direction = EncoderDirection::Clockwise;
            } else {
                direction = EncoderDirection::CounterClockwise;
            }
        }
    }
}
