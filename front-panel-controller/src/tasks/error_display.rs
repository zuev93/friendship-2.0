use crate::runtime_stats::TaskId;
use druzhba_common::log::{LogRecord, Source, LOG_EVENTS};
use druzhba_common::protocol_types::{BsodEvent, LogEvent};
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, Either};

use crate::hardware::Displays;
use druzhba_front_panel_controller::state::error_log::ErrorLog;
use druzhba_front_panel_controller::state::input::FatalSignal;
use druzhba_front_panel_controller::state::output::{OutputEvent, OUTPUT_EVENTS};
use druzhba_front_panel_controller::ui::error_screen;

pub fn spawn_tasks(
    spawner: SendSpawner,
    displays: &'static Displays,
    fatal: &'static FatalSignal,
    error_log: &'static ErrorLog,
) {
    spawner.spawn(error_display_task(displays, fatal, error_log).unwrap());
}

#[druzhba_macros::instrumented(TaskId::ErrorDisplay)]
#[embassy_executor::task]
async fn error_display_task(
    displays: &'static Displays,
    fatal: &'static FatalSignal,
    error_log: &'static ErrorLog,
) {
    loop {
        match select(fatal.wait(), LOG_EVENTS.receive()).await {
            Either::First(error) => {
                displays
                    .paint_fatal_all(|fb| {
                        error_screen::render_fatal(fb, &error);
                    })
                    .await;
                loop {
                    displays.flush_all().await;
                }
            }
            Either::Second(record) => {
                handle_log_record(error_log, record).await;
            }
        }
    }
}

async fn handle_log_record(error_log: &'static ErrorLog, record: LogRecord) {
    error_log.push(record).await;

    if record.source == Source::Front {
        let _ = OUTPUT_EVENTS.try_send(OutputEvent::Log(LogEvent::from(record)));
        if record.severity == druzhba_common::log::Severity::Bsod {
            let _ = OUTPUT_EVENTS.try_send(OutputEvent::Bsod(BsodEvent {
                error: match record.text_str() {
                    "FrontPanelInitFailed" => {
                        druzhba_common::error::BsodError::FrontPanelInitFailed
                    }
                    "DisplayInitFailed" => druzhba_common::error::BsodError::DisplayInitFailed,
                    "MainBoardInitFailed" => druzhba_common::error::BsodError::MainBoardInitFailed,
                    "PowerInitFailed" => druzhba_common::error::BsodError::PowerInitFailed,
                    "Crash" => druzhba_common::error::BsodError::Crash,
                    _ => druzhba_common::error::BsodError::FrontPanelInitFailed,
                },
                module: record.module,
            }));
        }
    }
}
