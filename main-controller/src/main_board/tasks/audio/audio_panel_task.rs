use embassy_futures::join::join;
use embassy_sync::mutex::Mutex;
use embassy_time::{with_timeout, Duration, Timer};

use crate::{
    app::audio_frames::AudioFrames,
    consts::ADC_BUFFER_SIZE,
    main_board::modules::audio_panel::{
        link_wanted, set_link_open, wait_link_wanted, AudioPanel,
    },
    runtime_stats::TaskId,
};
use common::PlatformMutex;
use druzhba_macros::instrumented;

/// How long RX/TX wait on the frame queues before rechecking whether the link
/// is still wanted.
const LINK_POLL_MS: u64 = 50;

/// Opens the codec SAI link while the radio runs and drops it otherwise, so
/// the unpowered codec rail is not back-fed in StandBy.
#[instrumented(TaskId::AudioPanelSai)]
#[embassy_executor::task]
pub async fn audio_panel_sai_task(
    mutex: &'static Mutex<PlatformMutex, AudioPanel>,
    tx_buf: &'static mut [u32; ADC_BUFFER_SIZE],
    rx_buf: &'static mut [u32; ADC_BUFFER_SIZE],
) {
    let Some(bus) = mutex.lock().await.take_bus() else {
        common::log_error!(mod: "ApSai", "panel SAI bus unavailable");
        return;
    };
    common::log_info!(mod: "ApSai", "SAI closed (codec rail off in standby)");

    loop {
        wait_link_wanted().await;

        let (mut sai_tx, mut sai_rx) = bus.open(tx_buf, rx_buf);
        if let Err(e) = sai_tx.write(&[0u32; 16]).await {
            common::log_error!(mod: "ApSai", "TX prime failed: {:?}", e);
            drop(sai_rx);
            drop(sai_tx);
            Timer::after_millis(50).await;
            continue;
        }
        if let Err(e) = sai_rx.start() {
            common::log_error!(mod: "ApSai", "RX start failed: {:?}", e);
            drop(sai_rx);
            drop(sai_tx);
            Timer::after_millis(50).await;
            continue;
        }
        set_link_open(true);
        common::log_info!(mod: "ApSai", "SAI open");

        let rx_loop = async {
            let frames = AudioFrames::adc_rx_sender();
            while link_wanted() {
                let Ok(mut slot) =
                    with_timeout(Duration::from_millis(LINK_POLL_MS), frames.send()).await
                else {
                    continue;
                };
                match sai_rx.read(&mut *slot).await {
                    Ok(()) => slot.send_done(),
                    Err(_) => {
                        common::log_error!(mod: "ApSai", "Failed to read audio panel SAI stream");
                        slot.fill(0);
                        slot.send_done();
                        Timer::after_millis(1).await;
                    }
                }
            }
        };
        // Frames arrive only while transmitting, so the wait is bounded.
        let tx_loop = async {
            let frames = AudioFrames::adc_tx_receiver();
            while link_wanted() {
                let Ok(slot) =
                    with_timeout(Duration::from_millis(LINK_POLL_MS), frames.receive()).await
                else {
                    continue;
                };
                match sai_tx.write(&*slot).await {
                    Ok(()) => slot.receive_done(),
                    Err(_) => {
                        common::log_error!(mod: "ApSai", "Failed to write audio panel SAI stream");
                        slot.receive_done();
                    }
                }
            }
        };
        join(rx_loop, tx_loop).await;

        set_link_open(false);
        // RX runs off TX's clocks, so it goes first.
        drop(sai_rx);
        drop(sai_tx);
        common::log_info!(mod: "ApSai", "SAI closed");
    }
}
