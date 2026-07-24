use crate::hardware::CPU_MHZ;
use crate::runtime_stats::{self, TaskId};
use embassy_executor::SendSpawner;
use embassy_time::Timer;

#[druzhba_macros::instrumented(TaskId::Monitor)]
#[embassy_executor::task]
pub async fn monitor_task() {
    let mut last_time = embassy_time::Instant::now();
    let _ = runtime_stats::take_top_tasks(5);
    loop {
        Timer::after_secs(5).await;
        let now = embassy_time::Instant::now();
        let elapsed_us = now.duration_since(last_time).as_micros();
        last_time = now;

        let sample = runtime_stats::take_top_tasks(5);
        let wall_cycles = (elapsed_us as u64) * CPU_MHZ as u64;
        let busy = sample.busy_cycles as u64;
        let poll = sample.poll_cycles as u64;
        let load_pct = if wall_cycles > 0 {
            (busy * 10000) / wall_cycles
        } else {
            0
        };
        let poll_pct = if wall_cycles > 0 {
            (poll * 10000) / wall_cycles
        } else {
            0
        };

        if load_pct / 100 > 90 {
            druzhba_common::log_error!(mod: "Mon", "CPU load > 90%");
        }

        druzhba_common::log_info!(
            mod: "Mon",
            "CPU: {}.{:02}% busy (poll {}.{:02}%, {}ms/{}ms)",
            load_pct / 100,
            load_pct % 100,
            poll_pct / 100,
            poll_pct % 100,
            sample.busy_cycles / CPU_MHZ / 1000,
            elapsed_us / 1000
        );

        if wall_cycles > 0 {
            for (rank, entry) in sample.top.iter().enumerate() {
                let pct = (entry.cycles as u64 * 10000) / wall_cycles;
                let ms = entry.cycles / CPU_MHZ / 1000;
                druzhba_common::log_info!(
                    mod: "Mon",
                    "  #{} {} {}.{:02}% ({}ms)",
                    rank + 1,
                    entry.task.name(),
                    pct / 100,
                    pct % 100,
                    ms
                );
            }
            if sample.other_cycles > 0 {
                let pct = (sample.other_cycles as u64 * 10000) / wall_cycles;
                let ms = sample.other_cycles / CPU_MHZ / 1000;
                druzhba_common::log_info!(
                    mod: "Mon",
                    "  other {}.{:02}% ({}ms)",
                    pct / 100,
                    pct % 100,
                    ms
                );
            }
        }
    }
}

pub fn spawn_tasks(spawner: SendSpawner) {
    spawner.spawn(monitor_task().unwrap());
}
