use common::protocol_types::FwUiCommand;
use embassy_time::{Duration, Instant};

use crate::front_panel::{
    events::FW_UI_QUEUE, tasks::spi_receiver::handle_response_packet, types::ControlBusType,
};

pub struct FwUiEmitter {
    size: u32,
    last_percent: u8,
    last_at: Option<Instant>,
}

impl FwUiEmitter {
    const DATA_INTERVAL: Duration = Duration::from_millis(200);

    pub const fn new() -> Self {
        Self {
            size: 0,
            last_percent: 0,
            last_at: None,
        }
    }

    pub fn begin(&mut self, size: u32) {
        self.size = size;
        self.last_percent = 0;
        self.last_at = None;
        self.emit(FwUiCommand::PHASE_ERASE, 0, 0);
    }

    pub fn data(&mut self, offset: u32) {
        let percent = if self.size == 0 {
            0
        } else {
            (offset as u64 * 100 / self.size as u64).min(100) as u8
        };
        let now = Instant::now();
        let due = match self.last_at {
            None => true,
            Some(at) => percent != self.last_percent || now - at >= Self::DATA_INTERVAL,
        };
        if due {
            self.last_percent = percent;
            self.last_at = Some(now);
            self.emit(FwUiCommand::PHASE_WRITE, offset, 0);
        }
    }

    pub fn verify(&mut self) {
        self.emit(FwUiCommand::PHASE_VERIFY, self.size, 0);
    }

    pub fn staged_ok(&mut self) {
        self.emit(FwUiCommand::PHASE_STAGED_OK, self.size, 0);
    }

    pub fn fail(&mut self, error: u8) {
        self.emit(FwUiCommand::PHASE_FAIL, 0, error);
    }

    pub fn clear(&mut self) {
        self.emit(FwUiCommand::PHASE_CLEAR, 0, 0);
    }

    pub fn rebooting(size: u32) {
        FwUiEmitter { size, last_percent: 0, last_at: None }.emit(
            FwUiCommand::PHASE_REBOOTING,
            size,
            0,
        );
    }

    fn emit(&self, phase: u8, offset: u32, error: u8) {
        FW_UI_QUEUE
            .try_send(FwUiCommand {
                target: FwUiCommand::TARGET_MAIN,
                phase,
                offset,
                size: self.size,
                error,
            })
            .ok();
    }
}

#[embassy_executor::task]
pub async fn fw_ui_sender_task(control_bus: ControlBusType) {
    loop {
        let cmd = FW_UI_QUEUE.receive().await;
        let response = {
            let mut spi = crate::bus_lock!(control_bus);
            spi.send(&cmd).await
        };
        if let Ok(response_packet) = response {
            handle_response_packet(&response_packet).await;
        }
    }
}
