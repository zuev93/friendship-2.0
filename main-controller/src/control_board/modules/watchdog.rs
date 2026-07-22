use core::sync::atomic::Ordering;

use embassy_executor::SendSpawner;
use embassy_stm32::peripherals::IWDG;
use embassy_stm32::wdg::IndependentWatchdog;
use embassy_stm32::Peri;
use embassy_time::Timer;

use crate::runtime_stats::{TaskId, HEARTBEATS, MONITORED_TASKS, UPTIME_SECS};
use druzhba_macros::instrumented;

const WATCHDOG_TIMEOUT_US: u32 = 4_000_000;
const CHECK_INTERVAL_SECS: u64 = 2;
const STARTUP_GRACE_SECS: u64 = 5;

#[derive(Debug, defmt::Format)]
pub enum WatchdogError {}

#[druzhba_macros::module(error = WatchdogError)]
pub struct Watchdog {
    wdg: IndependentWatchdog<'static, IWDG>,
}

impl Watchdog {
    pub fn new(iwdg: Peri<'static, IWDG>) -> Self {
        Self {
            wdg: IndependentWatchdog::new(iwdg, WATCHDOG_TIMEOUT_US),
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(self, spawner: SendSpawner) {
        spawner.spawn(watchdog_task(self).unwrap());
    }

    fn unleash(&mut self) {
        self.wdg.unleash();
    }

    fn pet(&mut self) {
        self.wdg.pet();
    }
}

#[cfg(target_os = "none")]
#[instrumented(TaskId::Watchdog)]
#[embassy_executor::task]
async fn watchdog_task(mut wdg: Watchdog) {
    wdg.unleash();

    let grace_end = embassy_time::Instant::now() + embassy_time::Duration::from_secs(STARTUP_GRACE_SECS);
    while embassy_time::Instant::now() < grace_end {
        wdg.pet();
        Timer::after_secs(1).await;
    }

    let mut snapshot = [0u32; MONITORED_TASKS.len()];
    for (i, &task) in MONITORED_TASKS.iter().enumerate() {
        snapshot[i] = HEARTBEATS[task as usize].load(Ordering::Relaxed);
    }

    loop {
        Timer::after_secs(CHECK_INTERVAL_SECS).await;

        let mut dead_task: Option<TaskId> = None;
        for (i, &task) in MONITORED_TASKS.iter().enumerate() {
            let current = HEARTBEATS[task as usize].load(Ordering::Relaxed);
            if current == snapshot[i] {
                dead_task = Some(task);
                break;
            }
            snapshot[i] = current;
        }

        match dead_task {
            None => wdg.pet(),
            Some(task) => {
                common::log_error!(mod: "Wdg", "task hung: {}", task as u32);
                let uptime = UPTIME_SECS.load(Ordering::Relaxed);
                crate::crash_info::write_watchdog(uptime);
            }
        }
    }
}
