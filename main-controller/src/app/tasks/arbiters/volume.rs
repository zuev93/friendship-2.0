use core::sync::atomic::{AtomicI16, AtomicI32, AtomicU32, Ordering};

use common::PlatformMutex;
use druzhba_macros::instrumented;
use embassy_sync::signal::Signal;
use embassy_time::Instant;

use crate::app::events::VOLUME;
use crate::app::types::Volume;
use crate::runtime_stats::TaskId;

pub const DEFAULT_VOLUME_RAW: i16 = 500;
pub const MAX_VOLUME_RAW: i16 = 1000;

static TEST_LOCK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static CURRENT_RAW: AtomicI16 = AtomicI16::new(DEFAULT_VOLUME_RAW);
static PENDING_DELTA: AtomicI32 = AtomicI32::new(0);
static ABSOLUTE_SET: AtomicI16 = AtomicI16::new(i16::MIN);
static LAST_ENCODER_MS: AtomicU32 = AtomicU32::new(0);
static KICK: Signal<PlatformMutex, ()> = Signal::new();

pub struct VolumeTestGuard;

impl Drop for VolumeTestGuard {
    fn drop(&mut self) {
        TEST_LOCK.store(false, Ordering::Release);
    }
}

pub struct VolumeCmd;

impl VolumeCmd {
    pub fn test_lock() -> VolumeTestGuard {
        while TEST_LOCK
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        VolumeTestGuard
    }

    pub fn current_raw() -> i16 {
        CURRENT_RAW.load(Ordering::Relaxed)
    }

    pub fn gain_u8() -> u8 {
        let raw = Self::current_raw().max(0) as u32;
        ((raw * 255) / MAX_VOLUME_RAW as u32) as u8
    }

    pub fn push(delta: i16) -> i16 {
        if delta == 0 {
            return 0;
        }
        PENDING_DELTA.fetch_add(delta as i32, Ordering::Relaxed);
        KICK.signal(());
        delta
    }

    pub fn set(raw: i16) {
        let v = raw.clamp(0, MAX_VOLUME_RAW);
        ABSOLUTE_SET.store(v, Ordering::Relaxed);
        CURRENT_RAW.store(v, Ordering::Relaxed);
        KICK.signal(());
    }

    pub fn from_encoder(steps: i8) -> i16 {
        if steps == 0 {
            return 0;
        }
        let now = Instant::now().as_millis() as u32;
        let last = LAST_ENCODER_MS.swap(now, Ordering::Relaxed);
        let dt = now.wrapping_sub(last);
        let unit = velocity_unit(dt, steps.unsigned_abs());
        let delta = steps as i16 * unit;
        Self::push(delta);
        delta
    }
}

fn velocity_unit(dt_ms: u32, abs_steps: u8) -> i16 {
    let burst = abs_steps as i16;
    let speed = if dt_ms < 12 {
        40
    } else if dt_ms < 25 {
        24
    } else if dt_ms < 50 {
        14
    } else if dt_ms < 100 {
        8
    } else {
        4
    };
    let boosted = speed + (burst - 1) * 12;
    boosted.clamp(4, 80)
}

fn publish(raw: i16) {
    let volume = Volume::new(raw);
    CURRENT_RAW.store(volume.raw(), Ordering::Relaxed);
    VOLUME.sender().send(volume);
}

#[instrumented(TaskId::VolumeArbiter)]
#[embassy_executor::task]
pub async fn volume_arbiter_task() {
    let mut volume = Volume::new(DEFAULT_VOLUME_RAW);
    publish(volume.raw());

    loop {
        KICK.wait().await;

        let abs = ABSOLUTE_SET.swap(i16::MIN, Ordering::Relaxed);
        if abs != i16::MIN {
            PENDING_DELTA.store(0, Ordering::Relaxed);
            let new_val = Volume::new(abs);
            if new_val != volume {
                volume = new_val;
                publish(volume.raw());
            }
            continue;
        }

        let delta = PENDING_DELTA.swap(0, Ordering::Relaxed);
        if delta == 0 {
            continue;
        }
        let new_val =
            Volume::new((volume.raw() as i32 + delta).clamp(0, MAX_VOLUME_RAW as i32) as i16);
        if new_val != volume {
            volume = new_val;
            publish(volume.raw());
        }
    }
}
