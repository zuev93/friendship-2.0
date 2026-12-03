use core::sync::atomic::{AtomicBool, Ordering};

use common::PlatformMutex;
use embassy_stm32::peripherals::BKPSRAM;
use embassy_stm32::Peri;
use embassy_sync::watch::Watch;

const CRASH_MAGIC: u32 = 0xDEAD_BEEF;
const BKPSRAM_BASE: usize = 0x4003_6400;

static READY: AtomicBool = AtomicBool::new(false);

#[repr(u8)]
#[derive(Clone, Copy)]
pub enum ResetReason {
    Unknown = 0,
    HardFault = 1,
    Panic = 2,
    Watchdog = 3,
}

impl ResetReason {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::HardFault,
            2 => Self::Panic,
            3 => Self::Watchdog,
            _ => Self::Unknown,
        }
    }
}

#[repr(C)]
struct CrashInfo {
    magic: u32,
    reset_reason: u8,
    _pad: [u8; 3],
    pc: u32,
    lr: u32,
    cfsr: u32,
    hfsr: u32,
    mmfar: u32,
    bfar: u32,
    panic_line: u32,
    panic_file: [u8; 64],
    uptime_secs: u32,
}

#[derive(Clone, Copy)]
pub struct CrashInfoSnapshot {
    pub reset_reason: u8,
    pub pc: u32,
    pub lr: u32,
    pub cfsr: u32,
    pub hfsr: u32,
    pub mmfar: u32,
    pub bfar: u32,
    pub panic_line: u32,
    pub panic_file: [u8; 64],
    pub uptime_secs: u32,
}

pub static LAST_CRASH: Watch<PlatformMutex, CrashInfoSnapshot, 2> = Watch::new();

pub fn init(bkpsram: Peri<'static, BKPSRAM>) {
    embassy_stm32::pac::RCC
        .ahb1enr()
        .modify(|w| w.set_bkpramen(true));
    cortex_m::asm::dsb();
    cortex_m::asm::nop();

    let _ = embassy_stm32::backup_sram::BackupMemory::new(bkpsram);
    READY.store(true, Ordering::Release);
}

fn crash_info_ptr() -> Option<*mut CrashInfo> {
    if !READY.load(Ordering::Acquire) {
        return None;
    }
    Some(BKPSRAM_BASE as *mut CrashInfo)
}

pub fn check_and_take() -> Option<CrashInfoSnapshot> {
    let info = crash_info_ptr()?;
    unsafe {
        let magic = core::ptr::read_volatile(&raw const (*info).magic);
        if magic != CRASH_MAGIC {
            return None;
        }

        let snapshot = CrashInfoSnapshot {
            reset_reason: core::ptr::read_volatile(&raw const (*info).reset_reason),
            pc: core::ptr::read_volatile(&raw const (*info).pc),
            lr: core::ptr::read_volatile(&raw const (*info).lr),
            cfsr: core::ptr::read_volatile(&raw const (*info).cfsr),
            hfsr: core::ptr::read_volatile(&raw const (*info).hfsr),
            mmfar: core::ptr::read_volatile(&raw const (*info).mmfar),
            bfar: core::ptr::read_volatile(&raw const (*info).bfar),
            panic_line: core::ptr::read_volatile(&raw const (*info).panic_line),
            panic_file: core::ptr::read_volatile(&raw const (*info).panic_file),
            uptime_secs: core::ptr::read_volatile(&raw const (*info).uptime_secs),
        };

        core::ptr::write_volatile(&raw mut (*info).magic, 0);

        Some(snapshot)
    }
}

pub fn write_fault(pc: u32, lr: u32, cfsr: u32, hfsr: u32, mmfar: u32, bfar: u32, uptime: u32) {
    let Some(info) = crash_info_ptr() else {
        return;
    };
    unsafe {
        core::ptr::write_volatile(&raw mut (*info).reset_reason, ResetReason::HardFault as u8);
        core::ptr::write_volatile(&raw mut (*info).pc, pc);
        core::ptr::write_volatile(&raw mut (*info).lr, lr);
        core::ptr::write_volatile(&raw mut (*info).cfsr, cfsr);
        core::ptr::write_volatile(&raw mut (*info).hfsr, hfsr);
        core::ptr::write_volatile(&raw mut (*info).mmfar, mmfar);
        core::ptr::write_volatile(&raw mut (*info).bfar, bfar);
        core::ptr::write_volatile(&raw mut (*info).uptime_secs, uptime);
        core::ptr::write_volatile(&raw mut (*info).magic, CRASH_MAGIC);
    }
}

pub fn write_panic(file: &[u8], line: u32, uptime: u32) {
    let Some(info) = crash_info_ptr() else {
        return;
    };
    unsafe {
        core::ptr::write_volatile(&raw mut (*info).reset_reason, ResetReason::Panic as u8);
        core::ptr::write_volatile(&raw mut (*info).panic_line, line);

        let mut buf = [0u8; 64];
        let len = file.len().min(64);
        buf[..len].copy_from_slice(&file[..len]);
        core::ptr::write_volatile(&raw mut (*info).panic_file, buf);

        core::ptr::write_volatile(&raw mut (*info).uptime_secs, uptime);
        core::ptr::write_volatile(&raw mut (*info).magic, CRASH_MAGIC);
    }
}

pub fn write_watchdog(uptime: u32) {
    let Some(info) = crash_info_ptr() else {
        return;
    };
    unsafe {
        core::ptr::write_volatile(&raw mut (*info).reset_reason, ResetReason::Watchdog as u8);
        core::ptr::write_volatile(&raw mut (*info).uptime_secs, uptime);
        core::ptr::write_volatile(&raw mut (*info).magic, CRASH_MAGIC);
    }
}

/// Last front-link failure, kept in BKPSRAM beside the crash record so it
/// survives the reset that follows a wedge (the error log lives in RAM).
#[repr(C)]
struct LinkFailure {
    magic: u32,
    site: u32,
    count: u32,
    uptime_secs: u32,
    holder_line: u32,
    holder_since: u32,
    holder_file: [u8; 24],
}

const LINK_MAGIC: u32 = 0x4C4E_4B31;
const LINK_OFFSET: usize = 0x100;

fn link_failure_ptr() -> Option<*mut LinkFailure> {
    if !READY.load(Ordering::Acquire) {
        return None;
    }
    Some((BKPSRAM_BASE + LINK_OFFSET) as *mut LinkFailure)
}

pub fn write_link_failure(
    site: u32,
    count: u32,
    uptime: u32,
    holder_file: &str,
    holder_line: u32,
    holder_since: u32,
) {
    let Some(p) = link_failure_ptr() else {
        return;
    };
    unsafe {
        core::ptr::write_volatile(&raw mut (*p).site, site);
        core::ptr::write_volatile(&raw mut (*p).count, count);
        core::ptr::write_volatile(&raw mut (*p).uptime_secs, uptime);
        let mut f = [0u8; 24];
        let t = holder_file.as_bytes();
        let t = &t[t.len().saturating_sub(24)..];
        f[..t.len()].copy_from_slice(t);
        core::ptr::write_volatile(&raw mut (*p).holder_file, f);
        core::ptr::write_volatile(&raw mut (*p).holder_line, holder_line);
        core::ptr::write_volatile(&raw mut (*p).holder_since, holder_since);
        core::ptr::write_volatile(&raw mut (*p).magic, LINK_MAGIC);
    }
}

/// (site, count, uptime of the last failure before the previous reset).
pub struct LinkFailureSnapshot {
    pub site: u32,
    pub count: u32,
    pub uptime: u32,
    pub holder_line: u32,
    pub holder_since: u32,
    pub holder_file: [u8; 24],
}

pub fn take_link_failure() -> Option<LinkFailureSnapshot> {
    let p = link_failure_ptr()?;
    unsafe {
        if core::ptr::read_volatile(&raw const (*p).magic) != LINK_MAGIC {
            return None;
        }
        let r = LinkFailureSnapshot {
            site: core::ptr::read_volatile(&raw const (*p).site),
            count: core::ptr::read_volatile(&raw const (*p).count),
            uptime: core::ptr::read_volatile(&raw const (*p).uptime_secs),
            holder_line: core::ptr::read_volatile(&raw const (*p).holder_line),
            holder_since: core::ptr::read_volatile(&raw const (*p).holder_since),
            holder_file: core::ptr::read_volatile(&raw const (*p).holder_file),
        };
        core::ptr::write_volatile(&raw mut (*p).magic, 0);
        Some(r)
    }
}
