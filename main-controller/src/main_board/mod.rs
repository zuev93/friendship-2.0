pub mod events;
pub mod modules;
pub mod types;

#[cfg(target_os = "none")]
pub mod main_board;
#[cfg(target_os = "none")]
pub mod tasks;

#[cfg(target_os = "none")]
pub use main_board::MainBoard;
