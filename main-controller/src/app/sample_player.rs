use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use common::PlatformMutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;

use crate::app::sounds;
use crate::consts::{AUDIO_BUFFER_SIZE, DSP_SAMPLE_RATE};

pub const SAMPLE_RATE_HZ: u32 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SoundId {
    None = 0,
    Startup = 1,
    Shutdown = 2,
    Ding = 3,
}

impl SoundId {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Startup,
            2 => Self::Shutdown,
            3 => Self::Ding,
            _ => Self::None,
        }
    }
}

static PENDING: AtomicU8 = AtomicU8::new(0);
static KEEP_STREAM: AtomicBool = AtomicBool::new(false);
static SINK_LIVE: AtomicBool = AtomicBool::new(false);
static SINK_LIVE_SIG: Signal<PlatformMutex, ()> = Signal::new();
static SOUND_IDLE_SIG: Signal<PlatformMutex, ()> = Signal::new();
static PLAYER: Mutex<CriticalSectionRawMutex, RefCell<SamplePlayer>> =
    Mutex::new(RefCell::new(SamplePlayer::new()));

pub fn request(id: SoundId) {
    if id == SoundId::None {
        return;
    }
    PENDING.store(id as u8, Ordering::Release);
    KEEP_STREAM.store(true, Ordering::Release);
}

pub fn request_ding() {
    request(SoundId::Ding);
}

pub fn stream_keepalive() -> bool {
    KEEP_STREAM.load(Ordering::Acquire) || PENDING.load(Ordering::Acquire) != 0
}

pub fn cancel() {
    PENDING.store(0, Ordering::Release);
    KEEP_STREAM.store(false, Ordering::Release);
    with_player(|p| {
        p.clip = None;
        p.pos_fp = 0;
    });
    SOUND_IDLE_SIG.signal(());
}

pub fn sound_busy() -> bool {
    stream_keepalive()
}

pub async fn wait_sound_idle() {
    while sound_busy() {
        SOUND_IDLE_SIG.wait().await;
    }
}

pub fn set_sink_live(live: bool) {
    SINK_LIVE.store(live, Ordering::Release);
    if live {
        SINK_LIVE_SIG.signal(());
    }
}

pub fn sink_live() -> bool {
    SINK_LIVE.load(Ordering::Acquire)
}

pub async fn wait_sink_live() {
    if sink_live() {
        return;
    }
    SINK_LIVE_SIG.wait().await;
}

pub fn is_active() -> bool {
    with_player(|p| p.clip.is_some())
}

pub fn poll_error_chime() {
    // An error chime never cuts a clip short: the startup melody coincides
    // with the init errors of a degraded board and would otherwise be
    // replaced by the ding.
    if common::log::ERROR_CHIME.try_take().is_some() && !sound_busy() {
        request_ding();
    }
}

pub fn drive(out: &mut [u16; AUDIO_BUFFER_SIZE]) -> bool {
    poll_error_chime();
    with_player(|p| {
        p.poll_requests(sounds::clip);
        p.fill(out)
    })
}

fn take_pending() -> Option<SoundId> {
    let v = PENDING.swap(0, Ordering::AcqRel);
    let id = SoundId::from_u8(v);
    if id == SoundId::None {
        None
    } else {
        Some(id)
    }
}

fn with_player<R>(f: impl FnOnce(&mut SamplePlayer) -> R) -> R {
    PLAYER.lock(|cell| f(&mut cell.borrow_mut()))
}

pub struct PcmClip {
    pub bytes: &'static [u8],
    pub rate_hz: u32,
}

impl PcmClip {
    pub fn len_samples(&self) -> u32 {
        (self.bytes.len() / 2) as u32
    }

    pub fn sample_at(&self, idx: u32) -> i16 {
        let i = (idx as usize) * 2;
        if i + 1 >= self.bytes.len() {
            return 0;
        }
        i16::from_le_bytes([self.bytes[i], self.bytes[i + 1]])
    }
}

struct SamplePlayer {
    clip: Option<&'static PcmClip>,
    pos_fp: u32,
    step_fp: u32,
}

impl SamplePlayer {
    const fn new() -> Self {
        Self {
            clip: None,
            pos_fp: 0,
            step_fp: 0,
        }
    }

    fn play(&mut self, clip: &'static PcmClip) {
        self.clip = Some(clip);
        self.pos_fp = 0;
        self.step_fp = (((clip.rate_hz as u64) << 16) / DSP_SAMPLE_RATE as u64) as u32;
        if self.step_fp == 0 {
            self.step_fp = 1;
        }
        KEEP_STREAM.store(true, Ordering::Release);
    }

    fn stop(&mut self) {
        self.clip = None;
        self.pos_fp = 0;
        KEEP_STREAM.store(false, Ordering::Release);
        SOUND_IDLE_SIG.signal(());
    }

    fn poll_requests(&mut self, resolve: impl Fn(SoundId) -> Option<&'static PcmClip>) {
        if !sink_live() {
            return;
        }
        if let Some(id) = take_pending() {
            if let Some(clip) = resolve(id) {
                self.play(clip);
            } else {
                KEEP_STREAM.store(false, Ordering::Release);
                SOUND_IDLE_SIG.signal(());
            }
        }
    }

    fn fill(&mut self, out: &mut [u16; AUDIO_BUFFER_SIZE]) -> bool {
        let Some(clip) = self.clip else {
            return false;
        };
        let n = clip.len_samples();
        if n == 0 {
            self.stop();
            return false;
        }

        if !sink_live() {
            out.fill(32768);
            return true;
        }

        let mut done = false;
        for s in out.iter_mut() {
            let idx = self.pos_fp >> 16;
            if idx >= n {
                *s = 32768;
                done = true;
                continue;
            }
            let a = clip.sample_at(idx) as i32;
            let b = if idx + 1 < n {
                clip.sample_at(idx + 1) as i32
            } else {
                a
            };
            let frac = (self.pos_fp & 0xFFFF) as i32;
            let y = a + (((b - a) * frac) >> 16);
            *s = (y + 32768).clamp(0, 65535) as u16;
            self.pos_fp = self.pos_fp.wrapping_add(self.step_fp);
        }

        if done || (self.pos_fp >> 16) >= n {
            self.stop();
        }
        true
    }
}
