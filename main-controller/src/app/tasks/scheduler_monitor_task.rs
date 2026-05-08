use crate::runtime_stats::{TaskId, TASK_STATS, CPU_MHZ};
use core::sync::atomic::{AtomicU32, Ordering};
use embassy_executor::Spawner;
use embassy_time::Instant;

pub static TOTAL_CYCLES: AtomicU32 = AtomicU32::new(0);

#[embassy_executor::task]
pub async fn monitor_task() {
    let mut last_time = Instant::now();
    loop {
        let start = cortex_m::peripheral::DWT::cycle_count();
        embassy_time::Timer::after_secs(1).await;
        let end = cortex_m::peripheral::DWT::cycle_count();
        let now = Instant::now();

        let elapsed_us = now.duration_since(last_time).as_micros();
        last_time = now;

        let total_cycles = end.wrapping_sub(start) as u64;

        let busy_cycles: u64 = cortex_m::interrupt::free(|cs| {
            TASK_STATS
                .borrow(cs)
                .borrow()
                .iter()
                .map(|task| (task.last_us as u64) * CPU_MHZ as u64)
                .sum()
        });

        let idle_cycles = total_cycles.saturating_sub(busy_cycles);
        let total = busy_cycles + idle_cycles;

        let busy_pct = if total > 0 { (busy_cycles * 100) / total } else { 0 };
        let idle_pct = 100 - busy_pct;

        defmt::info!("CPU Load: {}.{:02}% (period {}ms, total={}, busy={}, idle={})",
            busy_pct / 100, busy_pct % 100, elapsed_us / 1000, total_cycles, busy_cycles, idle_cycles);
    }
}

pub fn spawn_tasks(spawner: Spawner) {
    spawner.spawn(monitor_task().unwrap());
}