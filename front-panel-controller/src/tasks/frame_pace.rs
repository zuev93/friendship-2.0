use embassy_time::{Duration, Instant, Timer};

pub const TARGET_FPS: u32 = 60;

pub struct FramePacer {
    next: Instant,
    period: Duration,
}

impl FramePacer {
    pub fn new() -> Self {
        Self::with_fps(TARGET_FPS)
    }

    pub fn with_fps(fps: u32) -> Self {
        Self {
            next: Instant::now(),
            period: Duration::from_micros(1_000_000 / fps as u64),
        }
    }

    pub fn meter() -> Self {
        Self::with_fps(TARGET_FPS)
    }

    pub fn main_screen() -> Self {
        Self::with_fps(TARGET_FPS)
    }

    pub async fn wait_frame_slot(&mut self) {
        let now = Instant::now();
        if now < self.next {
            Timer::at(self.next).await;
        } else {
            embassy_futures::yield_now().await;
        }
    }

    pub fn mark_frame_done(&mut self) {
        self.next = self.next + self.period;
        let now = Instant::now();
        if self.next < now {
            self.next = now;
        }
    }
}
