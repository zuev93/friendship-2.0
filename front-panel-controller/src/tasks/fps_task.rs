use crate::hardware::CPU_MHZ;
use crate::runtime_stats::{self, TaskId};
use core::sync::atomic::{AtomicU8, Ordering};
use embassy_executor::SendSpawner;
use embassy_time::{Instant, Timer};

use druzhba_front_panel_controller::state::fps::FPS_COUNTER;
use druzhba_front_panel_controller::state::frame_timing::FrameTiming;
use druzhba_front_panel_controller::state::output::{FrontStatsEvent, OutputEvent, OUTPUT_EVENTS};

static FRONT_CPU_PERCENT: AtomicU8 = AtomicU8::new(0);

pub struct FrontCpu;

impl FrontCpu {
    pub fn percent() -> u8 {
        FRONT_CPU_PERCENT.load(Ordering::Relaxed)
    }
}

pub fn spawn_tasks(spawner: SendSpawner) {
    spawner.spawn(fps_task().unwrap());
}

#[druzhba_macros::instrumented(TaskId::Fps)]
#[embassy_executor::task]
async fn fps_task() {
    let _ = runtime_stats::take_top_tasks(5);
    let mut last = Instant::now();
    loop {
        Timer::after_secs(1).await;
        let now = Instant::now();
        let elapsed_us = now.duration_since(last).as_micros();
        last = now;

        let fps = [
            FPS_COUNTER[0].swap(0, Ordering::Relaxed) as u16,
            FPS_COUNTER[1].swap(0, Ordering::Relaxed) as u16,
            FPS_COUNTER[2].swap(0, Ordering::Relaxed) as u16,
        ];

        let sample = runtime_stats::take_top_tasks(5);
        let wall_cycles = (elapsed_us as u64) * CPU_MHZ as u64;
        let busy = sample.busy_cycles as u64;
        let poll = sample.poll_cycles as u64;
        let _ = sample.other_cycles;
        let _ = poll;
        for entry in sample.top.iter() {
            let _ = entry.task.name();
            let _ = entry.cycles;
        }
        let front_cpu_percent = if wall_cycles > 0 {
            ((busy * 100) / wall_cycles).min(100) as u8
        } else {
            0
        };
        FRONT_CPU_PERCENT.store(front_cpu_percent, Ordering::Relaxed);

        let screens = FrameTiming::take_window();

        OUTPUT_EVENTS
            .send(OutputEvent::FrontStats(FrontStatsEvent {
                fps,
                front_cpu_percent,
                screens,
            }))
            .await;
    }
}
