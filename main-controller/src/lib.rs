#![no_std]

#[cfg(not(target_os = "none"))]
mod mock_i2c;
#[cfg(not(target_os = "none"))]
pub use mock_i2c::{MockI2C, MockI2CError};

#[cfg(all(not(target_arch = "arm"), not(target_os = "none")))]
mod host_stubs {
    #[export_name = "_defmt_panic"]
    fn defmt_panic() -> ! {
        panic!("defmt panic")
    }

    #[export_name = "__pender"]
    fn pender(_arg: *mut core::ffi::c_void) {}

    #[export_name = "_embassy_time_now"]
    fn embassy_time_now() -> u64 {
        0
    }

    #[export_name = "_embassy_time_schedule_wake"]
    fn embassy_time_schedule_wake(_at: u64, _ctx: *mut u8) {}

    #[export_name = "_defmt_acquire"]
    fn defmt_acquire() {}

    #[export_name = "_defmt_release"]
    fn defmt_release() {}

    #[export_name = "_defmt_write"]
    fn defmt_write(_bytes: &[u8]) {}

    #[export_name = "_defmt_flush"]
    fn defmt_flush() {}

    #[export_name = "_defmt_timestamp"]
    fn defmt_timestamp() {}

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

pub mod consts;
pub mod i2c_map;


#[cfg(target_os = "none")]
#[path = "app/cordic_math.rs"]
pub mod cordic_math;

#[cfg(not(target_os = "none"))]
#[path = "cordic_math_soft.rs"]
pub mod cordic_math;

#[cfg(target_os = "none")]
#[path = "app/fmac_fir.rs"]
pub mod fmac_fir;

#[cfg(not(target_os = "none"))]
#[path = "fmac_fir_soft.rs"]
pub mod fmac_fir;

pub mod dsp;

pub mod app;
pub use app::mixer_module;
pub use app::tone_module;

#[cfg(target_os = "none")]
pub mod hardware;
#[cfg(target_os = "none")]
pub mod crash_info;
#[cfg(target_os = "none")]
pub mod recovering_i2c;
pub mod front_panel;
#[cfg(target_os = "none")]
mod fault_handler;
#[cfg(target_os = "none")]
mod panic_handler;
#[cfg(target_os = "none")]
pub mod mpu;
#[cfg(target_os = "none")]
pub mod log_task;

pub mod log_store;
pub mod fw_update;
pub mod control_board;
pub mod peripherals;
pub mod main_board;
pub mod runtime_stats;
pub mod static_zst;
