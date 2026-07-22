use core::sync::atomic::{AtomicU16, AtomicU32, Ordering};

pub struct AudioPathStats;

static SPK_SENT: AtomicU32 = AtomicU32::new(0);
static SPK_DROP: AtomicU32 = AtomicU32::new(0);
static I2S_RECV: AtomicU32 = AtomicU32::new(0);
static I2S_UNDERRUN: AtomicU32 = AtomicU32::new(0);
static I2S_WRITE_OK: AtomicU32 = AtomicU32::new(0);
static I2S_WRITE_FAIL: AtomicU32 = AtomicU32::new(0);
static I2S_RESTART: AtomicU32 = AtomicU32::new(0);
static PROD_BOUND_JUMP_MAX: AtomicU32 = AtomicU32::new(0);
static I2S_BOUND_JUMP_MAX: AtomicU32 = AtomicU32::new(0);
static PROD_LAST: AtomicU16 = AtomicU16::new(32768);
static I2S_LAST: AtomicU16 = AtomicU16::new(32768);

impl AudioPathStats {
    pub fn note_spk_sent(buf: &[u16]) {
        SPK_SENT.fetch_add(1, Ordering::Relaxed);
        Self::note_bound_jump(buf, &PROD_LAST, &PROD_BOUND_JUMP_MAX);
    }

    pub fn note_spk_drop(buf: &[u16]) {
        SPK_DROP.fetch_add(1, Ordering::Relaxed);
        Self::note_bound_jump(buf, &PROD_LAST, &PROD_BOUND_JUMP_MAX);
    }

    pub fn note_i2s_recv(buf: &[u16]) {
        I2S_RECV.fetch_add(1, Ordering::Relaxed);
        Self::note_bound_jump(buf, &I2S_LAST, &I2S_BOUND_JUMP_MAX);
    }

    pub fn note_i2s_underrun() {
        I2S_UNDERRUN.fetch_add(1, Ordering::Relaxed);
    }

    pub fn note_i2s_write_ok() {
        I2S_WRITE_OK.fetch_add(1, Ordering::Relaxed);
    }

    pub fn note_i2s_write_fail() {
        I2S_WRITE_FAIL.fetch_add(1, Ordering::Relaxed);
    }

    pub fn note_i2s_restart() {
        I2S_RESTART.fetch_add(1, Ordering::Relaxed);
    }

    pub fn spk_sent() -> u32 {
        SPK_SENT.load(Ordering::Relaxed)
    }

    pub fn spk_drop() -> u32 {
        SPK_DROP.load(Ordering::Relaxed)
    }

    pub fn i2s_recv() -> u32 {
        I2S_RECV.load(Ordering::Relaxed)
    }

    pub fn i2s_underrun() -> u32 {
        I2S_UNDERRUN.load(Ordering::Relaxed)
    }

    pub fn i2s_write_ok() -> u32 {
        I2S_WRITE_OK.load(Ordering::Relaxed)
    }

    pub fn i2s_write_fail() -> u32 {
        I2S_WRITE_FAIL.load(Ordering::Relaxed)
    }

    pub fn i2s_restart() -> u32 {
        I2S_RESTART.load(Ordering::Relaxed)
    }

    pub fn prod_bound_jump_max() -> u32 {
        PROD_BOUND_JUMP_MAX.load(Ordering::Relaxed)
    }

    pub fn i2s_bound_jump_max() -> u32 {
        I2S_BOUND_JUMP_MAX.load(Ordering::Relaxed)
    }

    pub fn snapshot() -> PathRates {
        PathRates {
            spk_sent: SPK_SENT.load(Ordering::Relaxed),
            spk_drop: SPK_DROP.load(Ordering::Relaxed),
            i2s_recv: I2S_RECV.load(Ordering::Relaxed),
            i2s_underrun: I2S_UNDERRUN.load(Ordering::Relaxed),
            i2s_write_ok: I2S_WRITE_OK.load(Ordering::Relaxed),
            i2s_write_fail: I2S_WRITE_FAIL.load(Ordering::Relaxed),
            i2s_restart: I2S_RESTART.load(Ordering::Relaxed),
            prod_bound_jump_max: PROD_BOUND_JUMP_MAX.swap(0, Ordering::Relaxed),
            i2s_bound_jump_max: I2S_BOUND_JUMP_MAX.swap(0, Ordering::Relaxed),
        }
    }

    pub fn delta(prev: &PathRates, cur: &PathRates) -> PathRates {
        PathRates {
            spk_sent: cur.spk_sent.wrapping_sub(prev.spk_sent),
            spk_drop: cur.spk_drop.wrapping_sub(prev.spk_drop),
            i2s_recv: cur.i2s_recv.wrapping_sub(prev.i2s_recv),
            i2s_underrun: cur.i2s_underrun.wrapping_sub(prev.i2s_underrun),
            i2s_write_ok: cur.i2s_write_ok.wrapping_sub(prev.i2s_write_ok),
            i2s_write_fail: cur.i2s_write_fail.wrapping_sub(prev.i2s_write_fail),
            i2s_restart: cur.i2s_restart.wrapping_sub(prev.i2s_restart),
            prod_bound_jump_max: cur.prod_bound_jump_max,
            i2s_bound_jump_max: cur.i2s_bound_jump_max,
        }
    }

    fn note_bound_jump(buf: &[u16], last: &AtomicU16, max_jump: &AtomicU32) {
        if buf.is_empty() {
            return;
        }
        let prev = last.load(Ordering::Relaxed);
        let first = buf[0];
        let jump = first.abs_diff(prev) as u32;
        max_jump.fetch_max(jump, Ordering::Relaxed);
        last.store(*buf.last().unwrap_or(&first), Ordering::Relaxed);
    }
}

#[derive(Clone, Copy)]
pub struct PathRates {
    pub spk_sent: u32,
    pub spk_drop: u32,
    pub i2s_recv: u32,
    pub i2s_underrun: u32,
    pub i2s_write_ok: u32,
    pub i2s_write_fail: u32,
    pub i2s_restart: u32,
    pub prod_bound_jump_max: u32,
    pub i2s_bound_jump_max: u32,
}
