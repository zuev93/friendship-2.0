use crate::hardware::HIGH_LOAD_CYCLES;
use core::sync::atomic::Ordering;
use embassy_executor::Spawner;
use embassy_time::Timer;

#[embassy_executor::task]
pub async fn monitor_task() {
    let mut last_time = embassy_time::Instant::now();
    loop {
        Timer::after_secs(1).await;
        let now = embassy_time::Instant::now();
        let elapsed_us = now.duration_since(last_time).as_micros();
        last_time = now;

        let cycles = HIGH_LOAD_CYCLES.swap(0, Ordering::Relaxed) as u64;
        // Load = (cycles * 100 * 1_000_000) / (250_000_000 * elapsed_us)
        // Load = (cycles * 40) / elapsed_us (simplified for 250MHz)
        let load_x100 = (cycles * 40) / elapsed_us;

        defmt::info!(
            "High Spawner Load: {}.{:02}% (period {}ms)",
            load_x100 / 100,
            load_x100 % 100,
            elapsed_us / 1000
        );
    }
}

pub fn spawn_tasks(spawner: Spawner) {
    spawner.spawn(monitor_task().unwrap());
}
