use crate::runtime_stats::TaskId;
use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use core::future::poll_fn;

use druzhba_common::log::Source;
use druzhba_common::protocol_types::{
    BsodEvent, CrashInfoCommand, FwAbortCommand, FwBeginCommand, FwCommitCommand, FwDataCommand,
    FwInfoQuery, FwInfoResponse, FwUiCommand, HeartbeatEvent, FwStatusQuery, FwStatusResponse, LedCommand, LogEvent, MenuCommand, PowerMenuData,
    RadioStateCommand, WaterfallLineCommand, Wm8940Command,
};
use druzhba_common::spi_protocol::{Packet, PacketSerializable, PacketType};
use druzhba_common::link_recovery::{IdleTimeout, StallDetector};
use druzhba_common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, select3, Either, Either3};
use embassy_sync::blocking_mutex::{raw::CriticalSectionRawMutex, Mutex as BlockingMutex};
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer};

use crate::boot_guard::BootGuard;
use crate::constants::TX_QUEUE_SIZE;
use crate::fw_update::{self, Session};
use crate::hardware::SpiLink;
use crate::hardware::SpiSlaveInstance;
use druzhba_front_panel_controller::state::input::{FwUiSignal, InputState};
use druzhba_front_panel_controller::ui::fw_screen::FwUiMap;
use druzhba_front_panel_controller::state::menu::MENU_EVENTS;
use druzhba_front_panel_controller::state::output::OUTPUT_EVENTS;

static TX_QUEUE: Channel<PlatformMutex, Packet, TX_QUEUE_SIZE> = Channel::new();
static TX_QUEUE_CHANGED: Signal<PlatformMutex, ()> = Signal::new();
static FW_SESSION: BlockingMutex<CriticalSectionRawMutex, RefCell<Session>> =
    BlockingMutex::new(RefCell::new(Session::new()));
static FW_ERASE_KICK: Signal<PlatformMutex, ()> = Signal::new();
static FW_IDLE: BlockingMutex<CriticalSectionRawMutex, RefCell<IdleTimeout>> =
    BlockingMutex::new(RefCell::new(IdleTimeout::new(FW_IDLE_ABORT_MS)));
const FW_IDLE_ABORT_MS: u32 = 60_000;
const FW_IDLE_CHECK: Duration = Duration::from_secs(1);

// Main releases front PTT after 500 ms without a heartbeat; a beat every 100 ms leaves margin for bus contention.
static FW_REPLIES: Channel<PlatformMutex, Packet, 4> = Channel::new();
static TX_LOADED_PENDING: AtomicBool = AtomicBool::new(false);
static HEARTBEATS_SENT: AtomicU32 = AtomicU32::new(0);
static HEARTBEATS_DROPPED: AtomicU32 = AtomicU32::new(0);
static QUEUE_HIGH_WATER: AtomicU32 = AtomicU32::new(0);

const HEARTBEAT_PERIOD: Duration = Duration::from_millis(100);
const STALL_TICK: Duration = Duration::from_millis(250);
const STALL_TICKS: u8 = 4;
static LINK_RESYNCS: AtomicU32 = AtomicU32::new(0);
static RESYNC_LOGGED: AtomicBool = AtomicBool::new(false);

struct LinkRecovery;

impl LinkRecovery {
    async fn stalled() {
        let mut detector = StallDetector::new(STALL_TICKS);
        loop {
            Timer::after(STALL_TICK).await;
            if detector.tick(!TX_QUEUE.is_empty()) {
                return;
            }
        }
    }

    fn resync() {
        embassy_stm32::pac::SPI1.ifcr().write(|w| {
            w.set_eotc(true);
            w.set_txtfc(true);
            w.set_udrc(true);
            w.set_ovrc(true);
            w.set_crcec(true);
            w.set_tifrec(true);
            w.set_modfc(true);
            w.set_suspc(true);
        });
        let n = LINK_RESYNCS.fetch_add(1, Ordering::Relaxed) + 1;
        if !RESYNC_LOGGED.swap(true, Ordering::Relaxed) {
            druzhba_common::log_warn!(mod: "SPI", "no transfer for 1s with ALERT asserted, re-armed slave ({})", n);
        }
    }

    fn transfer_done() {
        RESYNC_LOGGED.store(false, Ordering::Relaxed);
    }
}

pub fn spawn_tasks(spawner: SendSpawner, spi_link: SpiLink, input_state: &'static InputState) {
    let SpiLink { spi, link_alert } = spi_link;
    spawner.spawn(prepare_tx_task(link_alert).unwrap());
    spawner.spawn(spi_link_task(spi, input_state).unwrap());
    spawner.spawn(fw_erase_task(&input_state.fw_ui).unwrap());
}

struct FwUiPublisher;

impl FwUiPublisher {
    fn publish(ui: &FwUiSignal) {
        let (state, error, offset, size) = FW_SESSION.lock(|s| s.borrow().ui_snapshot());
        let next = FwUiMap::map(state as u8, error as u8, offset, size);
        ui.sender().send_if_modified(|cur| {
            if FwUiMap::should_publish(*cur, next) {
                *cur = Some(next);
                true
            } else {
                false
            }
        });
    }

    fn publish_rebooting(ui: &FwUiSignal) {
        let (_, _, _, size) = FW_SESSION.lock(|s| s.borrow().ui_snapshot());
        ui.sender().send(Some(FwUiMap::rebooting(size)));
    }
}

#[druzhba_macros::instrumented(TaskId::SpiPrepareTx)]
#[embassy_executor::task]
async fn prepare_tx_task(mut alert: embassy_stm32::gpio::Output<'static>) {
    let mut next_beat = Instant::now() + HEARTBEAT_PERIOD;
    loop {
        if TX_QUEUE.is_empty() && !TX_LOADED_PENDING.load(Ordering::Acquire) {
            alert.set_low();
        } else {
            alert.set_high();
        }
        let next_event = async {
            poll_fn(|cx| TX_QUEUE.sender().poll_ready_to_send(cx)).await;
            OUTPUT_EVENTS.receive().await
        };
        match select3(Timer::at(next_beat), TX_QUEUE_CHANGED.wait(), next_event).await {
            Either3::Third(event) => {
                let mut packet = Packet::new();
                serialize_event(&event, &mut packet);
                TX_QUEUE.send(packet).await;
            }
            Either3::Second(()) => {}
            Either3::First(()) => {
                let mut packet = Packet::new();
                QUEUE_HIGH_WATER.fetch_max(TX_QUEUE.len() as u32, Ordering::Relaxed);
                HeartbeatEvent {
                    sent: HEARTBEATS_SENT.load(Ordering::Relaxed),
                    dropped: HEARTBEATS_DROPPED.load(Ordering::Relaxed) as u16,
                    queue_high_water: QUEUE_HIGH_WATER.load(Ordering::Relaxed) as u8,
                }
                .serialize(&mut packet);
                if TX_QUEUE.try_send(packet).is_err() {
                    HEARTBEATS_DROPPED.fetch_add(1, Ordering::Relaxed);
                    alert.set_high();
                } else {
                    HEARTBEATS_SENT.fetch_add(1, Ordering::Relaxed);
                }
                next_beat = Instant::now() + HEARTBEAT_PERIOD;
            }
        }
    }
}

struct FwIdle;

impl FwIdle {
    fn now_ms() -> u32 {
        Instant::now().as_millis() as u32
    }

    fn touch() {
        FW_IDLE.lock(|t| t.borrow_mut().touch(Self::now_ms()));
    }

    fn abort_if_stalled(ui: &FwUiSignal) {
        let expired = FW_IDLE.lock(|t| t.borrow().expired(Self::now_ms()));
        if !expired {
            return;
        }
        let aborted = FW_SESSION.lock(|s| {
            let mut s = s.borrow_mut();
            if matches!(s.state, fw_update::State::Receiving | fw_update::State::Ready) {
                s.abort();
                true
            } else {
                false
            }
        });
        if aborted {
            druzhba_common::log_warn!(mod: "FwUpd", "no host for 60s, session aborted");
            FwUiPublisher::publish(ui);
        }
    }
}

#[druzhba_macros::instrumented(TaskId::FwErase)]
#[embassy_executor::task]
async fn fw_erase_task(ui: &'static FwUiSignal) {
    loop {
        if let Either::Second(()) = select(FW_ERASE_KICK.wait(), Timer::after(FW_IDLE_CHECK)).await {
            FwIdle::abort_if_stalled(ui);
            continue;
        }
        loop {
            let more = FW_SESSION.lock(|s| s.borrow_mut().poll_erase_step());
            if more {
                queue_fw_status(ui);
                Timer::after(Duration::from_millis(1)).await;
            } else {
                queue_fw_status(ui);
                break;
            }
        }
    }
}

#[druzhba_macros::instrumented(TaskId::SpiLink)]
#[embassy_executor::task]
async fn spi_link_task(spi: SpiSlaveInstance, input_state: &'static InputState) {
    let mut spi = spi;
    let mut rx_packet = Packet::new();
    let mut idle_packet = Packet::new();
    idle_packet.set_type(PacketType::Idle);
    let mut confirmed = false;
    let mut reset_pending = false;

    loop {
        let tx_data = if let Ok(reply) = FW_REPLIES.try_receive() {
            if TX_LOADED_PENDING.swap(false, Ordering::AcqRel) {
                TX_QUEUE_CHANGED.signal(());
            }
            reply.data
        } else if TX_QUEUE.is_empty() {
            if TX_LOADED_PENDING.swap(false, Ordering::AcqRel) {
                TX_QUEUE_CHANGED.signal(());
            }
            idle_packet.data
        } else {
            TX_LOADED_PENDING.store(true, Ordering::Release);
            match TX_QUEUE.try_receive() {
                Ok(packet) => {
                    TX_QUEUE_CHANGED.signal(());
                    packet.data
                }
                Err(_) => idle_packet.data,
            }
        };

        match select(spi.transfer(&mut rx_packet.data, &tx_data), LinkRecovery::stalled()).await {
            Either::First(Ok(())) => LinkRecovery::transfer_done(),
            Either::First(Err(e)) => {
                if e == embassy_stm32::spi::Error::Crc {
                    druzhba_common::log_warn!(mod: "SPI", "CRC error");
                } else {
                    druzhba_common::log_error!(mod: "SPI", "transfer failed");
                }
                continue;
            }
            Either::Second(()) => {
                LinkRecovery::resync();
                continue;
            }
        }

        if reset_pending {
            Timer::after(Duration::from_millis(200)).await;
            fw_update::system_reset();
        }
        if !confirmed && rx_packet.packet_type().is_some_and(|t| t != PacketType::Idle) {
            BootGuard::confirm();
            confirmed = true;
        }
        reset_pending = handle_rx_packet(&rx_packet, input_state).await;
    }
}

fn queue_fw_status(ui: &FwUiSignal) {
    FwUiPublisher::publish(ui);
    let (state, error, offset, size) = FW_SESSION.lock(|s| s.borrow().status_bytes());
    let mut packet = Packet::new();
    FwStatusResponse {
        state,
        error,
        offset,
        size,
    }
    .serialize(&mut packet);
    FW_REPLIES.try_send(packet).ok();
}

const _: () = assert!(env!("FW_VERSION").len() <= druzhba_common::protocol_types::FW_INFO_VERSION_MAX);

fn queue_fw_info() {
    let state = FW_SESSION.lock(|s| s.borrow().status_bytes().0);
    let swap = fw_update::banks_swapped() as u8;
    let version = env!("FW_VERSION");
    let mut packet = Packet::new();
    FwInfoResponse::new(swap, state, version.as_bytes()).serialize(&mut packet);
    FW_REPLIES.try_send(packet).ok();
}

fn kick_erase() {
    FW_ERASE_KICK.signal(());
}

async fn handle_rx_packet(packet: &Packet, input_state: &'static InputState) -> bool {
    if matches!(
        packet.packet_type(),
        Some(PacketType::FwBegin | PacketType::FwData | PacketType::FwCommit | PacketType::FwStatus)
    ) {
        FwIdle::touch();
    }
    if let Some(cmd) = FwBeginCommand::deserialize(packet) {
        if FW_SESSION.lock(|s| s.borrow().is_same_begin(cmd.size, cmd.crc32)) {
            queue_fw_status(&input_state.fw_ui);
            return false;
        }
        FW_SESSION.lock(|s| {
            s.borrow_mut().abort();
            let _ = s.borrow_mut().begin(cmd.size, cmd.crc32);
        });
        queue_fw_status(&input_state.fw_ui);
        kick_erase();
        return false;
    }
    if let Some(cmd) = FwDataCommand::deserialize(packet) {
        let data = &cmd.data[..cmd.len as usize];
        let mut spins = 0u32;
        loop {
            let r = FW_SESSION.lock(|s| s.borrow_mut().accept_data(cmd.offset, data));
            match r {
                Ok(()) => break,
                Err(fw_update::Error::Busy) if spins < 250 => {
                    Timer::after(Duration::from_millis(10)).await;
                    spins += 1;
                }
                Err(_) => break,
            }
        }
        queue_fw_status(&input_state.fw_ui);
        return false;
    }
    if let Some(_cmd) = FwCommitCommand::deserialize(packet) {
        let ok = FW_SESSION.lock(|s| s.borrow_mut().commit()).is_ok();
        queue_fw_status(&input_state.fw_ui);
        if ok {
            FwUiPublisher::publish_rebooting(&input_state.fw_ui);
        }
        return ok;
    }
    if let Some(_cmd) = FwAbortCommand::deserialize(packet) {
        FW_SESSION.lock(|s| s.borrow_mut().abort());
        queue_fw_status(&input_state.fw_ui);
        return false;
    }
    if FwInfoQuery::deserialize(packet).is_some() {
        queue_fw_info();
        return false;
    }
    if let Some(_cmd) = FwStatusQuery::deserialize(packet) {
        queue_fw_status(&input_state.fw_ui);
        return false;
    }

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
        input_state.radio_state.sender().send(
            druzhba_front_panel_controller::state::input::RadioState {
                rssi_dbm: cmd.rssi_dbm,
                forward_power_mw: cmd.forward_power_mw,
                vswr_x100: cmd.vswr_x100,
                mode: cmd.mode,
                transmit_mode: cmd.transmit_mode,
                agc_mode: cmd.agc_mode,
                rf_gain_mode: cmd.rf_gain_mode,
                preselector: cmd.preselector,
                filter_bw_hz: cmd.filter_bw_hz,
                frequency: cmd.frequency,
                band: cmd.band,
                nb_active: cmd.nb_active,
                clarifier_mode: cmd.clarifier_mode,
                clarifier_raw: cmd.clarifier_raw,
                rf_power_centipercent: cmd.rf_power_centipercent,
                volume_raw: cmd.volume_raw,
                squelch_raw: cmd.squelch_raw,
                microphone_raw: cmd.microphone_raw,
                power_enc_mic: cmd.power_enc_mic,
                cursor_index: cmd.cursor_index,
                cursor_editing: cmd.cursor_editing,
                knobs: cmd.knobs,
            },
        );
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
    } else if let Some(data) = PowerMenuData::deserialize(packet) {
        input_state.power_menu_data.sender().send(data);
    } else if let Some(event) = LogEvent::deserialize(packet) {
        if event.record.source == Source::Main {
            input_state.error_log.push(event.record).await;
        }
    } else if let Some(event) = BsodEvent::deserialize(packet) {
        let _ = event;
    } else if let Some(cmd) = FwUiCommand::deserialize(packet) {
        let next = FwUiMap::from_command(&cmd);
        input_state.fw_ui.sender().send_if_modified(|cur| {
            if FwUiMap::should_publish(*cur, next) {
                *cur = Some(next);
                true
            } else {
                false
            }
        });
    } else if let Some(cmd) = CrashInfoCommand::deserialize(packet) {
        input_state
            .fatal
            .signal(druzhba_front_panel_controller::state::input::FatalError::Crash(cmd));
    }
    false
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
        OutputEvent::MenuState(m) => m.serialize(packet),
        OutputEvent::FrontStats(stats) => stats.serialize(packet),
        OutputEvent::Log(log) => log.serialize(packet),
        OutputEvent::Bsod(bsod) => bsod.serialize(packet),
        OutputEvent::Wm8940Status(st) => st.serialize(packet),
    }
}
