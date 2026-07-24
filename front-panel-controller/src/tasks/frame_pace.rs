use embassy_time::{Duration, Instant, Timer};

pub const TARGET_FPS: u32 = 60;
pub const FRAME_PERIOD: Duration = Duration::from_micros(1_000_000 / TARGET_FPS as u64);

pub struct FramePacer {
    next: Instant,
}

impl FramePacer {
    pub fn new() -> Self {
        Self {
            next: Instant::now(),
        }
    }

    pub async fn wait_frame_slot(&mut self) {
        let now = Instant::now();
        if now < self.next {
            Timer::at(self.next).await;
        }
    }

    pub fn mark_frame_done(&mut self) {
        let now = Instant::now();
        self.next = now + FRAME_PERIOD;
    }
}
