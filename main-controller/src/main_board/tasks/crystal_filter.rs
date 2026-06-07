use common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, select4, Either, Either4};
use embassy_sync::mutex::Mutex;
use static_cell::StaticCell;

use crate::{
    app::events::{MODE, NB_ACTIVE, NB_ENABLED, NB_LEVEL},
    app::types::Mode,
    main_board::{events::CURRENT_RSSI1, modules::crystal_filter::CrystalFilter},
    runtime_stats::TaskId,
};
use common::error::error_with_cause;
use druzhba_macros::instrumented;

pub fn spawn_tasks(spawner: SendSpawner, crystal_filter: CrystalFilter) {
    static CRYSTAL_FILTER: StaticCell<Mutex<PlatformMutex, CrystalFilter>> = StaticCell::new();
    let mutex = CRYSTAL_FILTER.init(Mutex::new(crystal_filter));
    spawner.spawn(crystal_filter_task(mutex).unwrap());
    spawner.spawn(nb_activity_task(mutex).unwrap());
}

#[instrumented(TaskId::CrystalFilter)]
#[embassy_executor::task]
async fn crystal_filter_task(mutex: &'static Mutex<PlatformMutex, CrystalFilter>) {
    let mut mode_rcv = MODE.receiver().unwrap();
    let mut nb_enabled_rcv = NB_ENABLED.receiver().unwrap();
    let mut nb_level_rcv = NB_LEVEL.receiver().unwrap();
    let mut rssi_rcv = CURRENT_RSSI1.receiver().unwrap();
    loop {
        match select4(
            mode_rcv.changed(),
            nb_enabled_rcv.changed(),
            nb_level_rcv.changed(),
            rssi_rcv.changed(),
        )
        .await
        {
            Either4::First(mode) => {
                if let Err(e) = mutex.lock().await.set_mode(mode).await {
                    error_with_cause(e.as_str(), e).await;
                }
            }
            Either4::Second(enabled) => {
                if let Err(e) = mutex.lock().await.set_nb_enabled(enabled).await {
                    error_with_cause(e.as_str(), e).await;
                }
            }
            Either4::Third(nb_level) => {
                if let Err(e) = mutex.lock().await.set_nb_level(nb_level).await {
                    error_with_cause(e.as_str(), e).await;
                }
            }
            Either4::Fourth(rssi) => {
                if let Err(e) = mutex.lock().await.set_rssi(rssi).await {
                    error_with_cause(e.as_str(), e).await;
                }
            }
        }
    }
}

#[instrumented(TaskId::NbActivity)]
#[embassy_executor::task]
async fn nb_activity_task(mutex: &'static Mutex<PlatformMutex, CrystalFilter>) {
    let mut mode_rcv = MODE.receiver().unwrap();
    let mut mode = Mode::StandBy;
    loop {
        if mode == Mode::Rx || mode == Mode::Tx {
            match select(mutex.lock().await.read_nb_activity(), mode_rcv.changed()).await {
                Either::First(Ok(active)) => {
                    NB_ACTIVE.sender().send(!active);
                }
                Either::First(Err(e)) => {
                    error_with_cause(e.as_str(), e).await;
                }
                Either::Second(new_mode) => {
                    mode = new_mode;
                }
            }
            embassy_time::Timer::after_millis(100).await;
        } else {
            mode = mode_rcv.changed().await;
        }
    }
}
