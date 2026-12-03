use embassy_stm32::{exti::ExtiInput, mode::Async};
use embassy_time::{Duration, Timer};

use crate::front_panel::modules::control_bus::{lock_bus_timeout, note_timeout, TimeoutSite};

const MAX_PACKETS_PER_ALERT: u32 = 64;
const RETRY_BACKOFF_MS: u64 = 2;

use crate::front_panel::{
    config::{default_button_mapping, default_encoder_mapping},
    events::{
        ButtonEvent, EncoderEvent, BUTTON_EVENTS, ENCODER_EVENTS, HEADPHONES_CONNECTED,
        MENU_ENCODER_EVENTS, WM8940_CODEC_READY,
    },
    types::{ControlBusType, EncoderFunction},
};
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

use crate::app::events::DISPLAY_FPS;
use crate::app::types::DisplayFps;
use common::protocol_types::{
    BsodEvent, ButtonEvent as ProtocolButtonEvent, ButtonState, DisplayFpsEvent, EncoderDirection,
    EncoderEvent as ProtocolEncoderEvent, HeadphonesEvent as ProtocolHeadphonesEvent,     LogEvent, Wm8940StatusEvent,
};
use common::spi_protocol::{PacketSerializable, PacketType};

pub async fn handle_response_packet(packet: &common::spi_protocol::Packet) {
    match packet.packet_type() {
        Some(PacketType::ButtonEvent) => {
            if let Some(event) = ProtocolButtonEvent::deserialize(packet) {
                handle_button_event(event).await;
            }
        }
        Some(PacketType::EncoderEvent) => {
            if let Some(event) = ProtocolEncoderEvent::deserialize(packet) {
                handle_encoder_event(event).await;
            }
        }
        Some(PacketType::HeadphonesEvent) => {
            if let Some(event) = ProtocolHeadphonesEvent::deserialize(packet) {
                handle_headphones_event(event).await;
            }
        }
        Some(PacketType::DisplayFpsEvent) => {
            if let Some(event) = DisplayFpsEvent::deserialize(packet) {
                DISPLAY_FPS.sender().send(DisplayFps::new(event.fps));
            }
        }
        Some(PacketType::LogEvent) => {
            if let Some(event) = LogEvent::deserialize(packet) {
                crate::log_task::handle_incoming(event.record).await;
            }
        }
        Some(PacketType::BsodEvent) => {
            if let Some(event) = BsodEvent::deserialize(packet) {
                let module = core::str::from_utf8(
                    &event.module[..event
                        .module
                        .iter()
                        .position(|&b| b == 0)
                        .unwrap_or(event.module.len())],
                )
                .unwrap_or("Front");
                common::log::emit_bsod(module, event.error);
            }
        }
        Some(PacketType::Wm8940Status) => {
            if let Some(event) = Wm8940StatusEvent::deserialize(packet) {
                WM8940_CODEC_READY.signal(event.ready);
            }
        }
        _ => {}
    }
}

#[instrumented(TaskId::SpiReceiver)]
#[embassy_executor::task]
pub async fn spi_receiver_task(
    control_bus: ControlBusType,
    mut alert_pin: ExtiInput<'static, Async>,
) {
    loop {
        alert_pin.wait_for_high().await;

        let mut spi = match lock_bus_timeout(control_bus, Duration::from_secs(2), file!(), line!()).await {
            Some(g) => g,
            None => {
                note_timeout(TimeoutSite::RxLock);
                Timer::after(Duration::from_millis(10)).await;
                continue;
            }
        };

        let mut served = 0u32;
        while alert_pin.is_high() {
            served += 1;
            if served > MAX_PACKETS_PER_ALERT {
                // Release the bus so other senders (and the fw proxy) get a turn.
                note_timeout(TimeoutSite::RxLoopCap);
                break;
            }
            let packet = spi.receive_packet().await;

            if let Ok(packet) = packet {
                if packet.packet_type() == Some(PacketType::Idle) {
                    break;
                }
                handle_response_packet(&packet).await;
            } else {
                break;
            }
        }
        drop(spi);

        // ALERT still high after we gave up (Idle reply, SPI error, loop cap):
        // wait for real time to pass. wait_for_high() returns at once while the
        // line is high, so without this the task spins at P3 and starves
        // thread-mode (USB/CLI) forever.
        if alert_pin.is_high() {
            Timer::after(Duration::from_millis(RETRY_BACKOFF_MS)).await;
        }
    }
}

async fn handle_button_event(event: ProtocolButtonEvent) {
    let mapping = default_button_mapping();

    let button_func = match mapping.get(event.id) {
        Some(func) => func,
        None => return,
    };

    let app_event = match event.state {
        ButtonState::Pressed => ButtonEvent::Press(button_func),
        ButtonState::Released => ButtonEvent::Release(button_func),
        ButtonState::PressedUp => ButtonEvent::PressUp(button_func),
        ButtonState::PressedDown => ButtonEvent::PressDown(button_func),
    };

    let _ = BUTTON_EVENTS.send(app_event).await;
}

async fn handle_encoder_event(event: ProtocolEncoderEvent) {
    let mapping = default_encoder_mapping();

    let function = match mapping.get(event.id) {
        Some(func) => func,
        None => return,
    };
    let delta = match event.direction {
        EncoderDirection::Clockwise => event.steps,
        EncoderDirection::CounterClockwise => -event.steps,
    };

    match function {
        EncoderFunction::Menu => {
            MENU_ENCODER_EVENTS.sender().send(delta);
        }
        _ => {
            ENCODER_EVENTS.send(EncoderEvent { function, delta }).await;
        }
    }
}

async fn handle_headphones_event(event: ProtocolHeadphonesEvent) {
    HEADPHONES_CONNECTED.sender().send(event.connected);
}
