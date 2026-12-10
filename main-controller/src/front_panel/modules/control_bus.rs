use common::protocol_types::HeartbeatEvent;
use common::spi_protocol::{Packet, PacketSerializable, PacketType};
use embassy_stm32::{
    gpio::{Level, Output, Pin, Speed},
    interrupt,
    spi::{self, MisoPin, MosiPin, RxDma, SckPin, Spi, TxDma},
    time::Hertz,
};

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use embassy_sync::channel::Channel;
use embassy_time::{with_timeout, Duration, Instant};

const TRANSFER_TIMEOUT_MS: u64 = 200;

/// Where a bounded wait on the front link gave up; each site keeps a counter.
#[derive(Clone, Copy)]
pub enum TimeoutSite {
    SpiTransfer = 0,
    RxLock = 1,
    RxLoopCap = 2,
    ProxyLock = 3,
    ProxyPoll = 4,
    SpiError = 5,
    HeartbeatGap = 6,
    EventDrop = 7,
}

const SITE_NAMES: [&str; 8] = [
    "spi xfer 200ms",
    "rx lock 2s",
    "rx loop cap",
    "proxy lock 2s",
    "proxy poll",
    "spi error",
    "heartbeat gap 500ms",
    "front event drop",
];
static TIMEOUTS: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];

pub fn site_name(i: u32) -> &'static str {
    SITE_NAMES.get(i as usize).copied().unwrap_or("?")
}

/// Count a timeout and put it in the error log (first 8, then every 16th) so the
/// CLI `errors` verb shows the site and running count.
pub fn note_timeout(site: TimeoutSite) {
    let n = TIMEOUTS[site as usize].fetch_add(1, Ordering::Relaxed) + 1;
    let (hfile, hline, hsince) = HOLDER.lock(|h| h.get());
    let now = crate::runtime_stats::UPTIME_SECS.load(Ordering::Relaxed);
    crate::crash_info::write_link_failure(site as u32, n, now, hfile, hline, hsince);
    if n <= 8 || n % 16 == 0 {
        common::log_warn!(mod: "FrontLnk", "{} #{}", SITE_NAMES[site as usize], n);
        if matches!(site, TimeoutSite::RxLock | TimeoutSite::ProxyLock | TimeoutSite::HeartbeatGap) {
            common::log_warn!(mod: "FrontLnk", "held by {}:{} since {}s", tail(hfile, 24), hline, hsince);
        }
    }
}

const FRONT_LINK_TIMEOUT_MS: u32 = 500;

static BEATS: AtomicU32 = AtomicU32::new(0);
static BEAT_LAST_GAP_MS: AtomicU32 = AtomicU32::new(0);
static BEAT_MAX_GAP_MS: AtomicU32 = AtomicU32::new(0);
static BEAT_AT_MS: AtomicU32 = AtomicU32::new(0);
static BEAT_ARMED: AtomicBool = AtomicBool::new(false);
static FRONT_SENT: AtomicU32 = AtomicU32::new(0);
static FRONT_DROPPED: AtomicU32 = AtomicU32::new(0);
static FRONT_QUEUE_HW: AtomicU32 = AtomicU32::new(0);

pub struct LinkBeat;

impl LinkBeat {
    fn now_ms() -> u32 {
        Instant::now().as_millis() as u32
    }

    fn note(packet: &Packet) {
        if packet.packet_type() != Some(PacketType::Heartbeat) {
            return;
        }
        let now = Self::now_ms();
        let prev = BEAT_AT_MS.swap(now, Ordering::Relaxed);
        if BEATS.fetch_add(1, Ordering::Relaxed) > 0 {
            let gap = now.wrapping_sub(prev);
            BEAT_LAST_GAP_MS.store(gap, Ordering::Relaxed);
            BEAT_MAX_GAP_MS.fetch_max(gap, Ordering::Relaxed);
        }
        BEAT_ARMED.store(true, Ordering::Release);
        if let Some(hb) = HeartbeatEvent::deserialize(packet) {
            FRONT_SENT.store(hb.sent, Ordering::Relaxed);
            FRONT_DROPPED.store(hb.dropped as u32, Ordering::Relaxed);
            FRONT_QUEUE_HW.store(hb.queue_high_water as u32, Ordering::Relaxed);
        }
    }

    pub fn deadline() -> Option<Instant> {
        if !BEAT_ARMED.load(Ordering::Acquire) {
            return None;
        }
        let since = Self::now_ms().wrapping_sub(BEAT_AT_MS.load(Ordering::Relaxed));
        let left = FRONT_LINK_TIMEOUT_MS.saturating_sub(since);
        Some(Instant::now() + Duration::from_millis(left as u64))
    }

    pub fn expired() -> bool {
        BEAT_ARMED.load(Ordering::Acquire)
            && Self::now_ms().wrapping_sub(BEAT_AT_MS.load(Ordering::Relaxed)) >= FRONT_LINK_TIMEOUT_MS
    }

    pub fn disarm() {
        BEAT_ARMED.store(false, Ordering::Release);
    }

    pub fn snapshot() -> [u32; 6] {
        [
            BEATS.load(Ordering::Relaxed),
            BEAT_LAST_GAP_MS.load(Ordering::Relaxed),
            BEAT_MAX_GAP_MS.load(Ordering::Relaxed),
            FRONT_SENT.load(Ordering::Relaxed),
            FRONT_DROPPED.load(Ordering::Relaxed),
            FRONT_QUEUE_HW.load(Ordering::Relaxed),
        ]
    }
}

const FRONT_EVENT_QUEUE: usize = 16;
static FRONT_EVENTS: Channel<common::PlatformMutex, Packet, FRONT_EVENT_QUEUE> = Channel::new();

pub struct FrontEvents;

impl FrontEvents {
    fn route(packet: &Packet) {
        if !packet.packet_type().is_some_and(PacketType::is_front_event) {
            return;
        }
        if FRONT_EVENTS.try_send(*packet).is_err() {
            note_timeout(TimeoutSite::EventDrop);
        }
    }

    pub async fn receive() -> Packet {
        FRONT_EVENTS.receive().await
    }
}

pub struct ControlBus {
    spi: Spi<'static, embassy_stm32::mode::Async, spi::mode::Master>,
    cs: Output<'static>,
    idle_packet: Packet,
    tx_buf: Packet,
    rx_buf: Packet,
}

impl ControlBus {
    pub fn new<T: spi::Instance, D1: TxDma<T>, D2: RxDma<T>>(
        spi_bus: embassy_stm32::Peri<'static, T>,
        bus_mosi: embassy_stm32::Peri<'static, impl MosiPin<T>>,
        bus_miso: embassy_stm32::Peri<'static, impl MisoPin<T>>,
        bus_sck: embassy_stm32::Peri<'static, impl SckPin<T>>,
        bus_dma_tx: embassy_stm32::Peri<'static, D1>,
        bus_dma_rx: embassy_stm32::Peri<'static, D2>,
        bus_cs_pin: embassy_stm32::Peri<'static, impl Pin>,
        _irqs: impl interrupt::typelevel::Binding<D1::Interrupt, embassy_stm32::dma::InterruptHandler<D1>>
            + interrupt::typelevel::Binding<D2::Interrupt, embassy_stm32::dma::InterruptHandler<D2>>
            + 'static,
    ) -> Self {
        let mut spi_config = spi::Config::default();
        spi_config.frequency = Hertz(4_000_000);
        spi_config.mode = spi::MODE_3;
        spi_config.crc_enabled = true;
        spi_config.crc_polynomial = 0x8005;
        spi_config.crc_size = 15;

        let spi = Spi::new(
            spi_bus, bus_sck, bus_mosi, bus_miso, bus_dma_tx, bus_dma_rx, _irqs, spi_config,
        );

        let cs = Output::new(bus_cs_pin, Level::Low, Speed::VeryHigh);

        let mut idle_packet = Packet::new();
        idle_packet.set_type(PacketType::Idle);

        Self {
            spi,
            cs,
            idle_packet,
            tx_buf: Packet::new(),
            rx_buf: Packet::new(),
        }
    }

    pub async fn send<Msg: PacketSerializable>(&mut self, msg: &Msg) -> Result<Packet, ()> {
        self.tx_buf = Packet::new();
        msg.serialize(&mut self.tx_buf);
        self.exchange_owned().await
    }

    pub async fn post<Msg: PacketSerializable>(&mut self, msg: &Msg) {
        self.tx_buf = Packet::new();
        msg.serialize(&mut self.tx_buf);
        self.exchange().await;
    }

    pub async fn receive_packet(&mut self) -> Result<Packet, ()> {
        self.tx_buf = self.idle_packet;
        self.exchange_owned().await
    }

    async fn exchange_owned(&mut self) -> Result<Packet, ()> {
        if self.exchange().await {
            Ok(self.rx_buf)
        } else {
            Err(())
        }
    }

    async fn exchange(&mut self) -> bool {
        self.rx_buf = Packet::new();
        self.cs.set_high();

        // Dropping a timed-out transfer stops both DMA channels; the next
        // transfer_inner() clears SPE and re-arms DMA, so the bus recovers.
        let result = with_timeout(
            Duration::from_millis(TRANSFER_TIMEOUT_MS),
            self.spi
                .transfer::<u8>(&mut self.rx_buf.data, &self.tx_buf.data),
        )
        .await;

        self.cs.set_low();

        match result {
            Err(_) => {
                note_timeout(TimeoutSite::SpiTransfer);
                false
            }
            Ok(Ok(())) => {
                LinkBeat::note(&self.rx_buf);
                FrontEvents::route(&self.rx_buf);
                true
            }
            Ok(Err(e)) => {
                // Counted, not logged per failure: log records of source Main are
                // forwarded over this same bus by log_task, so logging every error
                // on a failing link would generate more traffic. note_timeout()
                // rate-limits its own log line (first 8, then every 16th).
                let _ = e;
                note_timeout(TimeoutSite::SpiError);
                false
            }
        }
    }
}

// ---- who holds the bus ----------------------------------------------------

type BusMutex = embassy_sync::mutex::Mutex<common::PlatformMutex, ControlBus>;

/// (file, line, uptime secs) of the current bus lock holder; ("", 0, 0) = free.
static HOLDER: embassy_sync::blocking_mutex::Mutex<
    embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex,
    core::cell::Cell<(&'static str, u32, u32)>,
> = embassy_sync::blocking_mutex::Mutex::new(core::cell::Cell::new(("", 0, 0)));

pub fn tail(s: &str, n: usize) -> &str {
    &s[s.len().saturating_sub(n)..]
}

/// Bus guard that records its acquiring call site so a stall can name the holder.
pub struct BusGuard {
    inner: embassy_sync::mutex::MutexGuard<'static, common::PlatformMutex, ControlBus>,
}

impl core::ops::Deref for BusGuard {
    type Target = ControlBus;
    fn deref(&self) -> &ControlBus {
        &self.inner
    }
}

impl core::ops::DerefMut for BusGuard {
    fn deref_mut(&mut self) -> &mut ControlBus {
        &mut self.inner
    }
}

impl Drop for BusGuard {
    fn drop(&mut self) {
        HOLDER.lock(|h| h.set(("", 0, 0)));
    }
}

fn held(
    inner: embassy_sync::mutex::MutexGuard<'static, common::PlatformMutex, ControlBus>,
    file: &'static str,
    line: u32,
) -> BusGuard {
    let now = crate::runtime_stats::UPTIME_SECS.load(Ordering::Relaxed);
    HOLDER.lock(|h| h.set((file, line, now)));
    BusGuard { inner }
}

pub async fn lock_bus(bus: &'static BusMutex, file: &'static str, line: u32) -> BusGuard {
    held(bus.lock().await, file, line)
}

/// Bounded variant; None on timeout (the caller notes which site timed out).
pub async fn lock_bus_timeout(
    bus: &'static BusMutex,
    timeout: Duration,
    file: &'static str,
    line: u32,
) -> Option<BusGuard> {
    with_timeout(timeout, bus.lock())
        .await
        .ok()
        .map(|g| held(g, file, line))
}

/// `bus_lock!(bus)` = `lock_bus(bus, file!(), line!()).await`
#[macro_export]
macro_rules! bus_lock {
    ($bus:expr) => {
        $crate::front_panel::modules::control_bus::lock_bus($bus, file!(), line!()).await
    };
}
