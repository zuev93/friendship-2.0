pub const WATERFALL_ROWS_PER_SEC: u32 = 15;

pub const WATERFALL_LINE_STALE_US: u64 = 300_000;

pub struct RowClockGrid;

impl RowClockGrid {
    pub fn period_micros(rows_per_sec: u32) -> u64 {
        1_000_000 / rows_per_sec as u64
    }

    pub fn take_due(next_us: &mut u64, now_us: u64, period_us: u64, max_rows: u16) -> u16 {
        let mut due = 0u16;
        while due < max_rows && *next_us <= now_us {
            *next_us = (*next_us).saturating_add(period_us);
            due += 1;
        }
        if *next_us < now_us {
            *next_us = now_us;
        }
        due
    }
}

pub struct RowContent;

impl RowContent {
    pub fn use_real(last_arrival_us: Option<u64>, now_us: u64, stale_after_us: u64) -> bool {
        match last_arrival_us {
            Some(arrived) => now_us.saturating_sub(arrived) <= stale_after_us,
            None => false,
        }
    }

    pub fn stale_clears_live(had_live: bool, use_real: bool) -> bool {
        had_live && !use_real
    }
}

#[cfg(test)]
mod tests {
    use super::{
        RowClockGrid, RowContent, WATERFALL_LINE_STALE_US, WATERFALL_ROWS_PER_SEC,
    };

    fn advance(rows_per_sec: u32, duration_us: u64, max_rows: u16) -> (u16, u64) {
        let period = RowClockGrid::period_micros(rows_per_sec);
        let mut next = 0u64;
        let due = RowClockGrid::take_due(&mut next, duration_us, period, max_rows);
        (due, next)
    }

    #[test]
    fn default_rate_is_fifteen() {
        assert_eq!(WATERFALL_ROWS_PER_SEC, 15);
        assert_eq!(RowClockGrid::period_micros(15), 66_666);
    }

    #[test]
    fn rows_due_at_twenty_per_sec() {
        let period = RowClockGrid::period_micros(20);
        assert_eq!(period, 50_000);
        let (due, next) = advance(20, 250_000, 90);
        assert_eq!(due, 6);
        assert_eq!(next, 300_000);
    }

    #[test]
    fn rows_due_at_sixty_per_sec() {
        let (due, next) = advance(60, 100_000, 90);
        assert_eq!(due, 7);
        assert_eq!(next, 7 * 16_666);
    }

    #[test]
    fn rows_due_at_one_twenty_per_sec() {
        let period = RowClockGrid::period_micros(120);
        assert_eq!(period, 8_333);
        let (due, next) = advance(120, 50_000, 90);
        assert_eq!(due, 7);
        assert_eq!(next, 7 * period);
    }

    #[test]
    fn no_drift_across_frames() {
        let period = RowClockGrid::period_micros(15);
        let mut next = 0u64;
        let mut total = 0u32;
        for frame in 0..15 {
            let now = frame * period;
            total += RowClockGrid::take_due(&mut next, now, period, 90) as u32;
        }
        assert_eq!(total, 15);
        assert_eq!(next, 15 * period);
    }

    #[test]
    fn caps_at_waterfall_height() {
        let period = RowClockGrid::period_micros(120);
        let mut next = 0u64;
        let now = 2_000_000u64;
        let due = RowClockGrid::take_due(&mut next, now, period, 90);
        assert_eq!(due, 90);
        assert_eq!(next, now);
    }

    #[test]
    fn zero_when_before_next() {
        let period = RowClockGrid::period_micros(15);
        let mut next = 50_000u64;
        let due = RowClockGrid::take_due(&mut next, 40_000, period, 90);
        assert_eq!(due, 0);
        assert_eq!(next, 50_000);
    }

    #[test]
    fn row_content_new_line_is_fresh() {
        let now = 1_000_000u64;
        assert!(RowContent::use_real(Some(now), now, WATERFALL_LINE_STALE_US));
    }

    #[test]
    fn row_content_fresh_repeat() {
        let arrived = 1_000_000u64;
        let now = arrived + WATERFALL_LINE_STALE_US;
        assert!(RowContent::use_real(Some(arrived), now, WATERFALL_LINE_STALE_US));
    }

    #[test]
    fn row_content_stale_is_no_data() {
        let arrived = 1_000_000u64;
        let now = arrived + WATERFALL_LINE_STALE_US + 1;
        assert!(!RowContent::use_real(Some(arrived), now, WATERFALL_LINE_STALE_US));
    }

    #[test]
    fn row_content_none_yet_is_no_data() {
        assert!(!RowContent::use_real(None, 1_000_000, WATERFALL_LINE_STALE_US));
    }

    #[test]
    fn row_content_stale_clears_live_once() {
        assert!(RowContent::stale_clears_live(true, false));
        assert!(!RowContent::stale_clears_live(false, false));
        assert!(!RowContent::stale_clears_live(true, true));
        assert!(!RowContent::stale_clears_live(false, true));
    }
}
