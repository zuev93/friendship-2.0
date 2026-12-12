use core::ptr::write_volatile;
use core::sync::atomic::{fence, Ordering};

use druzhba_common::cache_maint::CacheMaint;
use druzhba_common::fw_image::ImageMeta;
use embassy_stm32::pac;

use crate::boot_guard::BootGuard;

pub const BANK_SIZE: u32 = 1024 * 1024;
pub const ERASE_SIZE: u32 = 8192;
pub const WRITE_SIZE: usize = 16;
const FLASH_BASE: u32 = 0x0800_0000;
const FLASH_ERASE_SPINS: u32 = 50_000_000;
const FLASH_PROGRAM_SPINS: u32 = 40_000;
const INACTIVE_ABS: u32 = FLASH_BASE + BANK_SIZE;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle = 0,
    Erasing = 5,
    Receiving = 1,
    Ready = 2,
    Committing = 3,
    Error = 4,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Ok = 0,
    BadSize = 2,
    BadState = 3,
    BadOffset = 4,
    FlashErase = 5,
    FlashWrite = 6,
    CrcMismatch = 7,
    FlashEcc = 8,
    Busy = 9,
}

pub struct Session {
    pub state: State,
    pub size: u32,
    pub expected_crc: u32,
    pub next_offset: u32,
    running_crc: u32,
    pub last_error: Error,
    erase_sectors_total: u8,
    erase_sectors_done: u8,
    write_buf: [u8; WRITE_SIZE],
    write_len: usize,
    write_base: u32,
}

impl Session {
    pub const fn new() -> Self {
        Self {
            state: State::Idle,
            size: 0,
            expected_crc: 0,
            next_offset: 0,
            running_crc: 0xFFFF_FFFF,
            last_error: Error::Ok,
            erase_sectors_total: 0,
            erase_sectors_done: 0,
            write_buf: [0xFF; WRITE_SIZE],
            write_len: 0,
            write_base: 0,
        }
    }

    pub fn abort(&mut self) {
        *self = Self::new();
    }

    pub fn begin(&mut self, size: u32, crc32: u32) -> Result<(), Error> {
        if size == 0 || size > BootGuard::META_OFFSET {
            self.fail(Error::BadSize);
            return Err(Error::BadSize);
        }
        if let Err(e) = write_staging_marker() {
            self.fail(e);
            return Err(e);
        }
        self.size = size;
        self.expected_crc = crc32;
        self.next_offset = 0;
        self.running_crc = 0xFFFF_FFFF;
        self.write_len = 0;
        self.write_buf = [0xFF; WRITE_SIZE];
        self.last_error = Error::Ok;
        let span = ((size + ERASE_SIZE - 1) / ERASE_SIZE * ERASE_SIZE).min(BANK_SIZE);
        self.erase_sectors_total = (span / ERASE_SIZE) as u8;
        self.erase_sectors_done = 0;
        self.state = State::Erasing;
        Ok(())
    }

    /// True when a Begin with the same size and CRC is already being served (erasing,
    /// or receiving at offset 0): a repeated Begin must not restart the erase.
    pub fn is_same_begin(&self, size: u32, crc32: u32) -> bool {
        let fresh = self.state == State::Erasing
            || (self.state == State::Receiving && self.next_offset == 0);
        fresh && self.size == size && self.expected_crc == crc32
    }

    pub fn poll_erase_step(&mut self) -> bool {
        if self.state != State::Erasing {
            return false;
        }
        if self.erase_sectors_done >= self.erase_sectors_total {
            self.state = State::Receiving;
            return false;
        }
        let bank2 = inactive_physical_bank2();
        let r = match unlock() {
            Ok(()) => {
                let erased = erase_sector_physical(bank2, self.erase_sectors_done);
                lock();
                erased
            }
            Err(_) => Err(Error::FlashErase),
        };
        match r {
            Ok(()) => {
                self.erase_sectors_done = self.erase_sectors_done.wrapping_add(1);
                if self.erase_sectors_done >= self.erase_sectors_total {
                    self.state = State::Receiving;
                }
                true
            }
            Err(e) => {
                self.fail(e);
                false
            }
        }
    }

    pub fn accept_data(&mut self, offset: u32, data: &[u8]) -> Result<(), Error> {
        if self.state == State::Erasing {
            return Err(Error::Busy);
        }
        if (self.state == State::Receiving || self.state == State::Ready)
            && !data.is_empty()
            && offset < self.next_offset
            && offset as usize + data.len() == self.next_offset as usize
        {
            return Ok(());
        }
        if self.state != State::Receiving {
            self.fail(Error::BadState);
            return Err(Error::BadState);
        }
        if offset != self.next_offset {
            self.fail(Error::BadOffset);
            return Err(Error::BadOffset);
        }
        if offset as usize + data.len() > self.size as usize {
            self.fail(Error::BadSize);
            return Err(Error::BadSize);
        }

        for &b in data {
            self.feed_crc_byte(b);
            if self.write_len == 0 {
                self.write_base = self.next_offset;
                self.write_buf = [0xFF; WRITE_SIZE];
            }
            self.write_buf[self.write_len] = b;
            self.write_len += 1;
            self.next_offset += 1;
            if self.write_len == WRITE_SIZE {
                self.flush_unit()?;
            }
        }

        if self.next_offset == self.size {
            if self.write_len > 0 {
                self.flush_unit()?;
            }
            let got = !self.running_crc;
            if got != self.expected_crc {
                self.fail(Error::CrcMismatch);
                return Err(Error::CrcMismatch);
            }
            if let Err(e) = verify_inactive(self.size, self.expected_crc) {
                self.fail(e);
                return Err(e);
            }
            self.state = State::Ready;
        }
        Ok(())
    }

    pub fn commit(&mut self) -> Result<(), Error> {
        if self.state != State::Ready {
            self.fail(Error::BadState);
            return Err(Error::BadState);
        }
        self.state = State::Committing;
        let staged = verify_inactive(self.size, self.expected_crc)
            .and_then(|()| {
                if inactive_looks_bootable() {
                    Ok(())
                } else {
                    Err(Error::CrcMismatch)
                }
            })
            .and_then(|()| write_image_meta(self.size, self.expected_crc));
        if let Err(e) = staged {
            self.fail(e);
            return Err(e);
        }
        BootGuard::arm_trial();
        if let Err(e) = perform_bank_swap() {
            BootGuard::disarm_trial();
            self.fail(e);
            return Err(e);
        }
        Ok(())
    }

    pub fn status_bytes(&self) -> (u8, u8, u32, u32) {
        (
            self.state as u8,
            self.last_error as u8,
            self.next_offset,
            self.size,
        )
    }

    pub fn ui_snapshot(&self) -> (State, Error, u32, u32) {
        (self.state, self.last_error, self.next_offset, self.size)
    }

    fn flush_unit(&mut self) -> Result<(), Error> {
        if let Err(e) = write_inactive_unit(self.write_base, &self.write_buf) {
            self.fail(e);
            return Err(e);
        }
        self.write_len = 0;
        Ok(())
    }

    fn feed_crc_byte(&mut self, b: u8) {
        self.running_crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (self.running_crc & 1).wrapping_neg();
            self.running_crc = (self.running_crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }

    fn fail(&mut self, err: Error) {
        self.state = State::Error;
        self.last_error = err;
    }
}

pub(crate) fn banks_swapped() -> bool {
    pac::FLASH.optcr().read().swap_bank().to_bits() != 0
}

fn inactive_physical_bank2() -> bool {
    !banks_swapped()
}

fn write_inactive_unit(offset: u32, unit: &[u8; WRITE_SIZE]) -> Result<(), Error> {
    if offset as usize + WRITE_SIZE > BANK_SIZE as usize {
        return Err(Error::BadSize);
    }
    if offset % WRITE_SIZE as u32 != 0 {
        return Err(Error::FlashWrite);
    }
    let addr = INACTIVE_ABS + offset;
    unlock().map_err(|_| Error::FlashWrite)?;
    let r = blocking_write_unit(addr, unit).and_then(|()| read_back_unit(addr, unit));
    lock();
    r
}

pub(crate) fn clear_ecc_detect() {
    pac::FLASH.eccdetr().write(|w| w.set_eccd(true));
}

pub(crate) fn ecc_detected() -> bool {
    pac::FLASH.eccdetr().read().eccd()
}

fn read_back_unit(addr: u32, unit: &[u8; WRITE_SIZE]) -> Result<(), Error> {
    CacheMaint::invalidate_after_flash();
    BootGuard::begin_ecc_scope();
    let mut matches = true;
    for (i, chunk) in unit.chunks_exact(4).enumerate() {
        let want = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let got = unsafe { core::ptr::read_volatile((addr + 4 * i as u32) as *const u32) };
        if got != want {
            matches = false;
        }
    }
    if BootGuard::end_ecc_scope() {
        return Err(Error::FlashEcc);
    }
    if !matches {
        return Err(Error::FlashWrite);
    }
    Ok(())
}

fn verify_inactive(size: u32, expected_crc: u32) -> Result<(), Error> {
    CacheMaint::invalidate_after_flash();
    BootGuard::begin_ecc_scope();
    let mut crc: u32 = 0xFFFF_FFFF;
    let mut offset = 0u32;
    while offset < size {
        let n = ((size - offset) as usize).min(256);
        let ptr = (INACTIVE_ABS + offset) as *const u8;
        for i in 0..n {
            let b = unsafe { core::ptr::read_volatile(ptr.add(i)) };
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        offset += n as u32;
    }
    if BootGuard::end_ecc_scope() {
        return Err(Error::FlashEcc);
    }
    if !crc != expected_crc {
        return Err(Error::CrcMismatch);
    }
    Ok(())
}

fn inactive_looks_bootable() -> bool {
    CacheMaint::invalidate_after_flash();
    let mut hdr = [0u8; 8];
    let ptr = INACTIVE_ABS as *const u8;
    for i in 0..8 {
        hdr[i] = unsafe { core::ptr::read_volatile(ptr.add(i)) };
    }
    if hdr.iter().all(|&b| b == 0xFF) {
        return false;
    }
    let sp = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let reset = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    let sp_ok = (0x2000_0000..=0x200A_0000).contains(&sp) && (sp & 7) == 0;
    let reset_ok = (0x0800_0000..0x0820_0000).contains(&reset) && (reset & 1) == 1;
    sp_ok && reset_ok
}

fn write_staging_marker() -> Result<(), Error> {
    unlock().map_err(|_| Error::FlashErase)?;
    let erased = erase_sector_physical(
        inactive_physical_bank2(),
        (BootGuard::META_OFFSET / ERASE_SIZE) as u8,
    );
    lock();
    erased?;
    write_inactive_unit(BootGuard::META_OFFSET, &ImageMeta::staging_marker())
}

fn write_image_meta(size: u32, crc: u32) -> Result<(), Error> {
    let meta = ImageMeta { size, crc };
    unlock().map_err(|_| Error::FlashErase)?;
    let erased = erase_sector_physical(
        inactive_physical_bank2(),
        (BootGuard::META_OFFSET / ERASE_SIZE) as u8,
    );
    lock();
    erased?;
    write_inactive_unit(BootGuard::META_OFFSET, &meta.encode())?;
    if BootGuard::read_inactive_meta() != Some(meta) {
        return Err(Error::FlashWrite);
    }
    Ok(())
}

pub(crate) fn perform_bank_swap() -> Result<(), Error> {
    if !inactive_looks_bootable() {
        return Err(Error::CrcMismatch);
    }
    while flash_busy() {}
    clear_err();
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
    CacheMaint::invalidate_after_flash();
    Ok(())
}

pub fn system_reset() -> ! {
    cortex_m::peripheral::SCB::sys_reset()
}

fn unlock() -> Result<(), Error> {
    wait_idle(FLASH_ERASE_SPINS)?;
    if pac::FLASH.nscr().read().lock() {
        pac::FLASH.nskeyr().write_value(0x4567_0123);
        pac::FLASH.nskeyr().write_value(0xCDEF_89AB);
    }
    Ok(())
}

fn lock() {
    if !pac::FLASH.nscr().read().lock() {
        pac::FLASH.nscr().modify(|r| r.set_lock(true));
    }
}

fn erase_sector_physical(bank2: bool, snb: u8) -> Result<(), Error> {
    wait_idle(FLASH_ERASE_SPINS).map_err(|_| Error::FlashErase)?;
    clear_err();
    pac::FLASH.nscr().modify(|r| {
        r.set_bksel(if bank2 {
            pac::flash::vals::NscrBksel::B0x1
        } else {
            pac::flash::vals::NscrBksel::B0x0
        });
        r.set_snb(snb);
        r.set_ser(true);
    });
    pac::FLASH.nscr().modify(|r| r.set_strt(true));
    fence(Ordering::SeqCst);
    let ret = wait_ready(FLASH_ERASE_SPINS).map_err(|_| Error::FlashErase);
    pac::FLASH.nscr().modify(|w| w.set_ser(false));
    clear_err();
    ret
}

fn blocking_write_unit(addr: u32, buf: &[u8; WRITE_SIZE]) -> Result<(), Error> {
    wait_idle(FLASH_PROGRAM_SPINS).map_err(|_| Error::FlashWrite)?;
    clear_err();
    let words = [
        u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]),
        u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]),
        u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
        u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]),
    ];
    let ready = cortex_m::interrupt::free(|_| {
        pac::FLASH.nscr().modify(|w| w.set_pg(true));
        cortex_m::asm::isb();
        cortex_m::asm::dsb();
        unsafe {
            write_volatile(addr as *mut u32, words[0]);
            write_volatile((addr + 4) as *mut u32, words[1]);
            write_volatile((addr + 8) as *mut u32, words[2]);
            write_volatile((addr + 12) as *mut u32, words[3]);
        }
        cortex_m::asm::dsb();
        fence(Ordering::SeqCst);
        let ready = wait_ready(FLASH_PROGRAM_SPINS).map_err(|_| Error::FlashWrite);
        pac::FLASH.nscr().modify(|w| w.set_pg(false));
        ready
    });
    clear_err();
    ready
}

fn wait_idle(limit: u32) -> Result<(), Error> {
    let mut spins = 0u32;
    while flash_busy() {
        spins += 1;
        if spins > limit {
            return Err(Error::Busy);
        }
    }
    Ok(())
}

fn wait_ready(limit: u32) -> Result<(), Error> {
    wait_idle(limit)?;
    let sr = pac::FLASH.nssr().read();
    if sr.wrperr() || sr.pgserr() || sr.strberr() || sr.incerr() || sr.obkerr() || sr.obkwerr() {
        return Err(Error::FlashWrite);
    }
    Ok(())
}

fn flash_busy() -> bool {
    let sr = pac::FLASH.nssr().read();
    sr.bsy() || sr.dbne() || sr.wbne()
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
