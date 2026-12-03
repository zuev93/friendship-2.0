use druzhba_common::fw_image::{
    BootTrial, Crc32, ImageMeta, MetaState, TrialStep, IMAGE_META_LEN,
};
use embassy_stm32::pac;

use crate::fw_update;

pub struct BootGuard;

impl BootGuard {
    pub const META_OFFSET: u32 = fw_update::BANK_SIZE - fw_update::ERASE_SIZE;
    const ACTIVE_ABS: u32 = 0x0800_0000;
    const INACTIVE_ABS: u32 = Self::ACTIVE_ABS + fw_update::BANK_SIZE;
    const REASON_UNCONFIRMED: u32 = 1;
    const REASON_CORRUPT: u32 = 2;
    const REASON_NMI: u32 = 3;
    const ECC_SCOPE_BKPR: usize = 2;
    const ECC_HIT_BKPR: usize = 3;

    pub fn pre_init_step() {
        Self::write_ecc_state(0, 0);
        let trial = Self::read_trial();
        match BootTrial::on_boot(trial, fw_update::banks_swapped()) {
            TrialStep::NoTrial => {}
            TrialStep::Stale => Self::write_trial(BootTrial::cleared()),
            TrialStep::Continue(next) => Self::write_trial(next),
            TrialStep::Rollback => Self::rollback(Self::REASON_UNCONFIRMED),
        }
    }

    pub fn on_nmi() {
        if BootTrial::is_armed(Self::read_trial()) {
            Self::rollback(Self::REASON_NMI);
            fw_update::system_reset();
        }
        Self::enable_backup();
        if pac::TAMP.bkpr(Self::ECC_SCOPE_BKPR).read() != 0 && fw_update::ecc_detected() {
            fw_update::clear_ecc_detect();
            pac::TAMP.bkpr(Self::ECC_HIT_BKPR).write_value(1);
            return;
        }
        loop {
            cortex_m::asm::wfi();
        }
    }

    pub fn begin_ecc_scope() {
        fw_update::clear_ecc_detect();
        Self::write_ecc_state(1, 0);
    }

    pub fn end_ecc_scope() -> bool {
        Self::enable_backup();
        let hit = pac::TAMP.bkpr(Self::ECC_HIT_BKPR).read() != 0 || fw_update::ecc_detected();
        fw_update::clear_ecc_detect();
        Self::write_ecc_state(0, 0);
        hit
    }

    fn write_ecc_state(scope: u32, hit: u32) {
        Self::enable_backup();
        pac::TAMP.bkpr(Self::ECC_SCOPE_BKPR).write_value(scope);
        pac::TAMP.bkpr(Self::ECC_HIT_BKPR).write_value(hit);
    }

    pub fn run_at_boot() {
        druzhba_common::log_info!(
            mod: "Boot",
            "swap_bank={} trial_reg={}",
            fw_update::banks_swapped(),
            Self::read_trial()
        );
        Self::enable_backup();
        let reason = pac::TAMP.bkpr(1).read();
        if reason != 0 {
            pac::TAMP.bkpr(1).write_value(0);
            druzhba_common::log_error!(mod: "Boot", "rolled back to previous bank, reason={}", reason);
        }
        if !Self::active_image_ok() {
            druzhba_common::log_error!(mod: "Boot", "active image corrupt, rolling back");
            Self::rollback(Self::REASON_CORRUPT);
            druzhba_common::log_error!(mod: "Boot", "previous bank not usable, staying");
        }
    }

    pub fn confirm() {
        if BootTrial::is_armed(Self::read_trial()) {
            Self::write_trial(BootTrial::cleared());
            druzhba_common::log_info!(mod: "Boot", "image confirmed");
        }
    }

    pub fn arm_trial() {
        Self::write_trial(BootTrial::armed(!fw_update::banks_swapped()));
    }

    pub fn disarm_trial() {
        Self::write_trial(BootTrial::cleared());
    }

    pub fn read_inactive_meta() -> Option<ImageMeta> {
        match ImageMeta::classify(&Self::read_raw_meta(Self::INACTIVE_ABS)) {
            MetaState::Valid(meta) => Some(meta),
            _ => None,
        }
    }

    fn read_raw_meta(base: u32) -> [u8; IMAGE_META_LEN] {
        let mut raw = [0u8; IMAGE_META_LEN];
        Self::read(base + Self::META_OFFSET, &mut raw);
        raw
    }

    fn crc_matches(base: u32, meta: ImageMeta) -> bool {
        if meta.size > Self::META_OFFSET {
            return false;
        }
        // A double-ECC line in the image raises NMI on read; without a scope that
        // hangs the boot. Inside the scope on_nmi() records the hit and returns.
        Self::begin_ecc_scope();
        let mut crc = Crc32::new();
        let mut buf = [0u8; 256];
        let mut offset = 0u32;
        while offset < meta.size {
            let n = ((meta.size - offset) as usize).min(buf.len());
            Self::read(base + offset, &mut buf[..n]);
            crc.update(&buf[..n]);
            offset += n as u32;
        }
        let hit = Self::end_ecc_scope();
        !hit && crc.finish() == meta.crc
    }

    fn active_image_ok() -> bool {
        match ImageMeta::classify(&Self::read_raw_meta(Self::ACTIVE_ABS)) {
            MetaState::Valid(meta) => Self::crc_matches(Self::ACTIVE_ABS, meta),
            _ => true,
        }
    }

    fn target_ok() -> bool {
        match ImageMeta::classify(&Self::read_raw_meta(Self::INACTIVE_ABS)) {
            MetaState::Valid(meta) => Self::crc_matches(Self::INACTIVE_ABS, meta),
            MetaState::Blank => true,
            MetaState::Staging | MetaState::Invalid => false,
        }
    }

    fn rollback(reason: u32) {
        if Self::target_ok() && fw_update::perform_bank_swap().is_ok() {
            Self::enable_backup();
            pac::TAMP.bkpr(1).write_value(reason);
            Self::write_trial(BootTrial::cleared());
            fw_update::system_reset();
        }
        Self::write_trial(BootTrial::cleared());
    }

    fn read(addr: u32, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = unsafe { core::ptr::read_volatile((addr + i as u32) as *const u8) };
        }
    }

    fn read_trial() -> u32 {
        Self::enable_backup();
        pac::TAMP.bkpr(0).read()
    }

    fn write_trial(value: u32) {
        Self::enable_backup();
        pac::TAMP.bkpr(0).write_value(value);
    }

    fn enable_backup() {
        pac::RCC.apb3enr().modify(|w| w.set_rtcapben(true));
        pac::PWR.dbpcr().modify(|w| w.set_dbp(true));
    }
}
