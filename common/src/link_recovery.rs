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
