use core::sync::atomic::Ordering;
use cortex_m_rt::ExceptionFrame;

#[cortex_m_rt::exception]
unsafe fn HardFault(ef: &ExceptionFrame) -> ! {
    let pc = ef.pc();
    let lr = ef.lr();
    let cfsr = core::ptr::read_volatile(0xE000_ED28 as *const u32);
    let hfsr = core::ptr::read_volatile(0xE000_ED2C as *const u32);
    let mmfar = core::ptr::read_volatile(0xE000_ED34 as *const u32);
    let bfar = core::ptr::read_volatile(0xE000_ED38 as *const u32);
    let uptime = crate::runtime_stats::UPTIME_SECS.load(Ordering::Relaxed);

    crate::crash_info::write_fault(pc as u32, lr as u32, cfsr, hfsr, mmfar, bfar, uptime);
    defmt::error!(
        "HardFault pc={=u32:08x} lr={=u32:08x} cfsr={=u32:08x} hfsr={=u32:08x} mmfar={=u32:08x} bfar={=u32:08x}",
        pc as u32,
        lr as u32,
        cfsr,
        hfsr,
        mmfar,
        bfar
    );

    loop {
        cortex_m::asm::nop();
    }
}
