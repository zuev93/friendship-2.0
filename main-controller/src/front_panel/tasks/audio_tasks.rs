use embassy_executor::SendSpawner;
use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::sai::Sai;
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Timer};
use static_cell::StaticCell;

use crate::{
    app::audio_frames::AudioFrames,
    app::events::{FRONT_PANEL_PCM_OUT, MODE},
    app::pcm_i2s::{mono_to_stereo_sai16, stereo_left_to_mono_pcm},
    app::types::Mode,
    consts::AUDIO_BUFFER_SIZE,
    front_panel::{
        events::WM8940_CODEC_READY,
        modules::audio::{FrontPanelAudio, FP_SAI_STEREO_WORDS},
    },
    runtime_stats::TaskId,
};
use common::PlatformMutex;
use druzhba_macros::instrumented;

type SaiTx = Sai<'static, stm_peripherals::SAI1, u16>;
type SaiRx = Sai<'static, stm_peripherals::SAI1, u16>;

const CODEC_SETTLE_MS: u64 = 30;

static STEREO_TX: StaticCell<[u16; FP_SAI_STEREO_WORDS]> = StaticCell::new();
static STEREO_RX: StaticCell<[u16; FP_SAI_STEREO_WORDS]> = StaticCell::new();

#[embassy_executor::task]
pub async fn front_panel_audio_sai_bootstrap(
    mutex: &'static Mutex<PlatformMutex, FrontPanelAudio>,
    spawner: SendSpawner,
) {
    let mut mode_rx = MODE.receiver().unwrap();
    loop {
        if let Some(mode) = mode_rx.try_get() {
            if matches!(
                mode,
                Mode::WarmUp | Mode::Rx | Mode::Tx | Mode::CoolDown
            ) {
                break;
            }
        }
        let mode = mode_rx.changed().await;
        if matches!(
            mode,
            Mode::WarmUp | Mode::Rx | Mode::Tx | Mode::CoolDown
        ) {
            break;
        }
    }

    {
        let audio = mutex.lock().await;
        if audio.push_codec_config().await.is_err() {
            common::log_error!(mod: "FpAudio", "codec config send failed");
        }
    }

    loop {
        if WM8940_CODEC_READY.wait().await {
            break;
        }
    }
    Timer::after(Duration::from_millis(CODEC_SETTLE_MS)).await;

    let (sai_tx, sai_rx) = {
        let mut audio = mutex.lock().await;
        audio.split_sai()
    };

    let stereo_tx = STEREO_TX.init([0u16; FP_SAI_STEREO_WORDS]);
    let stereo_rx = STEREO_RX.init([0u16; FP_SAI_STEREO_WORDS]);
    let silence = [32768u16; AUDIO_BUFFER_SIZE];
    mono_to_stereo_sai16(&silence, stereo_tx);

    if let Err(e) = sai_tx.write(stereo_tx).await {
        common::log_error!(mod: "FpAudio", "TX prime failed: {:?}", e);
    }
    if let Err(e) = sai_rx.start() {
        common::log_error!(mod: "FpAudio", "RX start failed: {:?}", e);
    }

    spawner.spawn(front_panel_sai_rx_task(sai_rx, stereo_rx).unwrap());
    spawner.spawn(front_panel_sai_tx_task(sai_tx, stereo_tx).unwrap());
}

#[instrumented(TaskId::FrontPanelAudioRx)]
#[embassy_executor::task]
async fn front_panel_sai_rx_task(
    sai_rx: &'static mut SaiRx,
    stereo: &'static mut [u16; FP_SAI_STEREO_WORDS],
) {
    let tx = AudioFrames::mic_sender();
    let mut frames: u32 = 0;
    let mut peak_max: u16 = 0;
    loop {
        let mut slot = tx.send().await;
        match sai_rx.read(stereo).await {
            Ok(()) => {
                stereo_left_to_mono_pcm(stereo, &mut *slot);
                let mut peak = 0u16;
                for &s in slot.iter() {
                    peak = peak.max(s.abs_diff(32768));
                }
                if peak > peak_max {
                    peak_max = peak;
                }
                frames = frames.saturating_add(1);
                if frames >= 50 {
                    common::log_info!(
                        mod: "Mic",
                        "peak={} {}",
                        peak_max,
                        if peak_max > 0 { "signal" } else { "silence" }
                    );
                    frames = 0;
                    peak_max = 0;
                }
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
}

#[instrumented(TaskId::FrontPanelAudioTx)]
#[embassy_executor::task]
async fn front_panel_sai_tx_task(
    sai_tx: &'static mut SaiTx,
    stereo: &'static mut [u16; FP_SAI_STEREO_WORDS],
) {
    let silence = [32768u16; AUDIO_BUFFER_SIZE];
    mono_to_stereo_sai16(&silence, stereo);

    loop {
        match FRONT_PANEL_PCM_OUT.try_receive() {
            Ok(buffer) => {
                mono_to_stereo_sai16(&buffer, stereo);
                if let Err(e) = sai_tx.write(stereo).await {
                    common::log_error!(mod: "FpTx", "SAI write {:?}", e);
                    Timer::after(Duration::from_millis(1)).await;
                    continue;
                }
                break;
            }
            Err(_) => {
                mono_to_stereo_sai16(&silence, stereo);
                if let Err(e) = sai_tx.write(stereo).await {
                    common::log_error!(mod: "FpTx", "SAI silence {:?}", e);
                    Timer::after(Duration::from_millis(1)).await;
                    continue;
                }
            }
        }
    }

    loop {
        let buffer = FRONT_PANEL_PCM_OUT.receive().await;
        mono_to_stereo_sai16(&buffer, stereo);
        if let Err(e) = sai_tx.write(stereo).await {
            common::log_error!(mod: "FpTx", "SAI write {:?}", e);
            Timer::after(Duration::from_millis(1)).await;
        }
    }
}
