use core::sync::atomic::{AtomicU32, Ordering};

use common::log::{LogRecord, Severity, Source, MODULE_LEN, TEXT_LEN};

pub const RAM_CAPACITY: usize = 32;
pub const FLASH_CAPACITY: usize = 64;

#[cfg(target_os = "none")]
const FLASH_MAGIC: u32 = 0x4C4F4752;
#[cfg(target_os = "none")]
const FLASH_VERSION: u32 = 1;
#[cfg(target_os = "none")]
const RECORD_BYTES: usize = 2 + MODULE_LEN + 4 + TEXT_LEN + 4;

#[cfg(target_os = "none")]
const FLASH_BASE: usize = 0x080F_E000;

pub struct LogStore {
    entries: [LogRecord; RAM_CAPACITY],
    write_pos: usize,
    stored: usize,
    total: AtomicU32,
    seq: AtomicU32,
}

impl LogStore {
    pub const fn new() -> Self {
        const EMPTY: LogRecord = LogRecord {
            severity: Severity::Warn,
            source: Source::Main,
            module: [0; MODULE_LEN],
            uptime_secs: 0,
            text: [0; TEXT_LEN],
        };
        Self {
            entries: [EMPTY; RAM_CAPACITY],
            write_pos: 0,
            stored: 0,
            total: AtomicU32::new(0),
            seq: AtomicU32::new(0),
        }
    }

    pub fn total(&self) -> u32 {
        self.total.load(Ordering::Relaxed)
    }

    pub fn push(&mut self, record: LogRecord) {
        self.entries[self.write_pos] = record;
        self.write_pos = (self.write_pos + 1) % RAM_CAPACITY;
        if self.stored < RAM_CAPACITY {
            self.stored += 1;
        }
        self.total.fetch_add(1, Ordering::Relaxed);
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        persist_snapshot(self, seq);
    }

    pub fn recent(&self, out: &mut [LogRecord]) -> usize {
        let count = self.stored.min(out.len());
        if count == 0 {
            return 0;
        }
        let start = (self.write_pos + RAM_CAPACITY - count) % RAM_CAPACITY;
        for i in 0..count {
            out[i] = self.entries[(start + i) % RAM_CAPACITY];
        }
        count
    }

    pub fn load_from_flash(&mut self) {
        #[cfg(target_os = "none")]
        {
            if let Some(records) = read_flash_records() {
                for rec in records.iter().copied() {
                    self.entries[self.write_pos] = rec;
                    self.write_pos = (self.write_pos + 1) % RAM_CAPACITY;
                    if self.stored < RAM_CAPACITY {
                        self.stored += 1;
                    }
                    self.total.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    pub fn persist_sync(&mut self, record: LogRecord) {
        self.push(record);
    }
}

fn persist_snapshot(store: &LogStore, _seq: u32) {
    #[cfg(target_os = "none")]
    {
        let mut buf = [LogRecord {
            severity: Severity::Warn,
            source: Source::Main,
            module: [0; MODULE_LEN],
            uptime_secs: 0,
            text: [0; TEXT_LEN],
        }; RAM_CAPACITY];
        let n = store.recent(&mut buf);
        write_flash_records(&buf[..n]);
    }
    #[cfg(not(target_os = "none"))]
    {
        let _ = store;
    }
}

#[cfg(target_os = "none")]
fn flash_header_ptr() -> *mut u32 {
    FLASH_BASE as *mut u32
}

#[cfg(target_os = "none")]
fn flash_data_ptr() -> *mut u8 {
    (FLASH_BASE + 16) as *mut u8
}

#[cfg(target_os = "none")]
fn read_flash_records() -> Option<heapless::Vec<LogRecord, FLASH_CAPACITY>> {
    unsafe {
        let magic = core::ptr::read_volatile(flash_header_ptr());
        let version = core::ptr::read_volatile(flash_header_ptr().add(1));
        let count = core::ptr::read_volatile(flash_header_ptr().add(2)) as usize;
        let crc = core::ptr::read_volatile(flash_header_ptr().add(3));
        if magic != FLASH_MAGIC || version != FLASH_VERSION || count > FLASH_CAPACITY {
            return None;
        }
        let mut out = heapless::Vec::new();
        let base = flash_data_ptr();
        let mut computed = 0u32;
        for i in 0..count {
            let off = i * RECORD_BYTES;
            let mut raw = [0u8; RECORD_BYTES];
            for j in 0..RECORD_BYTES {
                raw[j] = core::ptr::read_volatile(base.add(off + j));
                computed = computed.wrapping_add(raw[j] as u32);
            }
            if let Some(rec) = decode_record(&raw) {
                let _ = out.push(rec);
            }
        }
        if computed != crc {
            return None;
        }
        Some(out)
    }
}

#[cfg(target_os = "none")]
fn write_flash_records(records: &[LogRecord]) {
    let count = records.len().min(FLASH_CAPACITY);
    let mut crc = 0u32;
    unsafe {
        core::ptr::write_volatile(flash_header_ptr(), FLASH_MAGIC);
        core::ptr::write_volatile(flash_header_ptr().add(1), FLASH_VERSION);
        core::ptr::write_volatile(flash_header_ptr().add(2), count as u32);
        let base = flash_data_ptr();
        for (i, rec) in records.iter().take(count).enumerate() {
            let raw = encode_record(*rec);
            let off = i * RECORD_BYTES;
            for j in 0..RECORD_BYTES {
                core::ptr::write_volatile(base.add(off + j), raw[j]);
                crc = crc.wrapping_add(raw[j] as u32);
            }
        }
        core::ptr::write_volatile(flash_header_ptr().add(3), crc);
    }
}

#[cfg(target_os = "none")]
fn encode_record(rec: LogRecord) -> [u8; RECORD_BYTES] {
    let mut raw = [0u8; RECORD_BYTES];
    raw[0] = rec.severity as u8;
    raw[1] = rec.source as u8;
    raw[2..2 + MODULE_LEN].copy_from_slice(&rec.module);
    let up = rec.uptime_secs.to_be_bytes();
    raw[10] = up[0];
    raw[11] = up[1];
    raw[12] = up[2];
    raw[13] = up[3];
    raw[14..14 + TEXT_LEN].copy_from_slice(&rec.text);
    let sum = raw[..14 + TEXT_LEN]
        .iter()
        .fold(0u32, |a, b| a.wrapping_add(*b as u32));
    let s = sum.to_be_bytes();
    raw[14 + TEXT_LEN] = s[0];
    raw[15 + TEXT_LEN] = s[1];
    raw[16 + TEXT_LEN] = s[2];
    raw[17 + TEXT_LEN] = s[3];
    raw
}

#[cfg(target_os = "none")]
fn decode_record(raw: &[u8; RECORD_BYTES]) -> Option<LogRecord> {
    let severity = Severity::from_u8(raw[0])?;
    let source = Source::from_u8(raw[1])?;
    let mut module = [0u8; MODULE_LEN];
    module.copy_from_slice(&raw[2..2 + MODULE_LEN]);
    let uptime_secs = u32::from_be_bytes([raw[10], raw[11], raw[12], raw[13]]);
    let mut text = [0u8; TEXT_LEN];
    text.copy_from_slice(&raw[14..14 + TEXT_LEN]);
    let sum = raw[..14 + TEXT_LEN]
        .iter()
        .fold(0u32, |a, b| a.wrapping_add(*b as u32));
    let stored = u32::from_be_bytes([
        raw[14 + TEXT_LEN],
        raw[15 + TEXT_LEN],
        raw[16 + TEXT_LEN],
        raw[17 + TEXT_LEN],
    ]);
    if sum != stored {
        return None;
    }
    Some(LogRecord {
        severity,
        source,
        module,
        uptime_secs,
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_overwrites_oldest() {
        let mut store = LogStore::new();
        for i in 0..(RAM_CAPACITY + 5) {
            store.push(LogRecord::new(
                Severity::Error,
                Source::Main,
                "Test",
                i as u32,
                "msg",
            ));
        }
        let mut out = [LogRecord::new(Severity::Warn, Source::Main, "", 0, ""); RAM_CAPACITY];
        let n = store.recent(&mut out);
        assert_eq!(n, RAM_CAPACITY);
        assert_eq!(out[0].uptime_secs, 5);
        assert_eq!(out[n - 1].uptime_secs, (RAM_CAPACITY + 4) as u32);
    }
}
