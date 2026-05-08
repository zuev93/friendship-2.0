use core::sync::atomic::Ordering;
use cortex_m_rt::ExceptionFrame;

#[cortex_m_rt::exception]
unsafe fn HardFault(ef: &ExceptionFrame) -> ! {
    // Note: crash_info writing is disabled because BKPSRAM is not enabled
    // at this point (enabled later in hardware::init_subsystem).
    // Writing to it causes another BusFault -> infinite HardFault loop.
    let _pc = ef.pc();
    let _lr = ef.lr();
    let _cfsr = core::ptr::read_volatile(0xE000_ED28 as *const u32);
    let _hfsr = core::ptr::read_volatile(0xE000_ED2C as *const u32);
    let _mmfar = core::ptr::read_volatile(0xE000_ED34 as *const u32);
    let _bfar = core::ptr::read_volatile(0xE000_ED38 as *const u32);
    let _uptime = crate::runtime_stats::UPTIME_SECS.load(Ordering::Relaxed);

    cortex_m::peripheral::SCB::sys_reset();
}
