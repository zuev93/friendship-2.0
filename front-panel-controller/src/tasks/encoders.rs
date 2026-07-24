use crate::runtime_stats::TaskId;
use embassy_executor::SendSpawner;
use embassy_time::Timer;

use crate::constants::{QEI_POLL_INTERVAL, SOFT_ENCODER_POLL_INTERVAL};
use crate::hardware::{QeiEncoder, QeiEncoders, SoftwareEncoder, SoftwareEncoders};
use druzhba_front_panel_controller::state::output::{
    EncoderDirection, EncoderEvent, OutputEvent, OUTPUT_EVENTS,
};

pub fn spawn_tasks(
    spawner: SendSpawner,
    qei_encoders: QeiEncoders,
    software_encoders: SoftwareEncoders,
) {
    let encoders: heapless::Vec<QeiEncoder, 3> =
        qei_encoders.encoders.into_iter().flatten().collect();
    if !encoders.is_empty() {
        spawner.spawn(qei_encoders_task(encoders).unwrap());
    }

    let soft_encoders: heapless::Vec<SoftwareEncoder, 6> =
        software_encoders.encoders.into_iter().flatten().collect();
    if !soft_encoders.is_empty() {
        spawner.spawn(software_encoders_task(soft_encoders).unwrap());
    }
}

#[druzhba_macros::instrumented(TaskId::EncodersQei)]
#[embassy_executor::task]
async fn qei_encoders_task(mut encoders: heapless::Vec<QeiEncoder, 3>) {
    let mut last_counts = [0u16; 3];
    let mut accumulators = [0i16; 3];

    loop {
        Timer::after(QEI_POLL_INTERVAL).await;

        for (i, encoder) in encoders.iter_mut().enumerate() {
            let current = encoder.count();
            let delta = current.wrapping_sub(last_counts[i]) as i16;
            last_counts[i] = current;

            if delta == 0 {
                continue;
            }

            accumulators[i] += delta;
            let steps = -(accumulators[i] / 2) as i8;
            if steps == 0 {
                continue;
            }

            OUTPUT_EVENTS
                .send(OutputEvent::Encoder(EncoderEvent {
                    id: i as u8,
                    direction: if steps > 0 {
                        EncoderDirection::Clockwise
                    } else {
                        EncoderDirection::CounterClockwise
                    },
                    steps: steps.abs(),
                }))
                .await;

            accumulators[i] %= 2;
        }
    }
}

#[druzhba_macros::instrumented(TaskId::EncodersSoft)]
#[embassy_executor::task]
async fn software_encoders_task(mut encoders: heapless::Vec<SoftwareEncoder, 6>) {
    let qei_count = 3;
    let mut last_stable = [false; 6];
    let mut directions = [EncoderDirection::Clockwise; 6];
    let mut middle_passed = [false; 6];

    loop {
        Timer::after(SOFT_ENCODER_POLL_INTERVAL).await;

        for (i, encoder) in encoders.iter_mut().enumerate() {
            let clk = encoder.channel_a.is_high();
            let dt = encoder.channel_b.is_high();

            if clk == dt {
                if middle_passed[i] {
                    OUTPUT_EVENTS
                        .send(OutputEvent::Encoder(EncoderEvent {
                            id: (qei_count + i) as u8,
                            direction: directions[i],
                            steps: 1,
                        }))
                        .await;
                    last_stable[i] = clk;
                    middle_passed[i] = false;
                }
            } else {
                middle_passed[i] = true;
                if clk != last_stable[i] {
                    directions[i] = EncoderDirection::Clockwise;
                } else {
                    directions[i] = EncoderDirection::CounterClockwise;
                }
            }
        }
    }
}
