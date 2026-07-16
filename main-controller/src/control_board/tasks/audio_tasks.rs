
use embassy_executor::SendSpawner;
use static_cell::StaticCell;

use crate::{
    app::events::{AUDIO_BUFFER_SPEAKERS, MODE},
    consts::AUDIO_BUFFER_SIZE,
    control_board::modules::audio::Audio,
    runtime_stats::TaskId,
};
use druzhba_macros::instrumented;

static AUDIO_PANEL: StaticCell<Audio> = StaticCell::new();

pub async fn create_tasks(spawner: SendSpawner, audio: Audio) {
    let audio_panel = AUDIO_PANEL.init(audio);
    spawner.spawn(audio_panel_i2s_speakers_task(audio_panel).unwrap());
    spawner.spawn(control_task(audio_panel).unwrap());
}

#[instrumented(TaskId::AudioI2sSpeakers)]
#[embassy_executor::task]
async fn audio_panel_i2s_speakers_task(audio: &'static Audio) {
    let mut spk_rcv = AUDIO_BUFFER_SPEAKERS.receiver().unwrap();
    loop {
        let buffer = match embassy_time::with_timeout(
            embassy_time::Duration::from_millis(15),
            spk_rcv.changed(),
        )
        .await
        {
            Ok(_) => spk_rcv.get().await,
            Err(_) => [0u16; AUDIO_BUFFER_SIZE],
        };
        if let Err(_e) = audio.write(&buffer).await {
            common::log_error!(mod: "Audio", "speakers write failed");
        }
    }
}

#[instrumented(TaskId::ControlBoardAudioControl)]
#[embassy_executor::task]
async fn control_task(audio: &'static Audio) {
    let mut mode_rcv = MODE.receiver().unwrap();
    loop {
        let mode = mode_rcv.changed().await;
        if let Err(_e) = audio.set_mode(mode).await {
            common::log_error!(mod: "Audio", "set_mode failed");
        }
    }
}
