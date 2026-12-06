use core::panic::PanicInfo;
use core::sync::atomic::Ordering;

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    crate::control_board::modules::power_control::PowerControl::panic_power_off();
    let uptime = crate::runtime_stats::UPTIME_SECS.load(Ordering::Relaxed);

    if let Some(location) = info.location() {
        crate::crash_info::write_panic(location.file().as_bytes(), location.line(), uptime);
        defmt::error!(
            "PANIC {}:{}",
            location.file(),
            location.line()
        );
    } else {
        crate::crash_info::write_panic(b"<unknown>", 0, uptime);
        defmt::error!("PANIC <unknown>");
    }

    loop {
        cortex_m::asm::nop();
    }
}

#[export_name = "_defmt_panic"]
fn defmt_panic() -> ! {
    crate::control_board::modules::power_control::PowerControl::panic_power_off();
    defmt::error!("defmt panic");
    loop {
        cortex_m::asm::nop();
    }
}
