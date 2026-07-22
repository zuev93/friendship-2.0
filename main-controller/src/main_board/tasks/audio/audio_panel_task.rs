use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::sai::Sai;
use embassy_sync::mutex::Mutex;

use crate::{
    app::audio_frames::AudioFrames,
    main_board::{
        events::AUDIO_PANEL_SAI_GO,
        modules::audio_panel::AudioPanel,
    },
    runtime_stats::TaskId,
};
use common::PlatformMutex;
use druzhba_macros::instrumented;

type SaiTx = Sai<'static, stm_peripherals::SAI2, u32>;
type SaiRx = Sai<'static, stm_peripherals::SAI2, u32>;

#[embassy_executor::task]
pub async fn audio_panel_sai_bootstrap(
    mutex: &'static Mutex<PlatformMutex, AudioPanel>,
    spawner: embassy_executor::SendSpawner,
) {
    AUDIO_PANEL_SAI_GO.wait().await;
    let (sai_tx, sai_rx) = {
        let mut panel = mutex.lock().await;
        panel.split_sai()
    };
    spawner.spawn(audio_panel_sai_rx_task(sai_rx).unwrap());
    spawner.spawn(audio_panel_sai_tx_task(sai_tx).unwrap());
}

#[instrumented(TaskId::AudioPanelSaiRx)]
#[embassy_executor::task]
async fn audio_panel_sai_rx_task(sai_rx: &'static mut SaiRx) {
    let tx = AudioFrames::adc_rx_sender();
    loop {
        let mut slot = tx.send().await;
        match sai_rx.read(&mut *slot).await {
            Ok(()) => slot.send_done(),
            Err(_) => {
                common::log_error!(mod: "Audio", "Failed to read audio panel SAI stream");
                slot.fill(0);
                slot.send_done();
                embassy_time::Timer::after_millis(1).await;
            }
        }
    }
}

#[instrumented(TaskId::AudioPanelSaiTx)]
#[embassy_executor::task]
async fn audio_panel_sai_tx_task(sai_tx: &'static mut SaiTx) {
    let rx = AudioFrames::adc_tx_receiver();
    loop {
        let slot = rx.receive().await;
        match sai_tx.write(&*slot).await {
            Ok(()) => slot.receive_done(),
            Err(_) => {
                common::log_error!(mod: "Audio", "Failed to write audio panel SAI stream");
                slot.receive_done();
            }
        }
    }
}
