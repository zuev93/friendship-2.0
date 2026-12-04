use crate::hardware::CPU_MHZ;
use crate::app::events::CPU_PERCENT;
use crate::app::types::CpuPercent;
use crate::runtime_stats::{self, CpuEntry, CpuSnapshot};
use core::sync::atomic::Ordering;
use embassy_executor::SendSpawner;
use embassy_time::Timer;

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

        let pct = |cycles: u64| -> u16 {
            if wall_cycles > 0 {
                (cycles * 10000 / wall_cycles).min(u16::MAX as u64) as u16
            } else {
                0
            }
        };
        let mut snap = CpuSnapshot::empty();
        snap.valid = true;
        snap.window_ms = (elapsed_us / 1000) as u32;
        snap.uptime_s = runtime_stats::UPTIME_SECS.load(Ordering::Relaxed);
        snap.busy_pct = pct(busy);
        snap.poll_pct = pct(poll);
        snap.sched_pct = pct(busy.saturating_sub(poll));
        let mut top_cycles = 0u64;
        for (i, e) in sample.top.iter().take(snap.top.len()).enumerate() {
            top_cycles += e.cycles as u64;
            snap.top[i] = CpuEntry {
                task: e.task,
                pct: pct(e.cycles as u64),
                ms: e.cycles / CPU_MHZ / 1000,
            };
            snap.top_len = (i + 1) as u8;
        }
        let other = poll.saturating_sub(top_cycles);
        snap.other_pct = pct(other);
        snap.other_ms = (other / CPU_MHZ as u64 / 1000) as u32;
        runtime_stats::publish_cpu_snapshot(snap);
        CPU_PERCENT.sender().send(CpuPercent::new(
            ((snap.busy_pct as u32 + 50) / 100).min(100) as u8,
        ));

        common::log_info!(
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
                common::log_info!(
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
                common::log_info!(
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
