use crate::runtime_stats::TaskId;
use crate::tasks::fps_task::FrontCpu;
use embassy_executor::SendSpawner;
use embassy_time::Timer;

#[druzhba_macros::instrumented(TaskId::Monitor)]
#[embassy_executor::task]
pub async fn monitor_task() {
    loop {
        Timer::after_secs(5).await;
        let pct = FrontCpu::percent();
        if pct > 90 {
            druzhba_common::log_error!(mod: "Mon", "CPU load > 90%");
        }
        druzhba_common::log_info!(mod: "Mon", "front_cpu%: {}", pct);
    }
}

pub fn spawn_tasks(spawner: SendSpawner) {
    spawner.spawn(monitor_task().unwrap());
}
