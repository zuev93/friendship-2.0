use core::sync::atomic::{AtomicU32, Ordering};
use embassy_stm32::{exti::ExtiInput, mode::Async};
use embassy_futures::select::{select, Either};
use embassy_time::{Duration, Timer};

use crate::front_panel::modules::control_bus::{lock_bus_timeout, note_timeout, FrontEvents, LinkBeat, TimeoutSite};

const MAX_PACKETS_PER_ALERT: u32 = 64;
const RETRY_BACKOFF_MS: u64 = 2;
pub struct FrontLinkStats;

static ALERT_WAKES: AtomicU32 = AtomicU32::new(0);
static IDLE_REPLIES: AtomicU32 = AtomicU32::new(0);
static LOOP_CAPS: AtomicU32 = AtomicU32::new(0);

impl FrontLinkStats {
    pub fn snapshot() -> [u32; 9] {
        let b = LinkBeat::snapshot();
        [
            b[0],
            b[1],
            b[2],
            ALERT_WAKES.load(Ordering::Relaxed),
            IDLE_REPLIES.load(Ordering::Relaxed),
            LOOP_CAPS.load(Ordering::Relaxed),
            b[3],
            b[4],
            b[5],
        ]
    }
}

use crate::front_panel::{
    config::{default_button_mapping, default_encoder_mapping},
    events::{
        ButtonEvent, CursorCommand, EncoderEvent, BUTTON_EVENTS, CURSOR_CMD, ENCODER_EVENTS,
        HEADPHONES_CONNECTED, MENU_ENCODER_EVENTS, WM8940_CODEC_READY,
    },
    types::{ControlBusType, EncoderFunction},
};
use crate::runtime_stats::TaskId;
use druzhba_macros::instrumented;

use crate::app::events::{FRONT_STATS, MODE_CMD};
use crate::app::tasks::arbiters::mode::ModeCommand;
use crate::app::types::FrontStats;
use common::protocol_types::{
    BsodEvent, ButtonEvent as ProtocolButtonEvent, ButtonState, EncoderDirection,
    EncoderEvent as ProtocolEncoderEvent, FrontStatsEvent,
    HeadphonesEvent as ProtocolHeadphonesEvent, LogEvent, MenuStateEvent, Wm8940StatusEvent,
};
use common::spi_protocol::{PacketSerializable, PacketType};

async fn handle_response_packet(packet: &common::spi_protocol::Packet) {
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
        Some(PacketType::MenuStateEvent) => {
            if let Some(event) = MenuStateEvent::deserialize(packet) {
                if !event.open {
                    CURSOR_CMD.send(CursorCommand::MenuClosed).await;
                }
            }
        }
        Some(PacketType::FrontStatsEvent) => {
            if let Some(event) = FrontStatsEvent::deserialize(packet) {
                FRONT_STATS.sender().send(FrontStats::new(
                    event.fps,
                    event.front_cpu_percent,
                    event.screens,
                ));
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

#[embassy_executor::task]
pub async fn front_event_task() {
    loop {
        let packet = FrontEvents::receive().await;
        handle_response_packet(&packet).await;
    }
}

#[instrumented(TaskId::SpiReceiver)]
#[embassy_executor::task]
pub async fn spi_receiver_task(
    control_bus: ControlBusType,
    mut alert_pin: ExtiInput<'static, Async>,
) {
    loop {
        match LinkBeat::deadline() {
            Some(deadline) => {
                if let Either::Second(()) =
                    select(alert_pin.wait_for_high(), Timer::at(deadline)).await
                {
                    if !LinkBeat::expired() {
                        continue;
                    }
                    note_timeout(TimeoutSite::HeartbeatGap);
                    common::log_warn!(mod: "FrontLink", "no heartbeat, releasing front PTT");
                    MODE_CMD.signal(ModeCommand::PttFrontRelease);
                    LinkBeat::disarm();
                    continue;
                }
            }
            None => alert_pin.wait_for_high().await,
        }

        ALERT_WAKES.fetch_add(1, Ordering::Relaxed);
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
                LOOP_CAPS.fetch_add(1, Ordering::Relaxed);
                break;
            }
            let packet = spi.receive_packet().await;

            if let Ok(packet) = packet {
                if packet.packet_type() == Some(PacketType::Idle) {
                    IDLE_REPLIES.fetch_add(1, Ordering::Relaxed);
                    break;
                }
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
