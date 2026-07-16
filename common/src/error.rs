#[derive(Debug, Clone, Copy, PartialEq, Eq, defmt::Format)]
pub enum BsodError {
    FrontPanelInitFailed,
    DisplayInitFailed,
    MainBoardInitFailed,
    PowerInitFailed,
    Crash,
}

pub use crate::log::BSOD;
