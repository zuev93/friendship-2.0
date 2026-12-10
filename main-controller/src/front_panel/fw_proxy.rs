use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

use common::protocol_types::{
    FwAbortCommand, FwBeginCommand, FwCommitCommand, FwDataCommand, FwInfoQuery,
    FwInfoResponse, FwStatusQuery, FwStatusResponse, FW_SPI_CHUNK_MAX,
};
use common::link_recovery::{CommitNext, CommitReply, CommitRetry};
use common::spi_protocol::{Packet, PacketSerializable};
use common::PlatformMutex;
use embassy_sync::mutex::Mutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{with_timeout, Duration, Instant, Timer};

use crate::front_panel::fw_front_error::FrontError;
use crate::front_panel::modules::control_bus::{lock_bus_timeout, note_timeout, BusGuard, ControlBus, TimeoutSite};
use crate::front_panel::types::ControlBusType;
use crate::fw_update::{FwError, Response, BANK_SIZE};

static SEEN: AtomicU32 = AtomicU32::new(0);
static SEEN_OFFSET: AtomicU32 = AtomicU32::new(0);
const SEEN_VALID: u32 = 1 << 16;

#[derive(Clone, Copy)]
struct Seen {
    state: u8,
    error: u8,
    offset: u32,
}

static BUS_PTR: AtomicPtr<Mutex<PlatformMutex, ControlBus>> = AtomicPtr::new(core::ptr::null_mut());
static SESSION_OPEN: AtomicBool = AtomicBool::new(false);

const STATE_IDLE: u8 = 0;
const STATE_RECEIVING: u8 = 1;
const STATE_READY: u8 = 2;
const STATE_COMMITTING: u8 = 3;
const STATE_ERROR: u8 = 4;
const STATE_ERASING: u8 = 5;

static LAST_ACTIVITY_MS: AtomicU32 = AtomicU32::new(0);

const IDLE_ABORT_MS: u32 = 30_000;
const LOCK_TIMEOUT_MS: u64 = 2_000;
const BEGIN_REPLY_MS: u64 = 1_000;
const ERASE_WAIT_MS: u64 = 20_000;
const DATA_REPLY_MS: u64 = 3_000;
const RESYNC_MS: u64 = 500;
const COMMIT_ATTEMPT_MS: u64 = 2_000;
const REBOOT_WAIT_MS: u64 = 20_000;
const STATUS_MS: u64 = 500;
const INFO_MS: u64 = 1_000;
const POST_REBOOT_INFO_MS: u64 = 6_000;
const ATTEMPTS: u32 = 3;
const DEAD_LINK_MS: u64 = 2_000;
/// Request id of the watchdog's idle abort (no caller waits for its reply).
const IDLE_ABORT_ID: u32 = 0;

pub struct FrontProxy;

impl FrontProxy {
    pub fn register_bus(bus: ControlBusType) {
        BUS_PTR.store(
            bus as *const Mutex<PlatformMutex, ControlBus> as *mut Mutex<PlatformMutex, ControlBus>,
            Ordering::SeqCst,
        );
    }

    pub fn session_open() -> bool {
        SESSION_OPEN.load(Ordering::SeqCst)
    }

    async fn begin_impl(size: u32, crc32: u32) -> Result<(), FrontError> {
        if size == 0 || size > BANK_SIZE {
            return Err(FrontError::Front(FwError::BadSize));
        }
        let mut spi = Self::lock().await?;
        SESSION_OPEN.store(false, Ordering::SeqCst);
        Self::send_retry(&mut spi, &FwAbortCommand).await?;
        Timer::after(Duration::from_millis(5)).await;

        SESSION_OPEN.store(true, Ordering::SeqCst);
        let cmd = FwBeginCommand { size, crc32 };
        let mut last = FrontError::Timeout;
        for _ in 0..ATTEMPTS {
            let sent = Self::send_retry(&mut spi, &cmd).await;
            let res = match sent {
                Ok(()) => {
                    Self::poll(
                        &mut spi,
                        |s| s.state == STATE_ERASING || s.state == STATE_RECEIVING,
                        BEGIN_REPLY_MS,
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            match res {
                Ok(_) => return Ok(()),
                Err(e @ (FrontError::Timeout | FrontError::Link)) => last = e,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    async fn data_impl(offset: u32, data: &[u8]) -> Result<(), FrontError> {
        if data.len() > FW_SPI_CHUNK_MAX {
            return Err(FrontError::Front(FwError::BadSize));
        }
        let end = offset
            .checked_add(data.len() as u32)
            .ok_or(FrontError::Front(FwError::BadOffset))?;
        let mut spi = Self::lock().await?;

        if offset == 0 {
            Self::poll(&mut spi, |s| s.state == STATE_RECEIVING, ERASE_WAIT_MS).await?;
        }

        let mut cmd = FwDataCommand {
            offset,
            len: data.len() as u8,
            data: [0u8; FW_SPI_CHUNK_MAX],
        };
        cmd.data[..data.len()].copy_from_slice(data);

        let mut last = FrontError::Timeout;
        for _ in 0..ATTEMPTS {
            let res = match spi.send(&cmd).await {
                Ok(_) => Self::poll(&mut spi, |s| s.offset >= end, DATA_REPLY_MS).await,
                Err(()) => Err(FrontError::Link),
            };
            match res {
                Ok(_) => return Ok(()),
                Err(e @ (FrontError::Timeout | FrontError::Link)) => last = e,
                Err(e) => return Err(e),
            }
            match Self::poll(&mut spi, |_| true, RESYNC_MS).await {
                Ok(st) if st.offset >= end => return Ok(()),
                Ok(st) if st.offset == offset => {}
                Ok(_) => return Err(FrontError::Front(FwError::BadOffset)),
                Err(e @ (FrontError::Timeout | FrontError::Link)) => last = e,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    async fn commit_impl() -> Result<(), FrontError> {
        let mut spi = Self::lock().await?;
        let before = match Self::read_info(&mut spi, INFO_MS).await {
            Ok(i) => Some(i),
            Err(FrontError::Timeout) => None,
            Err(e) => return Err(e),
        };
        let mut retry = CommitRetry::new(ATTEMPTS as u8);
        loop {
            Self::clear_seen();
            let send_failed = spi.send(&FwCommitCommand).await.is_err();
            let outcome = Self::poll_with(
                &mut spi,
                |s| s.state == STATE_COMMITTING || s.state == STATE_IDLE,
                COMMIT_ATTEMPT_MS,
                COMMIT_ATTEMPT_MS,
            )
            .await;
            let (reply, err) = match outcome {
                Ok(_) => (CommitReply::Accepted, FrontError::Timeout),
                Err(FrontError::Link) if send_failed => return Err(FrontError::Link),
                Err(FrontError::Timeout) if Self::seen().is_some_and(|s| s.state == STATE_READY) => {
                    (CommitReply::StillReady, FrontError::Timeout)
                }
                Err(e @ (FrontError::Timeout | FrontError::Link)) => (CommitReply::Silent, e),
                Err(e) => (CommitReply::Rejected, e),
            };
            match retry.decide(reply) {
                CommitNext::Proceed => break,
                CommitNext::Resend => defmt::warn!("front fw commit not applied, resending"),
                CommitNext::GiveUp => return Err(err),
            }
        }
        match Self::poll_with(&mut spi, |s| s.state == STATE_IDLE, REBOOT_WAIT_MS, REBOOT_WAIT_MS).await {
            Ok(_) => {}
            Err(FrontError::Link) => return Err(FrontError::Timeout),
            Err(e) => return Err(e),
        }
        let after = match Self::read_info(&mut spi, POST_REBOOT_INFO_MS).await {
            Ok(i) => i,
            Err(_) => return Err(FrontError::Timeout),
        };
        if let Some(before) = before {
            if after.swap == before.swap && after.version_bytes() == before.version_bytes() {
                return Err(FrontError::Front(FwError::BadState));
            }
        }
        SESSION_OPEN.store(false, Ordering::SeqCst);
        Ok(())
    }
    async fn abort_impl() -> Result<(), FrontError> {
        let mut spi = Self::lock().await?;
        Self::send_retry(&mut spi, &FwAbortCommand).await?;
        SESSION_OPEN.store(false, Ordering::SeqCst);
        Ok(())
    }

    pub async fn abort_if_idle() {
        if !SESSION_OPEN.load(Ordering::SeqCst) || !Self::is_idle() {
            return;
        }
        // Posted through the proxy queue so it is serialized with Begin/Data; the
        // task re-checks idleness right before sending (a new Begin touches it).
        let _ = REQ.try_send((IDLE_ABORT_ID, Req::Abort));
    }

    fn is_idle() -> bool {
        let now = Instant::now().as_millis() as u32;
        now.wrapping_sub(LAST_ACTIVITY_MS.load(Ordering::SeqCst)) >= IDLE_ABORT_MS
    }
    fn touch() {
        LAST_ACTIVITY_MS.store(Instant::now().as_millis() as u32, Ordering::SeqCst);
    }

    async fn status_impl() -> Result<FwStatusResponse, FrontError> {
        let mut spi = Self::lock().await?;
        Self::poll(&mut spi, |_| true, STATUS_MS).await
    }

    async fn info_impl() -> Result<FwInfoResponse, FrontError> {
        let mut spi = Self::lock().await?;
        Self::read_info(&mut spi, INFO_MS).await
    }

    async fn read_info(spi: &mut Link, timeout_ms: u64) -> Result<FwInfoResponse, FrontError> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut transferred = false;
        loop {
            Self::touch();
            if let Ok(pkt) = spi.send(&FwInfoQuery).await {
                transferred = true;
                if let Some(info) = FwInfoResponse::deserialize(&pkt) {
                    return Ok(info);
                }
            }
            if let Ok(pkt) = spi.receive_packet().await {
                transferred = true;
                if let Some(info) = FwInfoResponse::deserialize(&pkt) {
                    return Ok(info);
                }
            }
            if Instant::now() >= deadline {
                return Err(if transferred { FrontError::Timeout } else { FrontError::Link });
            }
            Timer::after(Duration::from_millis(10)).await;
        }
    }

    fn note_seen(st: &FwStatusResponse) {
        SEEN_OFFSET.store(st.offset, Ordering::SeqCst);
        SEEN.store(
            SEEN_VALID | u32::from(st.error) << 8 | u32::from(st.state),
            Ordering::SeqCst,
        );
    }

    fn clear_seen() {
        SEEN.store(0, Ordering::SeqCst);
    }

    fn seen() -> Option<Seen> {
        let v = SEEN.load(Ordering::SeqCst);
        if v & SEEN_VALID == 0 {
            return None;
        }
        Some(Seen {
            state: v as u8,
            error: (v >> 8) as u8,
            offset: SEEN_OFFSET.load(Ordering::SeqCst),
        })
    }

    fn log_seen() {
        match Self::seen() {
            Some(s) => defmt::warn!(
                "front fw timeout: last state={} error={} offset={}",
                s.state,
                s.error,
                s.offset
            ),
            None => defmt::warn!("front fw timeout: front never answered"),
        }
    }

    pub fn error_response(e: FrontError) -> Response {
        match (e, Self::seen()) {
            (FrontError::Timeout | FrontError::Link, Some(s)) => Response::ErrDetail {
                code: e.code(),
                state: s.state,
                error: s.error,
                offset: s.offset,
            },
            _ => Response::Err(e.code()),
        }
    }

    fn bus() -> Result<ControlBusType, FrontError> {
        let p = BUS_PTR.load(Ordering::SeqCst);
        if p.is_null() {
            return Err(FrontError::Link);
        }
        Ok(unsafe { &*p })
    }

    /// Proxy calls do NOT hold the bus across their waits: every SPI exchange
    /// takes and drops the bus lock (see `Link`). embassy Mutex keeps one waker,
    /// so with several tasks queued on a lock held for seconds they wake each
    /// other forever at P3 and starve thread mode (USB, and the CLI task that
    /// owns this call).
    async fn lock() -> Result<Link, FrontError> {
        Self::touch();
        Self::link()
    }

    fn link() -> Result<Link, FrontError> {
        Self::bus()?;
        Ok(Link)
    }

    async fn lock_untouched() -> Result<BusGuard, FrontError> {
        let bus = Self::bus()?;
        match lock_bus_timeout(bus, Duration::from_millis(LOCK_TIMEOUT_MS), file!(), line!()).await {
            Some(g) => Ok(g),
            None => {
                note_timeout(TimeoutSite::ProxyLock);
                Err(FrontError::Timeout)
            }
        }
    }

    async fn send_retry<M: PacketSerializable>(
        spi: &mut Link,
        msg: &M,
    ) -> Result<(), FrontError> {
        for _ in 0..ATTEMPTS {
            if spi.send(msg).await.is_ok() {
                return Ok(());
            }
            Timer::after(Duration::from_millis(5)).await;
        }
        Err(FrontError::Link)
    }

    fn judge(
        st: &FwStatusResponse,
        done: &mut impl FnMut(&FwStatusResponse) -> bool,
    ) -> Option<Result<FwStatusResponse, FrontError>> {
        if st.error != 0 {
            return Some(Err(FrontError::from_code(st.error)));
        }
        if st.state == STATE_ERROR {
            return Some(Err(FrontError::Front(FwError::BadState)));
        }
        if done(st) {
            return Some(Ok(*st));
        }
        None
    }

    async fn poll(
        spi: &mut Link,
        done: impl FnMut(&FwStatusResponse) -> bool,
        timeout_ms: u64,
    ) -> Result<FwStatusResponse, FrontError> {
        Self::poll_with(spi, done, timeout_ms, DEAD_LINK_MS).await
    }

    /// `dead_ms`: give up as Link after this long without any reply. Waiting for
    /// the front to reboot passes the full timeout: silence is expected there.
    async fn poll_with(
        spi: &mut Link,
        mut done: impl FnMut(&FwStatusResponse) -> bool,
        timeout_ms: u64,
        dead_ms: u64,
    ) -> Result<FwStatusResponse, FrontError> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let dead_at = Instant::now() + Duration::from_millis(dead_ms.min(timeout_ms));
        let mut replied = false;
        loop {
            Self::touch();
            if let Ok(pkt) = spi.send(&FwStatusQuery).await {
                if let Some(st) = FwStatusResponse::deserialize(&pkt) {
                    replied = true;
                    Self::note_seen(&st);
                    if let Some(r) = Self::judge(&st, &mut done) {
                        return r;
                    }
                }
            }
            if let Ok(pkt) = spi.receive_packet().await {
                if let Some(st) = FwStatusResponse::deserialize(&pkt) {
                    replied = true;
                    Self::note_seen(&st);
                    if let Some(r) = Self::judge(&st, &mut done) {
                        return r;
                    }
                }
            }
            // A front that never answers (held in reset, link dead) fails as
            // Link after DEAD_LINK_MS instead of holding the CLI for the full wait.
            if Instant::now() >= deadline || (!replied && Instant::now() >= dead_at) {
                break;
            }
            Timer::after(Duration::from_millis(10)).await;
        }
        note_timeout(TimeoutSite::ProxyPoll);
        Self::log_seen();
        if replied {
            Err(FrontError::Timeout)
        } else {
            Err(FrontError::Link)
        }
    }
}

#[embassy_executor::task]
pub async fn front_fw_watchdog_task() {
    loop {
        Timer::after(Duration::from_secs(1)).await;
        FrontProxy::abort_if_idle().await;
    }
}

/// Handle for one proxy call; each exchange locks the bus only for its own transfer.
struct Link;

impl Link {
    async fn send<M: PacketSerializable>(&mut self, msg: &M) -> Result<Packet, ()> {
        let mut bus = FrontProxy::lock_untouched().await.map_err(|_| ())?;
        bus.send(msg).await
    }

    async fn receive_packet(&mut self) -> Result<Packet, ()> {
        let mut bus = FrontProxy::lock_untouched().await.map_err(|_| ())?;
        bus.receive_packet().await
    }
}

// ---- request path -----------------------------------------------------------
//
// The CLI task runs on the thread-mode executor; every other control-bus user
// runs on the P3 interrupt executor. A thread-mode task must never hold the bus
// mutex: its P3 waiters can livelock (embassy Mutex has one waker) and keep
// the holder from ever running to release it. So the CLI only posts a request;
// `fw_proxy_task` (P3) does all front SPI work and answers.

enum Req {
    Begin { size: u32, crc32: u32 },
    Data { offset: u32, len: usize, data: [u8; FW_SPI_CHUNK_MAX] },
    Commit,
    Abort,
    Info,
    Status,
}

enum Rep {
    Unit,
    Status(FwStatusResponse),
    Info(FwInfoResponse),
}

type Reply = Result<Rep, FrontError>;

static REQ: Channel<PlatformMutex, (u32, Req), 1> = Channel::new();
static REP: Signal<PlatformMutex, (u32, Reply)> = Signal::new();
static NEXT_ID: AtomicU32 = AtomicU32::new(0);
/// Longest legitimate call (commit: info + 3 commit attempts + reboot wait + info) is ~33 s.
const CALL_MS: u64 = 60_000;

impl FrontProxy {
    async fn call(req: Req) -> Reply {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed).wrapping_add(1).max(1);
        let deadline = Instant::now() + Duration::from_millis(CALL_MS);
        let left = |d: Instant| d.saturating_duration_since(Instant::now());
        if with_timeout(left(deadline), REQ.send((id, req))).await.is_err() {
            return Err(FrontError::Timeout);
        }
        loop {
            match with_timeout(left(deadline), REP.wait()).await {
                Ok((rid, reply)) if rid == id => return reply,
                Ok(_) => {} // answer of an earlier, abandoned call
                Err(_) => return Err(FrontError::Timeout),
            }
        }
    }

    pub async fn begin(size: u32, crc32: u32) -> Result<(), FrontError> {
        Self::call(Req::Begin { size, crc32 }).await.map(|_| ())
    }

    pub async fn data(offset: u32, data: &[u8]) -> Result<(), FrontError> {
        if data.len() > FW_SPI_CHUNK_MAX {
            return Err(FrontError::Front(FwError::BadSize));
        }
        let mut buf = [0u8; FW_SPI_CHUNK_MAX];
        buf[..data.len()].copy_from_slice(data);
        Self::call(Req::Data { offset, len: data.len(), data: buf })
            .await
            .map(|_| ())
    }

    pub async fn commit() -> Result<(), FrontError> {
        Self::call(Req::Commit).await.map(|_| ())
    }

    pub async fn abort() -> Result<(), FrontError> {
        Self::call(Req::Abort).await.map(|_| ())
    }

    pub async fn status() -> Result<FwStatusResponse, FrontError> {
        match Self::call(Req::Status).await? {
            Rep::Status(s) => Ok(s),
            _ => Err(FrontError::Timeout),
        }
    }

    pub async fn info() -> Result<FwInfoResponse, FrontError> {
        match Self::call(Req::Info).await? {
            Rep::Info(i) => Ok(i),
            _ => Err(FrontError::Timeout),
        }
    }
}

#[embassy_executor::task]
pub async fn fw_proxy_task() {
    loop {
        let (id, req) = REQ.receive().await;
        if id == IDLE_ABORT_ID {
            if SESSION_OPEN.load(Ordering::SeqCst) && FrontProxy::is_idle() {
                match FrontProxy::abort_impl().await {
                    Ok(()) => defmt::warn!("front fw session aborted: host idle"),
                    Err(e) => defmt::warn!("front fw idle abort failed: {}", e.code()),
                }
            }
            continue;
        }
        FrontProxy::clear_seen();
        let reply: Reply = match req {
            Req::Begin { size, crc32 } => FrontProxy::begin_impl(size, crc32).await.map(|_| Rep::Unit),
            Req::Data { offset, len, data } => {
                FrontProxy::data_impl(offset, &data[..len]).await.map(|_| Rep::Unit)
            }
            Req::Commit => FrontProxy::commit_impl().await.map(|_| Rep::Unit),
            Req::Abort => FrontProxy::abort_impl().await.map(|_| Rep::Unit),
            Req::Status => FrontProxy::status_impl().await.map(Rep::Status),
            Req::Info => FrontProxy::info_impl().await.map(Rep::Info),
        };
        REP.signal((id, reply));
    }
}
