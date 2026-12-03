use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Timer};
use static_cell::StaticCell;

use crate::{
    app::audio_frames::AudioFrames,
    app::events::FRONT_PANEL_PCM_OUT,
    app::pcm_i2s::{mono_to_stereo_sai16, stereo_left_to_mono_pcm},
    consts::AUDIO_BUFFER_SIZE,
    front_panel::{
        events::WM8940_CODEC_READY,
        modules::audio::{FrontPanelAudio, FP_SAI_DMA_WORDS, FP_SAI_STEREO_WORDS},
    },
    runtime_stats::TaskId,
};
use common::PlatformMutex;
use druzhba_macros::instrumented;

const CODEC_SETTLE_MS: u64 = 30;

static STEREO_TX: StaticCell<[u16; FP_SAI_STEREO_WORDS]> = StaticCell::new();
static STEREO_RX: StaticCell<[u16; FP_SAI_STEREO_WORDS]> = StaticCell::new();

/// Opens the front SAI link when the mode needs audio and drops it when it no
/// longer does, the way the speaker I2S task does for the control board.
#[instrumented(TaskId::FrontPanelAudio)]
#[embassy_executor::task]
pub async fn front_panel_audio_sai_task(
    mutex: &'static Mutex<PlatformMutex, FrontPanelAudio>,
    tx_buf: &'static mut [u16; FP_SAI_DMA_WORDS],
    rx_buf: &'static mut [u16; FP_SAI_DMA_WORDS],
) {
    let Some(bus) = mutex.lock().await.take_bus() else {
        common::log_error!(mod: "FpAudio", "front SAI bus unavailable");
        return;
    };
    common::log_info!(mod: "FpAudio", "SAI closed (codec rail off in standby)");
    let stereo_tx = STEREO_TX.init([0u16; FP_SAI_STEREO_WORDS]);
    let stereo_rx = STEREO_RX.init([0u16; FP_SAI_STEREO_WORDS]);
    let silence = [32768u16; AUDIO_BUFFER_SIZE];

    loop {
        while !mutex.lock().await.stream_enabled() {
            Timer::after(Duration::from_millis(20)).await;
        }

        if mutex.lock().await.push_codec_config().await.is_err() {
            common::log_error!(mod: "FpAudio", "codec config send failed");
        }

        loop {
            if WM8940_CODEC_READY.wait().await {
                break;
            }
            if !mutex.lock().await.stream_enabled() {
                break;
            }
        }
        if !mutex.lock().await.stream_enabled() {
            continue;
        }

        Timer::after(Duration::from_millis(CODEC_SETTLE_MS)).await;
        if !mutex.lock().await.stream_enabled() {
            continue;
        }

        let (mut sai_tx, mut sai_rx) = bus.open(tx_buf, rx_buf);
        mono_to_stereo_sai16(&silence, stereo_tx);
        if let Err(e) = sai_tx.write(stereo_tx).await {
            common::log_error!(mod: "FpTx", "SAI start {:?}", e);
            Timer::after(Duration::from_millis(50)).await;
            continue;
        }
        if let Err(e) = sai_rx.start() {
            common::log_error!(mod: "FpRx", "SAI start {:?}", e);
            Timer::after(Duration::from_millis(50)).await;
            continue;
        }
        common::log_info!(mod: "FpAudio", "SAI open");

        let tx = AudioFrames::mic_sender();
        while mutex.lock().await.stream_enabled() {
            {
                let mut slot = tx.send().await;
                match sai_rx.read(stereo_rx).await {
                    Ok(()) => {
                        stereo_left_to_mono_pcm(stereo_rx, &mut *slot);
                        slot.send_done();
                    }
                    Err(e) => {
                        common::log_error!(mod: "FpRx", "SAI read {:?}", e);
                        slot.fill(32768);
                        slot.send_done();
                        Timer::after(Duration::from_millis(1)).await;
                    }
                }
            }

            match FRONT_PANEL_PCM_OUT.try_receive() {
                Ok(buffer) => mono_to_stereo_sai16(&buffer, stereo_tx),
                Err(_) => mono_to_stereo_sai16(&silence, stereo_tx),
            }
            if let Err(e) = sai_tx.write(stereo_tx).await {
                common::log_error!(mod: "FpTx", "SAI write {:?}", e);
                Timer::after(Duration::from_millis(1)).await;
            }
        }

        // RX runs off TX's clocks, so it goes first.
        drop(sai_rx);
        drop(sai_tx);
        common::log_info!(mod: "FpAudio", "SAI closed");
    }
}
