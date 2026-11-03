#[cfg(target_os = "none")]
mod flash_ops;
mod protocol;
mod session;

pub use protocol::{
    data_payload, encode_response, parse_frame, Command, FrameError, Response, FRAME_SOF, MAX_CHUNK,
};
pub use session::{FwError, FwSession, FwStatus, FwTarget, BANK_SIZE, ERASE_SIZE, WRITE_SIZE};

#[cfg(target_os = "none")]
pub use flash_ops::{
    active_base, banks_swapped, erase_inactive_bank, inactive_base, inactive_looks_bootable,
    init_flash, invalidate_icache, log_boot_bank_state, note_staged, optcr_raw, optsr_cur_raw,
    perform_bank_swap, rollback_if_image_corrupt, write_image_meta, FlashTrace, SystemDfu,
    read_flash_words, staged_size, system_reset, test_inactive_write, verify_inactive,
    write_inactive_unit,
};
