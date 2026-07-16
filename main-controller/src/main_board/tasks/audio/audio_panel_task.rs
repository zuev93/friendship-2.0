use embassy_stm32::peripherals as stm_peripherals;
use embassy_stm32::sai::Sai;

use crate::{
    app::events::AUDIO_BUFFER_TX,
    consts::ADC_BUFFER_SIZE,
    main_board::events::AUDIO_RX_BUFFER,
};
use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;

type SaiTx = Sai<'static, stm_peripherals::SAI2, u32>;
type SaiRx = Sai<'static, stm_peripherals::SAI2, u32>;

pub fn create_sai_tasks(spawner: embassy_executor::SendSpawner, sai_tx: &'static mut SaiTx, sai_rx: &'static mut SaiRx) {
    spawner.spawn(audio_panel_sai_rx_task(sai_rx).unwrap());
    spawner.spawn(audio_panel_sai_tx_task(sai_tx).unwrap());
}

#[embassy_executor::task]
async fn audio_panel_sai_rx_task(sai_rx: &'static mut SaiRx) {
    let mut buffer = [0u32; ADC_BUFFER_SIZE];

    loop {
        loop {
            let result = sai_rx.read(&mut buffer).await;
            if let Err(_) = result {
                common::log_error!(mod: "Audio", "Failed to read audio panel SAI stream");
                continue;
            }
            AUDIO_RX_BUFFER.sender().send(buffer);
        }
    }
}

#[instrumented(TaskId::AudioPanelSaiTx)]
#[embassy_executor::task]
#[allow(dead_code)]
async fn audio_panel_sai_tx_task(sai_tx: &'static mut SaiTx) {
    let mut tx_rcv = AUDIO_BUFFER_TX.receiver().unwrap();
    loop {
        let buffer = tx_rcv.changed().await;
        let result = sai_tx.write(&buffer).await;
        if let Err(_) = result {
            common::log_error!(mod: "Audio", "Failed to write audio panel SAI stream");
            continue;
        }
    }
}
