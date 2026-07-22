use embassy_executor::SendSpawner;
use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::sai::Sai;
use embassy_sync::mutex::Mutex;

use crate::{
    app::audio_frames::AudioFrames,
    app::events::AUDIO_BUFFER_HEADPHONES,
    front_panel::{
        events::FRONT_PANEL_AUDIO_SAI_GO,
        modules::audio::FrontPanelAudio,
    },
    runtime_stats::TaskId,
};
use common::PlatformMutex;
use druzhba_macros::instrumented;

type SaiTx = Sai<'static, stm_peripherals::SAI1, u16>;
type SaiRx = Sai<'static, stm_peripherals::SAI1, u16>;

#[embassy_executor::task]
pub async fn front_panel_audio_sai_bootstrap(
    mutex: &'static Mutex<PlatformMutex, FrontPanelAudio>,
    spawner: SendSpawner,
) {
    FRONT_PANEL_AUDIO_SAI_GO.wait().await;
    let (sai_tx, sai_rx) = {
        let mut audio = mutex.lock().await;
        audio.split_sai()
    };
    spawner.spawn(audio_panel_sai_mic_task(sai_rx).unwrap());
    spawner.spawn(audio_panel_sai_headphones_task(sai_tx).unwrap());
}

#[instrumented(TaskId::FrontPanelAudioMic)]
#[embassy_executor::task]
async fn audio_panel_sai_mic_task(sai_rx: &'static mut SaiRx) {
    let tx = AudioFrames::mic_sender();
    loop {
        let mut slot = tx.send().await;
        match sai_rx.read(&mut *slot).await {
            Ok(()) => slot.send_done(),
            Err(_) => {
                common::log_error!(mod: "Audio", "Failed to read front panel SAI stream");
                slot.fill(32768);
                slot.send_done();
            }
        }
    }
}

#[instrumented(TaskId::FrontPanelAudioHeadphones)]
#[embassy_executor::task]
async fn audio_panel_sai_headphones_task(sai_tx: &'static mut SaiTx) {
    loop {
        let buffer = AUDIO_BUFFER_HEADPHONES.receive().await;
        match sai_tx.write(&buffer).await {
            Ok(()) => {}
            Err(_) => {
                common::log_error!(mod: "Audio", "Failed to write front panel SAI stream");
            }
        }
    }
}
