use core::sync::atomic::{AtomicU8, Ordering};

use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use heapless::String;

use crate::error::BsodError;
use crate::PlatformMutex;

pub const MODULE_LEN: usize = 8;
pub const TEXT_LEN: usize = 40;
pub const DEFMT_TEXT_LEN: usize = 96;
pub const LOG_CHANNEL_CAP: usize = 16;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Warn = 1,
    Error = 2,
    Bsod = 3,
}

impl Severity {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Warn),
            2 => Some(Self::Error),
            3 => Some(Self::Bsod),
            _ => None,
        }
    }

    pub fn letter(self) -> u8 {
        match self {
            Self::Warn => b'W',
            Self::Error => b'E',
            Self::Bsod => b'B',
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Main = 0,
    Front = 1,
}

impl Source {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Main),
            1 => Some(Self::Front),
            _ => None,
        }
    }

    pub fn letter(self) -> u8 {
        match self {
            Self::Main => b'M',
            Self::Front => b'F',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogRecord {
    pub severity: Severity,
    pub source: Source,
    pub module: [u8; MODULE_LEN],
    pub uptime_secs: u32,
    pub text: [u8; TEXT_LEN],
}

impl LogRecord {
    pub fn new(
        severity: Severity,
        source: Source,
        module: &str,
        uptime_secs: u32,
        text: &str,
    ) -> Self {
        Self {
            severity,
            source,
            module: copy_fixed(module),
            uptime_secs,
            text: copy_fixed(text),
        }
    }

    pub fn module_str(&self) -> &str {
        cstr(&self.module)
    }

    pub fn text_str(&self) -> &str {
        cstr(&self.text)
    }

    pub fn format_line(&self, out: &mut String<64>) {
        out.clear();
        let _ = core::fmt::Write::write_char(out, self.source.letter() as char);
        let _ = core::fmt::Write::write_char(out, ' ');
        let _ = core::fmt::Write::write_str(out, self.module_str());
        let _ = core::fmt::Write::write_char(out, ' ');
        let _ = core::fmt::Write::write_fmt(out, format_args!("{}s: ", self.uptime_secs));
        let _ = core::fmt::Write::write_str(out, self.text_str());
    }
}

fn copy_fixed<const N: usize>(s: &str) -> [u8; N] {
    let mut buf = [0u8; N];
    let bytes = s.as_bytes();
    let n = bytes.len().min(N);
    buf[..n].copy_from_slice(&bytes[..n]);
    buf
}

fn cstr(buf: &[u8]) -> &str {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    core::str::from_utf8(&buf[..end]).unwrap_or("")
}

static SOURCE: AtomicU8 = AtomicU8::new(Source::Main as u8);
static UPTIME_SECS: AtomicU32Compat = AtomicU32Compat::new(0);

struct AtomicU32Compat(core::sync::atomic::AtomicU32);

impl AtomicU32Compat {
    const fn new(v: u32) -> Self {
        Self(core::sync::atomic::AtomicU32::new(v))
    }

    fn store(&self, v: u32) {
        self.0.store(v, Ordering::Relaxed);
    }

    fn load(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }
}

pub fn init_source(source: Source) {
    SOURCE.store(source as u8, Ordering::Relaxed);
}

pub fn current_source() -> Source {
    Source::from_u8(SOURCE.load(Ordering::Relaxed)).unwrap_or(Source::Main)
}

pub fn set_uptime_secs(secs: u32) {
    UPTIME_SECS.store(secs);
}

pub fn uptime_secs() -> u32 {
    UPTIME_SECS.load()
}

pub static LOG_EVENTS: Channel<PlatformMutex, LogRecord, LOG_CHANNEL_CAP> = Channel::new();
pub static BSOD: Signal<PlatformMutex, BsodError> = Signal::new();
pub static LOG_NOTIFY: Signal<PlatformMutex, ()> = Signal::new();
pub static ERROR_CHIME: Signal<PlatformMutex, ()> = Signal::new();

pub fn emit_record(record: LogRecord) {
    let _ = LOG_EVENTS.try_send(record);
    LOG_NOTIFY.signal(());
}

pub fn emit(severity: Severity, module: &str, text: &str) {
    let record = LogRecord::new(severity, current_source(), module, uptime_secs(), text);
    emit_record(record);
    if matches!(severity, Severity::Error | Severity::Bsod) {
        ERROR_CHIME.signal(());
    }
}

pub fn emit_bsod(module: &str, err: BsodError) {
    let text = match err {
        BsodError::FrontPanelInitFailed => "FrontPanelInitFailed",
        BsodError::DisplayInitFailed => "DisplayInitFailed",
        BsodError::MainBoardInitFailed => "MainBoardInitFailed",
        BsodError::PowerInitFailed => "PowerInitFailed",
        BsodError::Crash => "Crash",
    };
    let record = LogRecord::new(
        Severity::Bsod,
        current_source(),
        module,
        uptime_secs(),
        text,
    );
    emit_record(record);
    BSOD.signal(err);
    ERROR_CHIME.signal(());
}

pub fn truncate_fmt(args: core::fmt::Arguments<'_>) -> String<TEXT_LEN> {
    let mut s = String::<TEXT_LEN>::new();
    let _ = core::fmt::Write::write_fmt(&mut s, args);
    s
}

pub fn format_defmt(args: core::fmt::Arguments<'_>) -> String<DEFMT_TEXT_LEN> {
    let mut s = String::<DEFMT_TEXT_LEN>::new();
    let _ = core::fmt::Write::write_fmt(&mut s, args);
    s
}

#[macro_export]
macro_rules! log_debug {
    (mod: $module:expr, $fmt:literal) => {{
        ::defmt::debug!("[{=str}] {=str}", $module, $fmt);
    }};
    (mod: $module:expr, $fmt:literal, $($arg:expr),+ $(,)?) => {{
        let __t = $crate::log::format_defmt(::core::format_args!($fmt, $($arg),+));
        ::defmt::debug!("[{=str}] {=str}", $module, __t.as_str());
    }};
}

#[macro_export]
macro_rules! log_info {
    (mod: $module:expr, $fmt:literal) => {{
        ::defmt::info!("[{=str}] {=str}", $module, $fmt);
    }};
    (mod: $module:expr, $fmt:literal, $($arg:expr),+ $(,)?) => {{
        let __t = $crate::log::format_defmt(::core::format_args!($fmt, $($arg),+));
        ::defmt::info!("[{=str}] {=str}", $module, __t.as_str());
    }};
}

#[macro_export]
macro_rules! log_warn {
    (mod: $module:expr, $fmt:literal) => {{
        ::defmt::warn!("[{=str}] {=str}", $module, $fmt);
        $crate::log::emit($crate::log::Severity::Warn, $module, $fmt);
    }};
    (mod: $module:expr, $fmt:literal, $($arg:expr),+ $(,)?) => {{
        let __t = $crate::log::format_defmt(::core::format_args!($fmt, $($arg),+));
        ::defmt::warn!("[{=str}] {=str}", $module, __t.as_str());
        let text = $crate::log::truncate_fmt(::core::format_args!($fmt, $($arg),+));
        $crate::log::emit($crate::log::Severity::Warn, $module, text.as_str());
    }};
}

#[macro_export]
macro_rules! log_error {
    (mod: $module:expr, $fmt:literal) => {{
        ::defmt::error!("[{=str}] {=str}", $module, $fmt);
        $crate::log::emit($crate::log::Severity::Error, $module, $fmt);
    }};
    (mod: $module:expr, $fmt:literal, $($arg:expr),+ $(,)?) => {{
        let __t = $crate::log::format_defmt(::core::format_args!($fmt, $($arg),+));
        ::defmt::error!("[{=str}] {=str}", $module, __t.as_str());
        let text = $crate::log::truncate_fmt(::core::format_args!($fmt, $($arg),+));
        $crate::log::emit($crate::log::Severity::Error, $module, text.as_str());
    }};
}

#[macro_export]
macro_rules! log_bsod {
    (mod: $module:expr, $err:expr) => {{
        let __err = $err;
        ::defmt::error!("[{=str}] BSOD", $module);
        $crate::log::emit_bsod($module, __err);
    }};
}

pub use crate::{log_bsod as bsod, log_debug as debug, log_error as error, log_info as info, log_warn as warn};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_line_compact() {
        let rec = LogRecord::new(Severity::Error, Source::Main, "Mixer", 12, "CRC mismatch");
        let mut line = String::<64>::new();
        rec.format_line(&mut line);
        assert_eq!(line.as_str(), "M Mixer 12s: CRC mismatch");
    }

    #[test]
    fn truncate_module() {
        let rec = LogRecord::new(Severity::Warn, Source::Front, "VeryLongModuleName", 0, "x");
        assert_eq!(rec.module_str(), "VeryLong");
    }
}
