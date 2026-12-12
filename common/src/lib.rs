#![cfg_attr(not(test), no_std)]

#[cfg(target_os = "none")]
pub type PlatformMutex = embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;

#[cfg(not(target_os = "none"))]
pub type PlatformMutex = embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;

#[cfg(not(target_os = "none"))]
mod host_stubs {
    #[export_name = "_defmt_panic"]
    fn defmt_panic() -> ! {
        panic!("defmt panic")
    }

    #[export_name = "_defmt_acquire"]
    fn defmt_acquire() {}

    #[export_name = "_defmt_release"]
    fn defmt_release() {}

    #[export_name = "_defmt_write"]
    fn defmt_write(_bytes: &[u8]) {}

    #[export_name = "_defmt_flush"]
    fn defmt_flush() {}

    #[export_name = "_defmt_timestamp"]
    fn defmt_timestamp(_fmt: defmt::Formatter<'_>, _timestamp: u64) {}

    #[export_name = "__pender"]
    fn pender(_arg: *mut core::ffi::c_void) {}

    #[export_name = "_embassy_time_now"]
    fn embassy_time_now() -> u64 {
        0
    }

    #[export_name = "_embassy_time_schedule_wake"]
    fn embassy_time_schedule_wake(_at: u64, _ctx: *mut u8) {}

    #[export_name = "__DEFMT_MARKER_TRACE_START"]
    static DEFMT_MARKER_TRACE_START: u32 = 0;
    #[export_name = "__DEFMT_MARKER_TRACE_END"]
    static DEFMT_MARKER_TRACE_END: u32 = 0;
    #[export_name = "__DEFMT_MARKER_DEBUG_START"]
    static DEFMT_MARKER_DEBUG_START: u32 = 0;
    #[export_name = "__DEFMT_MARKER_DEBUG_END"]
    static DEFMT_MARKER_DEBUG_END: u32 = 0;
    #[export_name = "__DEFMT_MARKER_INFO_START"]
    static DEFMT_MARKER_INFO_START: u32 = 0;
    #[export_name = "__DEFMT_MARKER_INFO_END"]
    static DEFMT_MARKER_INFO_END: u32 = 0;
    #[export_name = "__DEFMT_MARKER_WARN_START"]
    static DEFMT_MARKER_WARN_START: u32 = 0;
    #[export_name = "__DEFMT_MARKER_WARN_END"]
    static DEFMT_MARKER_WARN_END: u32 = 0;
    #[export_name = "__DEFMT_MARKER_ERROR_START"]
    static DEFMT_MARKER_ERROR_START: u32 = 0;
    #[export_name = "__DEFMT_MARKER_ERROR_END"]
    static DEFMT_MARKER_ERROR_END: u32 = 0;
}

pub mod cache_maint;
pub mod drivers;
pub mod error;
pub mod fw_image;
pub mod link_recovery;
pub mod log;
pub mod module;
pub mod protocol_types;
pub mod spi_protocol;
