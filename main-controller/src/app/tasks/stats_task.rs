use crate::runtime_stats::TaskId;
use core::sync::atomic::Ordering;
use druzhba_macros::instrumented;
use embassy_time::Timer;

use crate::app::events::RAM_STATS;
use crate::control_board::events::POWER_TELEMETRY;
use crate::runtime_stats;

#[instrumented(TaskId::StatsTask)]
#[embassy_executor::task]
pub async fn stats_task() {
    let mut power_rx = POWER_TELEMETRY.receiver().unwrap();
    let mut tick_count = 0u32;
    loop {
        Timer::after_secs(1).await;
        RAM_STATS.sender().send(runtime_stats::ram_stats());
        runtime_stats::UPTIME_SECS.fetch_add(1, Ordering::Relaxed);

        tick_count += 1;
        if tick_count % 5 == 0 {
            common::log::set_uptime_secs(runtime_stats::UPTIME_SECS.load(Ordering::Relaxed));
        }
    }
}
