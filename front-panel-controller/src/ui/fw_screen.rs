use core::fmt::Write;

use embedded_graphics::{
    mono_font::{ascii::FONT_6X10, MonoTextStyle},
    pixelcolor::Rgb565,
    prelude::*,
    text::{Alignment, Text},
};
use druzhba_common::protocol_types::FwUiCommand;
use heapless::String;

use crate::state::input::{FwUiError, FwUiPhase, FwUiState, FwUiTarget};
use crate::ui::{BLACK, BRIGHT_GREEN, DIM_WHITE, RED, WHITE, YELLOW};

pub struct FwScreen;

impl FwScreen {
    const CENTER_X: i32 = 120;

    pub fn percent(offset: u32, size: u32) -> u8 {
        if size == 0 {
            return 0;
        }
        if offset >= size {
            return 100;
        }
        (offset as u64 * 100 / size as u64) as u8
    }

    pub fn title(target: FwUiTarget) -> &'static str {
        match target {
            FwUiTarget::Main => "Flashing MAIN",
            FwUiTarget::Front => "Flashing FRONT",
        }
    }

    pub fn error_name(error: FwUiError) -> &'static str {
        match error {
            FwUiError::BadSize => "BadSize",
            FwUiError::BadState => "BadState",
            FwUiError::BadOffset => "BadOffset",
            FwUiError::FlashErase => "FlashErase",
            FwUiError::FlashWrite => "FlashWrite",
            FwUiError::CrcMismatch => "CrcMismatch",
            FwUiError::FlashEcc => "FlashEcc",
            FwUiError::Busy => "Busy",
            FwUiError::NotSupported => "NotSupported",
            FwUiError::Other => "Error",
        }
    }

    pub fn phase_name(phase: FwUiPhase) -> &'static str {
        match phase {
            FwUiPhase::Erase => "Erasing",
            FwUiPhase::Write => "Writing",
            FwUiPhase::Verify => "Verifying",
            FwUiPhase::StagedOk => "STAGED OK",
            FwUiPhase::Ok => "OK",
            FwUiPhase::Fail => "FAIL",
            FwUiPhase::Rebooting => "REBOOTING",
        }
    }

    pub fn status_line(state: &FwUiState) -> String<32> {
        let mut s = String::new();
        let result = match (state.phase, state.error) {
            (FwUiPhase::Fail, Some(e)) => write!(s, "FAIL {}", Self::error_name(e)),
            (phase, _) => write!(s, "{}", Self::phase_name(phase)),
        };
        if result.is_err() {
            s.clear();
        }
        s
    }

    pub fn progress_line(state: &FwUiState) -> String<32> {
        let mut s = String::new();
        if write!(s, "{}%", Self::percent(state.offset, state.size)).is_err() {
            s.clear();
        }
        s
    }

    pub fn offset_line(state: &FwUiState) -> String<32> {
        let mut s = String::new();
        if write!(s, "{} / {}", state.offset, state.size).is_err() {
            s.clear();
        }
        s
    }

    pub fn status_color(phase: FwUiPhase) -> Rgb565 {
        match phase {
            FwUiPhase::Ok | FwUiPhase::StagedOk => BRIGHT_GREEN,
            FwUiPhase::Fail => RED,
            FwUiPhase::Rebooting => YELLOW,
            FwUiPhase::Erase | FwUiPhase::Write | FwUiPhase::Verify => WHITE,
        }
    }

    pub fn render(target: &mut impl DrawTarget<Color = Rgb565>, state: &FwUiState) {
        if target.clear(BLACK).is_err() {
            return;
        }
        let white = MonoTextStyle::new(&FONT_6X10, WHITE);
        let dim = MonoTextStyle::new(&FONT_6X10, DIM_WHITE);
        let status = MonoTextStyle::new(&FONT_6X10, Self::status_color(state.phase));
        let center = |y: i32| Point::new(Self::CENTER_X, y);

        Self::draw(target, Self::title(state.target), center(25), white);
        match state.phase {
            FwUiPhase::Erase | FwUiPhase::Write | FwUiPhase::Verify => {
                Self::draw(target, Self::phase_name(state.phase), center(55), status);
                Self::draw(target, &Self::progress_line(state), center(75), white);
                Self::draw(target, &Self::offset_line(state), center(95), dim);
            }
            FwUiPhase::StagedOk | FwUiPhase::Ok | FwUiPhase::Fail | FwUiPhase::Rebooting => {
                Self::draw(target, &Self::status_line(state), center(70), status);
            }
        }
    }

    fn draw(
        target: &mut impl DrawTarget<Color = Rgb565>,
        text: &str,
        at: Point,
        style: MonoTextStyle<'_, Rgb565>,
    ) {
        Text::with_alignment(text, at, style, Alignment::Center)
            .draw(target)
            .ok();
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FwUiTracker {
    state: Option<FwUiState>,
    updated_ms: u64,
    cleared: bool,
}

impl FwUiTracker {
    pub const FAIL_HOLD_MS: u64 = 5_000;
    pub const STAGED_OK_HOLD_MS: u64 = 3_000;
    pub const OK_HOLD_MS: u64 = 3_000;
    pub const REBOOTING_MAX_MS: u64 = 15_000;
    pub const STALE_MS: u64 = 10_000;

    pub const fn new() -> Self {
        Self {
            state: None,
            updated_ms: 0,
            cleared: false,
        }
    }

    pub fn update(&mut self, value: Option<FwUiState>, now_ms: u64) {
        match value {
            Some(new) => {
                let unchanged = !self.cleared && self.state == Some(new);
                if unchanged && Self::is_terminal(new.phase) {
                    return;
                }
                self.state = Some(new);
                self.updated_ms = now_ms;
                self.cleared = false;
            }
            None => self.cleared = true,
        }
    }

    pub fn active(&self, now_ms: u64) -> Option<FwUiState> {
        let state = self.state?;
        if now_ms.saturating_sub(self.updated_ms) >= Self::limit_ms(state.phase) {
            return None;
        }
        if self.cleared && !Self::holds_after_clear(state.phase) {
            return None;
        }
        Some(state)
    }

    pub fn deadline_ms(&self, now_ms: u64) -> Option<u64> {
        let state = self.active(now_ms)?;
        Some(self.updated_ms.saturating_add(Self::limit_ms(state.phase)))
    }

    fn is_terminal(phase: FwUiPhase) -> bool {
        matches!(
            phase,
            FwUiPhase::StagedOk | FwUiPhase::Ok | FwUiPhase::Fail | FwUiPhase::Rebooting
        )
    }

    fn holds_after_clear(phase: FwUiPhase) -> bool {
        matches!(phase, FwUiPhase::StagedOk | FwUiPhase::Ok | FwUiPhase::Fail)
    }

    fn limit_ms(phase: FwUiPhase) -> u64 {
        match phase {
            FwUiPhase::Fail => Self::FAIL_HOLD_MS,
            FwUiPhase::StagedOk => Self::STAGED_OK_HOLD_MS,
            FwUiPhase::Ok => Self::OK_HOLD_MS,
            FwUiPhase::Rebooting => Self::REBOOTING_MAX_MS,
            FwUiPhase::Erase | FwUiPhase::Write | FwUiPhase::Verify => Self::STALE_MS,
        }
    }
}

pub struct FwUiMap;

impl FwUiMap {
    pub const STATE_IDLE: u8 = 0;
    pub const STATE_RECEIVING: u8 = 1;
    pub const STATE_READY: u8 = 2;
    pub const STATE_COMMITTING: u8 = 3;
    pub const STATE_ERROR: u8 = 4;
    pub const STATE_ERASING: u8 = 5;

    pub fn map(state: u8, error: u8, offset: u32, size: u32) -> Option<FwUiState> {
        let (phase, error) = match state {
            Self::STATE_ERASING => (FwUiPhase::Erase, None),
            Self::STATE_RECEIVING => (FwUiPhase::Write, None),
            Self::STATE_READY | Self::STATE_COMMITTING => (FwUiPhase::Verify, None),
            Self::STATE_ERROR => (FwUiPhase::Fail, Some(Self::map_error(FwUiTarget::Front, error))),
            _ => return None,
        };
        Some(FwUiState {
            target: FwUiTarget::Front,
            phase,
            offset,
            size,
            error,
        })
    }

    pub fn map_error(target: FwUiTarget, error: u8) -> FwUiError {
        match (target, error) {
            (FwUiTarget::Main, 8) => FwUiError::NotSupported,
            (FwUiTarget::Front, 8) => FwUiError::FlashEcc,
            (_, code) => Self::map_common_error(code),
        }
    }

    fn map_common_error(error: u8) -> FwUiError {
        match error {
            2 => FwUiError::BadSize,
            3 => FwUiError::BadState,
            4 => FwUiError::BadOffset,
            5 => FwUiError::FlashErase,
            6 => FwUiError::FlashWrite,
            7 => FwUiError::CrcMismatch,
            9 => FwUiError::Busy,
            _ => FwUiError::Other,
        }
    }

    pub fn from_command(cmd: &FwUiCommand) -> Option<FwUiState> {
        let phase = match cmd.phase {
            FwUiCommand::PHASE_ERASE => FwUiPhase::Erase,
            FwUiCommand::PHASE_WRITE => FwUiPhase::Write,
            FwUiCommand::PHASE_VERIFY => FwUiPhase::Verify,
            FwUiCommand::PHASE_STAGED_OK => FwUiPhase::StagedOk,
            FwUiCommand::PHASE_FAIL => FwUiPhase::Fail,
            FwUiCommand::PHASE_REBOOTING => FwUiPhase::Rebooting,
            _ => return None,
        };
        let target = if cmd.target == FwUiCommand::TARGET_MAIN {
            FwUiTarget::Main
        } else {
            FwUiTarget::Front
        };
        let error = if phase == FwUiPhase::Fail {
            Some(Self::map_error(target, cmd.error))
        } else {
            None
        };
        Some(FwUiState {
            target,
            phase,
            offset: cmd.offset,
            size: cmd.size,
            error,
        })
    }

    pub fn rebooting(size: u32) -> FwUiState {
        FwUiState {
            target: FwUiTarget::Front,
            phase: FwUiPhase::Rebooting,
            offset: size,
            size,
            error: None,
        }
    }

    pub fn should_publish(current: Option<Option<FwUiState>>, next: Option<FwUiState>) -> bool {
        match (current, next) {
            (Some(Some(c)), Some(n)) => {
                !(c.target == n.target
                    && c.phase == n.phase
                    && c.error == n.error
                    && c.size == n.size
                    && FwScreen::percent(c.offset, c.size) == FwScreen::percent(n.offset, n.size))
            }
            (None | Some(None), None) => false,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_states() {
        let m = |s| FwUiMap::map(s, 0, 10, 100).map(|v| v.phase);
        assert_eq!(m(FwUiMap::STATE_IDLE), None);
        assert_eq!(m(FwUiMap::STATE_ERASING), Some(FwUiPhase::Erase));
        assert_eq!(m(FwUiMap::STATE_RECEIVING), Some(FwUiPhase::Write));
        assert_eq!(m(FwUiMap::STATE_READY), Some(FwUiPhase::Verify));
        assert_eq!(m(FwUiMap::STATE_COMMITTING), Some(FwUiPhase::Verify));
        assert_eq!(m(FwUiMap::STATE_ERROR), Some(FwUiPhase::Fail));
        assert_eq!(m(200), None);
    }

    #[test]
    fn map_errors() {
        let expect = [
            (2, FwUiError::BadSize),
            (3, FwUiError::BadState),
            (4, FwUiError::BadOffset),
            (5, FwUiError::FlashErase),
            (6, FwUiError::FlashWrite),
            (7, FwUiError::CrcMismatch),
            (8, FwUiError::FlashEcc),
            (9, FwUiError::Busy),
            (0, FwUiError::Other),
        ];
        for (code, e) in expect {
            let v = FwUiMap::map(FwUiMap::STATE_ERROR, code, 0, 0).unwrap();
            assert_eq!(v.phase, FwUiPhase::Fail);
            assert_eq!(v.error, Some(e));
            assert_eq!(v.target, FwUiTarget::Front);
        }
        assert_eq!(FwUiMap::map(FwUiMap::STATE_RECEIVING, 7, 0, 1).unwrap().error, None);
    }

    #[test]
    fn command_maps_to_main_state() {
        let mut cmd = FwUiCommand {
            target: FwUiCommand::TARGET_MAIN,
            phase: FwUiCommand::PHASE_WRITE,
            offset: 5,
            size: 10,
            error: 7,
        };
        let v = FwUiMap::from_command(&cmd).unwrap();
        assert_eq!((v.target, v.phase, v.error), (FwUiTarget::Main, FwUiPhase::Write, None));
        cmd.phase = FwUiCommand::PHASE_FAIL;
        assert_eq!(FwUiMap::from_command(&cmd).unwrap().error, Some(FwUiError::CrcMismatch));
        cmd.phase = FwUiCommand::PHASE_CLEAR;
        assert_eq!(FwUiMap::from_command(&cmd), None);
    }

    #[test]
    fn error_tables_per_target() {
        let common = [
            (2, FwUiError::BadSize),
            (3, FwUiError::BadState),
            (4, FwUiError::BadOffset),
            (5, FwUiError::FlashErase),
            (6, FwUiError::FlashWrite),
            (7, FwUiError::CrcMismatch),
            (9, FwUiError::Busy),
            (0, FwUiError::Other),
            (1, FwUiError::Other),
        ];
        for target in [FwUiTarget::Main, FwUiTarget::Front] {
            for (code, e) in common {
                assert_eq!(FwUiMap::map_error(target, code), e);
            }
        }
        assert_eq!(FwUiMap::map_error(FwUiTarget::Main, 8), FwUiError::NotSupported);
        assert_eq!(FwUiMap::map_error(FwUiTarget::Front, 8), FwUiError::FlashEcc);
        assert_eq!(FwScreen::error_name(FwUiError::NotSupported), "NotSupported");
    }

    #[test]
    fn rebooting_is_full() {
        let v = FwUiMap::rebooting(500);
        assert_eq!((v.phase, v.offset, v.size), (FwUiPhase::Rebooting, 500, 500));
    }

    #[test]
    fn dedupe_decisions() {
        let w = |o| FwUiMap::map(FwUiMap::STATE_RECEIVING, 0, o, 1000);
        assert!(FwUiMap::should_publish(None, w(0)));
        assert!(!FwUiMap::should_publish(None, None));
        assert!(!FwUiMap::should_publish(Some(None), None));
        assert!(FwUiMap::should_publish(Some(None), w(0)));
        assert!(FwUiMap::should_publish(Some(w(0)), None));
        assert!(!FwUiMap::should_publish(Some(w(10)), w(19)));
        assert!(FwUiMap::should_publish(Some(w(10)), w(20)));
        let erase = FwUiMap::map(FwUiMap::STATE_ERASING, 0, 0, 1000);
        assert!(FwUiMap::should_publish(Some(w(0)), erase));
        let fail = FwUiMap::map(FwUiMap::STATE_ERROR, 5, 0, 1000);
        let fail2 = FwUiMap::map(FwUiMap::STATE_ERROR, 6, 0, 1000);
        assert!(!FwUiMap::should_publish(Some(fail), fail));
        assert!(FwUiMap::should_publish(Some(fail), fail2));
    }

    #[test]
    fn dedupe_degenerate_sizes() {
        let a = FwUiMap::map(FwUiMap::STATE_RECEIVING, 0, 5, 0);
        let b = FwUiMap::map(FwUiMap::STATE_RECEIVING, 0, 9, 0);
        assert!(!FwUiMap::should_publish(Some(a), b));
        let over = FwUiMap::map(FwUiMap::STATE_RECEIVING, 0, u32::MAX, 100);
        let full = FwUiMap::map(FwUiMap::STATE_RECEIVING, 0, 100, 100);
        assert!(!FwUiMap::should_publish(Some(over), full));
    }

    fn st(phase: FwUiPhase) -> FwUiState {
        FwUiState {
            target: FwUiTarget::Front,
            phase,
            offset: 10,
            size: 100,
            error: None,
        }
    }

    #[test]
    fn percent_edges() {
        assert_eq!(FwScreen::percent(0, 0), 0);
        assert_eq!(FwScreen::percent(5, 0), 0);
        assert_eq!(FwScreen::percent(0, 100), 0);
        assert_eq!(FwScreen::percent(42, 100), 42);
        assert_eq!(FwScreen::percent(100, 100), 100);
        assert_eq!(FwScreen::percent(200, 100), 100);
        assert_eq!(FwScreen::percent(u32::MAX - 1, u32::MAX), 99);
        assert_eq!(FwScreen::percent(u32::MAX, u32::MAX), 100);
    }

    #[test]
    fn lines_format() {
        let mut s = st(FwUiPhase::Fail);
        s.error = Some(FwUiError::BadOffset);
        assert_eq!(FwScreen::status_line(&s).as_str(), "FAIL BadOffset");
        s.phase = FwUiPhase::Write;
        s.offset = u32::MAX;
        s.size = u32::MAX;
        assert_eq!(FwScreen::progress_line(&s).as_str(), "100%");
        assert_eq!(FwScreen::offset_line(&s).as_str(), "4294967295 / 4294967295");
        assert_eq!(FwScreen::status_line(&st(FwUiPhase::Fail)).as_str(), "FAIL");
    }

    #[test]
    fn idle_is_inactive() {
        assert!(FwUiTracker::new().active(0).is_none());
    }

    #[test]
    fn progress_goes_stale() {
        let mut t = FwUiTracker::new();
        t.update(Some(st(FwUiPhase::Write)), 1000);
        assert!(t.active(10_999).is_some());
        assert!(t.active(11_000).is_none());
        t.update(Some(st(FwUiPhase::Write)), 10_000);
        assert!(t.active(19_999).is_some());
    }

    #[test]
    fn clear_ends_progress_but_holds_results() {
        let mut t = FwUiTracker::new();
        t.update(Some(st(FwUiPhase::Write)), 0);
        t.update(None, 100);
        assert!(t.active(100).is_none());

        t.update(Some(st(FwUiPhase::Fail)), 1000);
        t.update(None, 1100);
        assert!(t.active(5_999).is_some());
        assert!(t.active(6_000).is_none());

        t.update(Some(st(FwUiPhase::StagedOk)), 10_000);
        t.update(None, 10_100);
        assert!(t.active(12_999).is_some());
        assert!(t.active(13_000).is_none());
    }

    #[test]
    fn rebooting_until_clear_or_15s() {
        let mut t = FwUiTracker::new();
        t.update(Some(st(FwUiPhase::Rebooting)), 0);
        assert!(t.active(14_999).is_some());
        assert!(t.active(15_000).is_none());
        t.update(Some(st(FwUiPhase::Rebooting)), 20_000);
        t.update(None, 21_000);
        assert!(t.active(21_000).is_none());
    }

    #[test]
    fn repeated_terminal_update_does_not_extend_hold() {
        let mut t = FwUiTracker::new();
        t.update(Some(st(FwUiPhase::Fail)), 0);
        t.update(Some(st(FwUiPhase::Fail)), 4_000);
        assert!(t.active(5_000).is_none());
    }

    #[test]
    fn deadline_matches_expiry() {
        let mut t = FwUiTracker::new();
        assert_eq!(t.deadline_ms(0), None);
        t.update(Some(st(FwUiPhase::Fail)), 100);
        assert_eq!(t.deadline_ms(200), Some(5_100));
    }
}
