use druzhba_common::error;
use druzhba_common::protocol_types::{
    CrashInfoCommand, LedCommand, MenuCommand, RadioStateCommand, WaterfallLineCommand,
    Wm8940Command,
};
use druzhba_common::spi_protocol::{Packet, PacketSerializable, PacketType, PACKET_SIZE};
use druzhba_common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, Either};
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;

use crate::constants::TX_QUEUE_SIZE;

use crate::hardware::pac;
use crate::hardware::SpiLink;
use crate::hardware::SpiSlaveInstance;
use druzhba_front_panel_controller::state::input::InputState;
use druzhba_front_panel_controller::state::menu::MENU_EVENTS;
use druzhba_front_panel_controller::state::output::OUTPUT_EVENTS;

static TX_QUEUE: Channel<PlatformMutex, Packet, TX_QUEUE_SIZE> = Channel::new();
static QUEUE_EMPTY: Signal<PlatformMutex, ()> = Signal::new();

pub fn spawn_tasks(spawner: SendSpawner, spi_link: SpiLink, input_state: &'static InputState) {
    let SpiLink { spi, link_alert } = spi_link;
    spawner.spawn(prepare_tx_task(link_alert).unwrap());
    spawner.spawn(spi_link_task(spi, input_state).unwrap());
}

#[embassy_executor::task]
async fn prepare_tx_task(mut alert: embassy_stm32::gpio::Output<'static>) {
    loop {
        match select(OUTPUT_EVENTS.receive(), QUEUE_EMPTY.wait()).await {
            Either::First(event) => {
                let mut packet = Packet::new();
                serialize_event(&event, &mut packet);
                TX_QUEUE.send(packet).await;
                defmt::debug!("Set alert high for {}", packet.data[0]);
                alert.set_high();
            }
            Either::Second(_) => {
                defmt::debug!("Set alert low");
                alert.set_low();
            }
        }
    }
}

#[embassy_executor::task]
async fn spi_link_task(spi: SpiSlaveInstance, input_state: &'static InputState) {
    let mut spi = spi;
    let mut rx_packet = Packet::new();
    let mut idle_packet = Packet::new();
    idle_packet.set_type(PacketType::Idle);

    loop {
        let tx_data = match TX_QUEUE.try_receive() {
            Ok(packet) => {
                defmt::debug!("payload {}", packet.data);
                packet.data
            }
            Err(_) => {
                QUEUE_EMPTY.signal(());
                idle_packet.data
            }
        };

        if let Err(e) = spi.transfer(&mut rx_packet.data, &tx_data).await {
            if e == embassy_stm32::spi::Error::Crc {
                defmt::warn!("SPI CRC error");
            } else {
                error::error("SPI transfer failed").await;
            }
            continue;
        }

        defmt::debug!("Received {} ", rx_packet.data[0]);

        handle_rx_packet(&rx_packet, input_state).await;
    }
}

async fn handle_rx_packet(packet: &Packet, input_state: &'static InputState) {
    if let Some(led_cmd) = LedCommand::deserialize(packet) {
        if led_cmd.led_id < 7 {
            input_state
                .leds
                .signal(druzhba_front_panel_controller::state::input::LedUpdate {
                    led_id: led_cmd.led_id,
                    state: led_cmd.state,
                });
        }
    } else if let Some(wm8940_cmd) = Wm8940Command::deserialize(packet) {
        input_state.wm8940.signal(wm8940_cmd);
    } else if let Some(cmd) = RadioStateCommand::deserialize(packet) {
        input_state
            .radio_state
            .signal(druzhba_front_panel_controller::state::input::RadioState {
                rssi_dbm: cmd.rssi_dbm,
                forward_power_mw: cmd.forward_power_mw,
                vswr_x100: cmd.vswr_x100,
                mode: cmd.mode,
                transmit_mode: cmd.transmit_mode,
                agc_mode: cmd.agc_mode,
                rf_gain_mode: cmd.rf_gain_mode,
                filter_bw_hz: cmd.filter_bw_hz,
                frequency: cmd.frequency,
                band: cmd.band,
                nb_enabled: cmd.nb_enabled,
                clarifier_mode: cmd.clarifier_mode,
                clarifier_raw: cmd.clarifier_raw,
                rf_power_centipercent: cmd.rf_power_centipercent,
                volume_raw: cmd.volume_raw,
                squelch_raw: cmd.squelch_raw,
                cursor_index: cmd.cursor_index,
                cursor_editing: cmd.cursor_editing,
            });
    } else if let Some(cmd) = WaterfallLineCommand::deserialize(packet) {
        input_state.waterfall_line.signal(
            druzhba_front_panel_controller::state::input::WaterfallLineData {
                center_freq: cmd.center_freq,
                span_hz: cmd.span_hz,
                sweep_status: cmd.sweep_status,
                live_start: cmd.live_start,
                live_end: cmd.live_end,
                bins: cmd.bins,
            },
        );
    } else if let Some(cmd) = MenuCommand::deserialize(packet) {
        let _ = MENU_EVENTS.try_send(cmd);
    }
}

fn serialize_event(
    event: &druzhba_front_panel_controller::state::output::OutputEvent,
    packet: &mut Packet,
) {
    use druzhba_front_panel_controller::state::output::OutputEvent;
    match event {
        OutputEvent::Button(btn) => btn.serialize(packet),
        OutputEvent::Encoder(enc) => enc.serialize(packet),
        OutputEvent::Headphones(hp) => hp.serialize(packet),
        OutputEvent::DisplayFps(fps) => fps.serialize(packet),
    }
}
