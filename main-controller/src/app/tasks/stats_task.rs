use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use core::sync::atomic::Ordering;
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
            if let Some(telemetry) = power_rx.try_changed() {
                common::log_info!(
                    mod: "Stats",
                    "3V3: {}mV {}mA {}mW",
                    telemetry.rail_3v3_voltage_mv,
                    telemetry.rail_3v3_current_ma,
                    telemetry.rail_3v3_power_mw
                );
            }
            common::log::set_uptime_secs(runtime_stats::UPTIME_SECS.load(Ordering::Relaxed));
        }
    }
}
