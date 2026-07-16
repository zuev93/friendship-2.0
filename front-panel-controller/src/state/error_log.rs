use core::sync::atomic::{AtomicU32, Ordering};

use druzhba_common::log::{LogRecord, Severity, Source, MODULE_LEN, TEXT_LEN};
use druzhba_common::PlatformMutex;
use embassy_sync::mutex::Mutex;

const LOG_CAPACITY: usize = 16;

struct ErrorLogInner {
    entries: [LogRecord; LOG_CAPACITY],
    write_pos: usize,
    stored: usize,
}

pub struct ErrorLog {
    total: AtomicU32,
    inner: Mutex<PlatformMutex, ErrorLogInner>,
}

impl ErrorLog {
    pub const fn new() -> Self {
        const EMPTY: LogRecord = LogRecord {
            severity: Severity::Warn,
            source: Source::Front,
            module: [0; MODULE_LEN],
            uptime_secs: 0,
            text: [0; TEXT_LEN],
        };
        Self {
            total: AtomicU32::new(0),
            inner: Mutex::new(ErrorLogInner {
                entries: [EMPTY; LOG_CAPACITY],
                write_pos: 0,
                stored: 0,
            }),
        }
    }

    pub async fn push(&self, record: LogRecord) {
        self.total.fetch_add(1, Ordering::Relaxed);
        let mut inner = self.inner.lock().await;
        let pos = inner.write_pos;
        inner.entries[pos] = record;
        inner.write_pos = (inner.write_pos + 1) % LOG_CAPACITY;
        if inner.stored < LOG_CAPACITY {
            inner.stored += 1;
        }
    }

    pub fn total(&self) -> u32 {
        self.total.load(Ordering::Relaxed)
    }

    pub async fn recent(&self, out: &mut [LogRecord]) -> usize {
        let inner = self.inner.lock().await;
        let count = inner.stored.min(out.len());
        if count == 0 {
            return 0;
        }
        let start = (inner.write_pos + LOG_CAPACITY - count) % LOG_CAPACITY;
        for i in 0..count {
            out[i] = inner.entries[(start + i) % LOG_CAPACITY];
        }
        count
    }
}
