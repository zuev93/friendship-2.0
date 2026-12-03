use core::sync::atomic::Ordering;

use embassy_executor::SendSpawner;
use embassy_sync::mutex::Mutex;
use static_cell::StaticCell;

use common::log::{LogRecord, Severity, Source, LOG_EVENTS, LOG_NOTIFY};
use common::protocol_types::LogEvent;
use common::PlatformMutex;

use crate::front_panel::types::ControlBusType;
use crate::log_store::LogStore;
use crate::runtime_stats::{self, TaskId};
use druzhba_macros::instrumented;

static LOG_STORE: StaticCell<Mutex<PlatformMutex, LogStore>> = StaticCell::new();
static mut LOG_STORE_REF: Option<&'static Mutex<PlatformMutex, LogStore>> = None;

pub fn init_store() -> &'static Mutex<PlatformMutex, LogStore> {
    unsafe {
        if let Some(s) = LOG_STORE_REF {
            return s;
        }
        let store = LOG_STORE.init(Mutex::new(LogStore::new()));
        LOG_STORE_REF = Some(store);
        store
    }
}

pub async fn load_and_spawn(spawner: SendSpawner, control_bus: ControlBusType) {
    let store = init_store();
    {
        let mut s = store.lock().await;
        s.load_from_flash();
        let mut buf = [LogRecord::new(Severity::Warn, Source::Main, "", 0, ""); 32];
        let n = s.recent(&mut buf);
        drop(s);
        for rec in buf.iter().take(n) {
            if rec.source == Source::Main {
                let mut spi = crate::bus_lock!(control_bus);
                match spi.send(&LogEvent::from(*rec)).await {
                    Ok(resp) => {
                        crate::front_panel::tasks::spi_receiver::handle_response_packet(&resp)
                            .await;
                    }
                    Err(()) => {}
                }
            }
        }
    }
    spawner.spawn(log_task(store, control_bus).unwrap());
}

#[instrumented(TaskId::LogTask)]
#[embassy_executor::task]
async fn log_task(
    store: &'static Mutex<PlatformMutex, LogStore>,
    control_bus: ControlBusType,
) {
    loop {
        let mut record = LOG_EVENTS.receive().await;
        common::log::set_uptime_secs(runtime_stats::UPTIME_SECS.load(Ordering::Relaxed));
        if record.uptime_secs == 0 {
            record.uptime_secs = common::log::uptime_secs();
        }

        {
            let mut s = store.lock().await;
            s.push(record);
        }
        LOG_NOTIFY.signal(());

        if record.source == Source::Main {
            let mut spi = crate::bus_lock!(control_bus);
            match spi.send(&LogEvent::from(record)).await {
                Ok(resp) => {
                    crate::front_panel::tasks::spi_receiver::handle_response_packet(&resp).await;
                }
                Err(()) => {}
            }
        }
    }
}

pub async fn handle_incoming(record: LogRecord) {
    if record.source != Source::Front {
        return;
    }
    let store = init_store();
    let mut s = store.lock().await;
    s.push(record);
    LOG_NOTIFY.signal(());
}
