#[cfg(target_os = "none")]
const SPIN_LIMIT: u32 = 250_000;

pub struct CacheMaint;

#[cfg(target_os = "none")]
impl CacheMaint {
    pub fn enable_icache() {
        Self::wait_icache_invalidate_complete("enable");
        embassy_stm32::pac::ICACHE.cr().modify(|w| w.set_en(true));
    }

    pub fn invalidate_icache() {
        let icache = embassy_stm32::pac::ICACHE;
        if !icache.cr().read().en() {
            return;
        }
        if !Self::spin_until(|| !icache.sr().read().busyf(), "icache busy") {
            return;
        }
        icache.fcr().write(|w| w.set_cbsyendf(true));
        icache.cr().modify(|w| w.set_cacheinv(true));
        if !Self::spin_until(|| icache.sr().read().bsyendf(), "icache bsyend") {
            return;
        }
        icache.fcr().write(|w| w.set_cbsyendf(true));
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
    }

    pub fn invalidate_dcache() {
        let dcache = embassy_stm32::pac::DCACHE1;
        if !dcache.cr().read().en() {
            return;
        }
        if !Self::spin_until(
            || {
                let sr = dcache.sr().read();
                !sr.busyf() && !sr.busycmdf()
            },
            "dcache busy",
        ) {
            return;
        }
        dcache.fcr().write(|w| {
            w.set_cbsyendf(true);
            w.set_ccmdendf(true);
        });
        dcache.cr().modify(|w| w.set_cacheinv(true));
        if !Self::spin_until(|| !dcache.sr().read().busyf(), "dcache busyf") {
            return;
        }
        dcache.fcr().write(|w| w.set_cbsyendf(true));
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
    }

    pub fn invalidate_after_flash() {
        Self::invalidate_icache();
        Self::invalidate_dcache();
    }

    fn wait_icache_invalidate_complete(ctx: &str) {
        let icache = embassy_stm32::pac::ICACHE;
        if icache.sr().read().busyf() {
            let _ = Self::spin_until(|| icache.sr().read().bsyendf(), ctx);
        }
        icache.fcr().write(|w| w.set_cbsyendf(true));
    }

    fn spin_until(mut ready: impl FnMut() -> bool, what: &str) -> bool {
        let mut spins = 0u32;
        while !ready() {
            spins = spins.wrapping_add(1);
            if spins > SPIN_LIMIT {
                crate::log_warn!(mod: "Cache", "timeout waiting {}", what);
                return false;
            }
        }
        true
    }
}

#[cfg(not(target_os = "none"))]
impl CacheMaint {
    pub fn enable_icache() {}
    pub fn invalidate_icache() {}
    pub fn invalidate_dcache() {}
    pub fn invalidate_after_flash() {}
}
