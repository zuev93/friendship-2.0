use crate::runtime_stats::TaskId;
use embassy_executor::SendSpawner;
use embassy_time::Timer;

use crate::constants::{QEI_POLL_INTERVAL, SOFT_ENCODER_POLL_INTERVAL};
use crate::hardware::{QeiEncoder, QeiEncoders, SoftwareEncoder, SoftwareEncoders};
use druzhba_front_panel_controller::state::output::{
    EncoderDirection, EncoderEvent, OutputEvent, OUTPUT_EVENTS,
};
use druzhba_front_panel_controller::state::quadrature::SoftQuadratureDecoder;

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

    loop {
        Timer::after(QEI_POLL_INTERVAL).await;

        for (i, encoder) in encoders.iter_mut().enumerate() {
            let current = encoder.count();
            let delta = current.wrapping_sub(last_counts[i]) as i16;
            last_counts[i] = current;

            if delta == 0 {
                continue;
            }

            let steps = (-delta).clamp(-i8::MAX as i16, i8::MAX as i16);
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
                    steps: steps.unsigned_abs() as i8,
                }))
                .await;
        }
    }
}

#[druzhba_macros::instrumented(TaskId::EncodersSoft)]
#[embassy_executor::task]
async fn software_encoders_task(mut encoders: heapless::Vec<SoftwareEncoder, 6>) {
    let qei_count = 3;
    let mut decoders = [SoftQuadratureDecoder::new(); 6];

    for (i, encoder) in encoders.iter_mut().enumerate() {
        let a = encoder.channel_a.is_high();
        let b = encoder.channel_b.is_high();
        decoders[i] = SoftQuadratureDecoder::from_pins(a, b);
    }

    loop {
        Timer::after(SOFT_ENCODER_POLL_INTERVAL).await;

        for (i, encoder) in encoders.iter_mut().enumerate() {
            let a = encoder.channel_a.is_high();
            let b = encoder.channel_b.is_high();
            let steps = decoders[i].update(a, b);
            if steps == 0 {
                continue;
            }

            OUTPUT_EVENTS
                .send(OutputEvent::Encoder(EncoderEvent {
                    id: (qei_count + i) as u8,
                    direction: if steps > 0 {
                        EncoderDirection::Clockwise
                    } else {
                        EncoderDirection::CounterClockwise
                    },
                    steps: steps.unsigned_abs() as i8,
                }))
                .await;
        }
    }
}
