pub mod modules;
pub mod types;

#[cfg(target_os = "none")]
pub mod peripherals;

#[cfg(target_os = "none")]
pub use peripherals::Peripherals;
