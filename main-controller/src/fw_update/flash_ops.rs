use core::cell::RefCell;
use core::ptr::write_volatile;
use core::sync::atomic::{fence, AtomicBool, Ordering as AtomicOrdering};

use embassy_stm32::flash::{Error as FlashError, Flash};
use embassy_stm32::pac;
use embassy_stm32::peripherals::FLASH as FLASH_PERI;
use embassy_stm32::Peri;
use embassy_sync::blocking_mutex::{raw::CriticalSectionRawMutex, Mutex};
use static_cell::StaticCell;

use super::session::{FwError, BANK_SIZE, ERASE_SIZE, IMAGE_META_OFFSET, WRITE_SIZE};

const IMAGE_META_MAGIC: u32 = 0x4657_4831;

type FlashMutex =
    Mutex<CriticalSectionRawMutex, RefCell<Option<Flash<'static, embassy_stm32::flash::Blocking>>>>;

static FLASH: StaticCell<FlashMutex> = StaticCell::new();
static FLASH_READY: AtomicBool = AtomicBool::new(false);
static LAST_NSCR: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static LAST_NSSR: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static LAST_LOCK: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static FLASH_REF: Mutex<CriticalSectionRawMutex, RefCell<Option<&'static FlashMutex>>> =
    Mutex::new(RefCell::new(None));

pub fn init_flash(flash: Peri<'static, FLASH_PERI>) {
    let f = Flash::new_blocking(flash);
    let mutex = FLASH.init(Mutex::new(RefCell::new(Some(f))));
    FLASH_REF.lock(|cell| {
        *cell.borrow_mut() = Some(mutex);
    });
    FLASH_READY.store(true, AtomicOrdering::SeqCst);
}

pub fn banks_swapped() -> bool {
    optsr_cur_raw() & (1 << 31) != 0
}

pub fn optcr_raw() -> u32 {
    pac::FLASH.optcr().read().0
}

pub fn optsr_cur_raw() -> u32 {
    pac::FLASH.optsr_cur().read().0
}

pub fn read_flash_words(abs_addr: u32, out: &mut [u32]) {
    for (i, w) in out.iter_mut().enumerate() {
        let p = (abs_addr + (i as u32) * 4) as *const u32;
        *w = unsafe { core::ptr::read_volatile(p) };
    }
}

pub fn invalidate_icache() {
    let icache = embassy_stm32::pac::ICACHE;
    if icache.cr().read().en() {
        icache.cr().modify(|w| w.set_en(false));
        while icache.sr().read().busyf() {}
        icache.fcr().write(|w| w.set_cbsyendf(true));
        icache.cr().modify(|w| w.set_cacheinv(true));
        while !icache.sr().read().bsyendf() {}
        icache.fcr().write(|w| w.set_cbsyendf(true));
    }
    let dcache = embassy_stm32::pac::DCACHE1;
    if dcache.cr().read().en() {
        dcache.cr().modify(|w| w.set_en(false));
        while dcache.sr().read().busyf() {}
        dcache.fcr().write(|w| w.set_cbsyendf(true));
        dcache.cr().modify(|w| w.set_cacheinv(true));
        while !dcache.sr().read().bsyendf() {}
        dcache.fcr().write(|w| w.set_cbsyendf(true));
    }
    cortex_m::asm::dsb();
    cortex_m::asm::isb();
}

fn read_abs(addr: u32, out: &mut [u8]) {
    invalidate_icache();
    for (i, b) in out.iter_mut().enumerate() {
        *b = unsafe { core::ptr::read_volatile((addr + i as u32) as *const u8) };
    }
}

pub fn log_boot_bank_state() {
    invalidate_icache();

    let _swap = banks_swapped();
    let _optcr = optcr_raw();
    let _optsr = optsr_cur_raw();
    let mut b0 = [0u32; 4];
    let mut b1 = [0u32; 4];
    read_flash_words(0x0800_0000, &mut b0);
    read_flash_words(0x0810_0000, &mut b1);
    let _ = (b0, b1);
}

pub fn active_base() -> u32 {
    0x0800_0000
}

pub fn inactive_base() -> u32 {
    0x0800_0000 + BANK_SIZE
}

fn inactive_is_physical_bank2() -> bool {
    !banks_swapped()
}

pub fn erase_inactive_bank(size: u32) -> Result<(), FwError> {
    let sectors = ((size + ERASE_SIZE - 1) / ERASE_SIZE).min(BANK_SIZE / ERASE_SIZE);
    let bank2 = inactive_is_physical_bank2();
    QuadProgram::unlock()?;
    for sector in 0..sectors {
        if let Err(e) = QuadProgram::erase_sector(bank2, sector) {
            QuadProgram::lock();
            return Err(e);
        }
    }
    QuadProgram::lock();
    let mut word = [0u8; 4];
    read_abs(inactive_base(), &mut word);
    if word != [0xFF, 0xFF, 0xFF, 0xFF] {
        return Err(FwError::FlashErase);
    }
    Ok(())
}

pub fn write_inactive_unit(offset: u32, unit: &[u8; WRITE_SIZE]) -> Result<(), FwError> {
    if offset as usize + WRITE_SIZE > BANK_SIZE as usize {
        return Err(FwError::BadSize);
    }
    if offset % WRITE_SIZE as u32 != 0 {
        return Err(FwError::FlashWrite);
    }
    let abs = inactive_base() + offset;
    with_flash(|_| QuadProgram::write(abs, unit)).unwrap_or(Err(FwError::Busy))?;
    let mut got = [0u8; WRITE_SIZE];
    read_abs(abs, &mut got);
    if got != *unit {
        return Err(FwError::FlashWrite);
    }
    Ok(())
}

pub fn verify_inactive(size: u32, expected_crc: u32) -> Result<(), FwError> {
    if size == 0 || size > BANK_SIZE {
        return Err(FwError::BadSize);
    }
    let mut crc: u32 = 0xFFFF_FFFF;
    let mut offset = 0u32;
    let mut buf = [0u8; 256];
    while offset < size {
        let n = ((size - offset) as usize).min(buf.len());
        let chunk = &mut buf[..n];
        read_abs(inactive_base() + offset, chunk);
        for &b in chunk.iter() {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        offset += n as u32;
    }
    if !crc != expected_crc {
        return Err(FwError::CrcMismatch);
    }
    if !inactive_looks_bootable() {
        return Err(FwError::BadState);
    }
    Ok(())
}

pub fn test_inactive_write() -> Result<u32, FwError> {
    let pattern: [u8; WRITE_SIZE] = [
        0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02, 0x03, 0x04, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77,
        0x88,
    ];
    erase_inactive_bank(ERASE_SIZE)?;
    write_inactive_unit(0, &pattern)?;
    let mut readback = [0u8; WRITE_SIZE];
    with_flash(|flash| map_err(flash.blocking_read(BANK_SIZE, &mut readback), false))
        .unwrap_or(Err(FwError::Busy))?;
    if readback != pattern {
        return Err(FwError::FlashWrite);
    }
    let mut word = [0u8; 4];
    word.copy_from_slice(&readback[0..4]);
    Ok(u32::from_le_bytes(word))
}

pub fn inactive_looks_bootable() -> bool {
    let mut hdr = [0u8; 8];
    read_abs(inactive_base(), &mut hdr);
    if hdr.iter().all(|&b| b == 0xFF) || hdr.iter().all(|&b| b == 0x00) {
        return false;
    }
    let sp = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let reset = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    let sp_ok = (0x2000_0000..=0x200A_0000).contains(&sp) && (sp & 7) == 0;
    let reset_ok = (0x0800_0000..0x0820_0000).contains(&reset) && (reset & 1) == 1;
    sp_ok && reset_ok
}

static STAGED_SIZE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

pub fn write_image_meta(size: u32, crc: u32) -> Result<(), FwError> {
    if size == 0 || size > IMAGE_META_OFFSET {
        return Err(FwError::BadSize);
    }
    let sector = IMAGE_META_OFFSET / ERASE_SIZE;
    let bank2 = inactive_is_physical_bank2();
    QuadProgram::unlock()?;
    let erased = QuadProgram::erase_sector(bank2, sector);
    QuadProgram::lock();
    erased?;
    let mut unit = [0xFFu8; WRITE_SIZE];
    unit[0..4].copy_from_slice(&IMAGE_META_MAGIC.to_le_bytes());
    unit[4..8].copy_from_slice(&size.to_le_bytes());
    unit[8..12].copy_from_slice(&crc.to_le_bytes());
    let version = 1u32;
    unit[12..16].copy_from_slice(&version.to_le_bytes());
    write_inactive_unit(IMAGE_META_OFFSET, &unit)
}

pub fn rollback_if_image_corrupt() {
    let mut meta = [0u8; 16];
    read_abs(active_base() + IMAGE_META_OFFSET, &mut meta);
    let magic = u32::from_le_bytes([meta[0], meta[1], meta[2], meta[3]]);
    if magic != IMAGE_META_MAGIC {
        return;
    }
    let size = u32::from_le_bytes([meta[4], meta[5], meta[6], meta[7]]);
    let crc = u32::from_le_bytes([meta[8], meta[9], meta[10], meta[11]]);
    if size == 0 || size > IMAGE_META_OFFSET {
        return;
    }
    if crc32_flash(active_base(), size) == crc {
        return;
    }
    if perform_bank_swap().is_ok() {
        system_reset();
    }
}

fn crc32_flash(base: u32, size: u32) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    let mut offset = 0u32;
    let mut buf = [0u8; 256];
    while offset < size {
        let n = ((size - offset) as usize).min(buf.len());
        let chunk = &mut buf[..n];
        read_abs(base + offset, chunk);
        for &b in chunk.iter() {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        offset += n as u32;
    }
    !crc
}

pub fn note_staged(size: u32) {
    STAGED_SIZE.store(size, AtomicOrdering::SeqCst);
}

pub fn staged_size() -> u32 {
    STAGED_SIZE.load(AtomicOrdering::SeqCst)
}

pub fn perform_bank_swap() -> Result<(), FwError> {
    if !inactive_looks_bootable() {
        return Err(FwError::CrcMismatch);
    }

    while flash_busy() {}
    pac::FLASH.nssr().modify(|_| {});

    pac::FLASH.optkeyr().write(|w| *w = 0x0819_2A3B);
    pac::FLASH.optkeyr().write(|w| *w = 0x4C5D_6E7F);
    while pac::FLASH.optcr().read().optlock() {}

    let next = !banks_swapped();
    pac::FLASH.optsr_prg().modify(|w| {
        w.set_swap_bank(pac::flash::vals::OptsrSwapBank::from_bits(next as u8));
    });
    pac::FLASH.optcr().modify(|w| w.set_optstrt(true));
    while pac::FLASH.optcr().read().optstrt() {}
    pac::FLASH.optcr().modify(|w| w.set_optlock(true));
    invalidate_icache();
    Ok(())
}

pub fn system_reset() -> ! {
    cortex_m::peripheral::SCB::sys_reset()
}

pub struct FlashTrace;

impl FlashTrace {
    pub fn nscr() -> u32 {
        LAST_NSCR.load(AtomicOrdering::SeqCst)
    }

    pub fn nssr() -> u32 {
        LAST_NSSR.load(AtomicOrdering::SeqCst)
    }

    pub fn lock() -> u32 {
        LAST_LOCK.load(AtomicOrdering::SeqCst)
    }
}

pub struct SystemDfu;

impl SystemDfu {
    pub fn jump() -> ! {
        const SYSMEM: u32 = 0x0BF9_7000;
        cortex_m::interrupt::disable();
        unsafe {
            core::ptr::write_volatile(0xE000_E010 as *mut u32, 0);
            core::ptr::write_volatile(0xE000_ED08 as *mut u32, SYSMEM);
            let sp = core::ptr::read_volatile(SYSMEM as *const u32);
            let entry = core::ptr::read_volatile((SYSMEM + 4) as *const u32);
            let lim = 0u32;
            core::arch::asm!(
                "msr msplim, {lim}",
                "msr msp, {sp}",
                "dsb",
                "isb",
                "bx {entry}",
                lim = in(reg) lim,
                sp = in(reg) sp,
                entry = in(reg) entry,
                options(noreturn)
            );
        }
    }
}

fn with_flash<R>(
    f: impl FnOnce(&mut Flash<'static, embassy_stm32::flash::Blocking>) -> R,
) -> Option<R> {
    if !FLASH_READY.load(AtomicOrdering::SeqCst) {
        return None;
    }
    FLASH_REF.lock(|cell| {
        let flash_mutex = match *cell.borrow() {
            Some(m) => m,
            None => return None,
        };
        flash_mutex.lock(|inner| {
            let mut slot = inner.borrow_mut();
            slot.as_mut().map(f)
        })
    })
}

fn map_err(r: Result<(), FlashError>, erase: bool) -> Result<(), FwError> {
    match r {
        Ok(()) => Ok(()),
        Err(FlashError::Size) => Err(FwError::BadSize),
        Err(FlashError::Unaligned) => Err(FwError::FlashWrite),
        Err(FlashError::Protected) => Err(FwError::FlashWrite),
        Err(_) => {
            if erase {
                Err(FwError::FlashErase)
            } else {
                Err(FwError::FlashWrite)
            }
        }
    }
}

fn flash_busy() -> bool {
    let sr = pac::FLASH.nssr().read();
    sr.bsy() || sr.dbne() || sr.wbne()
}

struct QuadProgram;

impl QuadProgram {
    fn write(addr: u32, unit: &[u8; WRITE_SIZE]) -> Result<(), FwError> {
        Self::unlock()?;
        let result = Self::program(addr, unit);
        Self::lock();
        result
    }

    fn unlock() -> Result<(), FwError> {
        while flash_busy() {}
        if pac::FLASH.nscr().read().lock() {
            pac::FLASH.nskeyr().write_value(0x4567_0123);
            pac::FLASH.nskeyr().write_value(0xCDEF_89AB);
        }
        Self::capture();
        if pac::FLASH.nscr().read().lock() {
            Err(FwError::FlashErase)
        } else {
            Ok(())
        }
    }

    fn lock() {
        if !pac::FLASH.nscr().read().lock() {
            pac::FLASH.nscr().write(|w| w.set_lock(true));
        }
    }

    fn clear_err() {
        pac::FLASH.nsccr().write(|w| {
            w.set_clr_eop(true);
            w.set_clr_wrperr(true);
            w.set_clr_pgserr(true);
            w.set_clr_strberr(true);
            w.set_clr_incerr(true);
            w.set_clr_obkerr(true);
            w.set_clr_obkwerr(true);
            w.set_clr_optchangeerr(true);
        });
    }

    fn capture() {
        LAST_NSCR.store(pac::FLASH.nscr().read().0, AtomicOrdering::SeqCst);
        LAST_NSSR.store(pac::FLASH.nssr().read().0, AtomicOrdering::SeqCst);
        LAST_LOCK.store(u32::from(pac::FLASH.nscr().read().lock()), AtomicOrdering::SeqCst);
    }

    fn bksel(bank2: bool) -> pac::flash::vals::NscrBksel {
        if bank2 {
            pac::flash::vals::NscrBksel::B0x1
        } else {
            pac::flash::vals::NscrBksel::B0x0
        }
    }

    fn erase_sector(bank2: bool, sector: u32) -> Result<(), FwError> {
        while flash_busy() {
            unsafe { core::ptr::write_volatile(0x4000_3000 as *mut u32, 0xAAAA) };
        }
        Self::clear_err();
        let bksel = Self::bksel(bank2);
        pac::FLASH.nscr().write(|w| {
            w.set_ser(true);
            w.set_snb(sector as u8);
            w.set_bksel(bksel);
        });
        Self::capture();
        pac::FLASH.nscr().write(|w| {
            w.set_ser(true);
            w.set_snb(sector as u8);
            w.set_bksel(bksel);
            w.set_strt(true);
        });
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        fence(AtomicOrdering::SeqCst);
        let ready = Self::wait_ready();
        Self::capture();
        pac::FLASH.nscr().write(|w| w.set_bksel(bksel));
        ready
    }

    fn program(addr: u32, unit: &[u8; WRITE_SIZE]) -> Result<(), FwError> {
        while flash_busy() {}
        Self::clear_err();
        let bank2 = inactive_is_physical_bank2();
        pac::FLASH.nscr().write(|w| {
            w.set_bksel(Self::bksel(bank2));
            w.set_pg(true);
        });
        let words = [
            u32::from_le_bytes([unit[0], unit[1], unit[2], unit[3]]),
            u32::from_le_bytes([unit[4], unit[5], unit[6], unit[7]]),
            u32::from_le_bytes([unit[8], unit[9], unit[10], unit[11]]),
            u32::from_le_bytes([unit[12], unit[13], unit[14], unit[15]]),
        ];
        cortex_m::interrupt::free(|_| unsafe {
            write_volatile(addr as *mut u32, words[0]);
            write_volatile((addr + 4) as *mut u32, words[1]);
            write_volatile((addr + 8) as *mut u32, words[2]);
            write_volatile((addr + 12) as *mut u32, words[3]);
        });
        fence(AtomicOrdering::SeqCst);
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        let ready = Self::wait_ready();
        Self::capture();
        pac::FLASH.nscr().write(|w| w.set_bksel(Self::bksel(bank2)));
        Self::clear_err();
        ready
    }

    fn wait_ready() -> Result<(), FwError> {
        loop {
            let sr = pac::FLASH.nssr().read();
            if sr.bsy() || sr.dbne() || sr.wbne() {
                unsafe { core::ptr::write_volatile(0x4000_3000 as *mut u32, 0xAAAA) };
                continue;
            }
            if sr.wrperr() || sr.strberr() || sr.incerr() || sr.obkerr() || sr.obkwerr() || sr.optchangeerr()
            {
                return Err(FwError::FlashWrite);
            }
            return Ok(());
        }
    }
}
