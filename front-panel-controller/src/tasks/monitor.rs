use crate::hardware::{BUSY_CYCLES, CPU_MHZ};
use core::sync::atomic::Ordering;
use druzhba_common::error::error;
use embassy_executor::SendSpawner;
use embassy_time::Timer;

#[embassy_executor::task]
pub async fn monitor_task() {
    let mut last_time = embassy_time::Instant::now();
    loop {
        Timer::after_secs(5).await;
        let now = embassy_time::Instant::now();
        let elapsed_us = now.duration_since(last_time).as_micros();
        last_time = now;

        let busy_cycles = BUSY_CYCLES.swap(0, Ordering::Relaxed) as u64;
        let total_cycles = (elapsed_us as u64) * CPU_MHZ as u64;
        let load_pct = if total_cycles > 0 {
            (busy_cycles * 10000) / total_cycles
        } else {
            0
        };

        if load_pct / 100 > 90 {
            error("CPU load is more than 90%").await;
        }

        defmt::info!(
            "CPU: {}.{:02}% (period {}ms, busy={}, total={})",
            load_pct / 100,
            load_pct % 100,
            elapsed_us / 1000,
            busy_cycles,
            total_cycles
        );
    }
}

pub fn spawn_tasks(spawner: SendSpawner) {
    spawner.spawn(monitor_task().unwrap());
}
