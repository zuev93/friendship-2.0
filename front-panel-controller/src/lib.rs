#![cfg_attr(not(test), no_std)]

#[cfg(feature = "target")]
pub mod boot_guard;
#[cfg(feature = "target")]
pub mod fw_update;
pub mod state;
pub mod ui;
