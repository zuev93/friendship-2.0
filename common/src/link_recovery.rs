#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StallDetector {
    limit: u8,
    ticks: u8,
}

impl StallDetector {
    pub const fn new(limit: u8) -> Self {
        Self { limit, ticks: 0 }
    }

    pub fn tick(&mut self, pending: bool) -> bool {
        if !pending {
            self.ticks = 0;
            return false;
        }
        self.ticks = self.ticks.saturating_add(1);
        self.ticks >= self.limit
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdleTimeout {
    limit_ms: u32,
    last_ms: u32,
}

impl IdleTimeout {
    pub const fn new(limit_ms: u32) -> Self {
        Self { limit_ms, last_ms: 0 }
    }

    pub fn touch(&mut self, now_ms: u32) {
        self.last_ms = now_ms;
    }

    pub fn expired(&self, now_ms: u32) -> bool {
        now_ms.wrapping_sub(self.last_ms) >= self.limit_ms
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitReply {
    Accepted,
    StillReady,
    Silent,
    Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitNext {
    Proceed,
    Resend,
    GiveUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommitRetry {
    sent: u8,
    max: u8,
}

impl CommitRetry {
    pub const fn new(max_sends: u8) -> Self {
        Self { sent: 1, max: max_sends }
    }

    pub fn decide(&mut self, reply: CommitReply) -> CommitNext {
        match reply {
            CommitReply::Accepted => CommitNext::Proceed,
            CommitReply::Rejected | CommitReply::Silent => CommitNext::GiveUp,
            CommitReply::StillReady => {
                if self.sent < self.max {
                    self.sent += 1;
                    CommitNext::Resend
                } else {
                    CommitNext::GiveUp
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stall_needs_consecutive_pending_ticks() {
        let mut d = StallDetector::new(3);
        assert!(!d.tick(true));
        assert!(!d.tick(true));
        assert!(!d.tick(false));
        assert!(!d.tick(true));
        assert!(!d.tick(true));
        assert!(d.tick(true));
        assert!(d.tick(true));
    }

    #[test]
    fn idle_timeout_expires_only_after_limit_without_touch() {
        let mut t = IdleTimeout::new(60_000);
        t.touch(1_000);
        assert!(!t.expired(60_999));
        t.touch(50_000);
        assert!(!t.expired(109_999));
        assert!(t.expired(110_000));
    }

    #[test]
    fn idle_timeout_survives_tick_wrap() {
        let mut t = IdleTimeout::new(60_000);
        t.touch(u32::MAX - 10_000);
        assert!(!t.expired(40_000));
        assert!(t.expired(50_000));
    }

    #[test]
    fn commit_resends_only_while_front_still_ready() {
        let mut r = CommitRetry::new(3);
        assert_eq!(r.decide(CommitReply::StillReady), CommitNext::Resend);
        assert_eq!(r.decide(CommitReply::StillReady), CommitNext::Resend);
        assert_eq!(r.decide(CommitReply::StillReady), CommitNext::GiveUp);
    }

    #[test]
    fn commit_accepted_proceeds_after_a_resend() {
        let mut r = CommitRetry::new(3);
        assert_eq!(r.decide(CommitReply::StillReady), CommitNext::Resend);
        assert_eq!(r.decide(CommitReply::Accepted), CommitNext::Proceed);
    }

    #[test]
    fn commit_never_resends_blind_or_after_rejection() {
        let mut r = CommitRetry::new(3);
        assert_eq!(r.decide(CommitReply::Silent), CommitNext::GiveUp);
        assert_eq!(r.decide(CommitReply::Rejected), CommitNext::GiveUp);
    }
}
