use core::sync::atomic::{AtomicPtr, Ordering};

use common::protocol_types::{
    FwAbortCommand, FwBeginCommand, FwCommitCommand, FwDataCommand, FwStatusQuery,
    FwStatusResponse, FW_SPI_CHUNK_MAX,
};
use common::spi_protocol::PacketSerializable;
use common::PlatformMutex;
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Timer};

use crate::front_panel::modules::control_bus::ControlBus;
use crate::front_panel::types::ControlBusType;
use crate::fw_update::{FwError, BANK_SIZE};

static BUS_PTR: AtomicPtr<Mutex<PlatformMutex, ControlBus>> = AtomicPtr::new(core::ptr::null_mut());

pub fn register_bus(bus: ControlBusType) {
    BUS_PTR.store(
        bus as *const Mutex<PlatformMutex, ControlBus> as *mut Mutex<PlatformMutex, ControlBus>,
        Ordering::SeqCst,
    );
}

fn bus() -> Result<ControlBusType, FwError> {
    let p = BUS_PTR.load(Ordering::SeqCst);
    if p.is_null() {
        return Err(FwError::Busy);
    }
    Ok(unsafe { &*p })
}

pub async fn front_begin(size: u32, crc32: u32) -> Result<(), FwError> {
    if size == 0 || size > BANK_SIZE {
        return Err(FwError::BadSize);
    }
    let bus = bus()?;
    let mut spi = bus.lock().await;
    let _ = spi.send(&FwAbortCommand).await;
    Timer::after(Duration::from_millis(5)).await;

    let cmd = FwBeginCommand { size, crc32 };
    spi.send(&cmd).await.map_err(|_| FwError::Busy)?;

    poll_until_ok(
        &mut spi,
        |s| s.state == 5 || s.state == 1 || s.state == 2 || s.state == 4,
        3_000,
    )
    .await
}

pub async fn front_data(offset: u32, data: &[u8]) -> Result<(), FwError> {
    if data.len() > FW_SPI_CHUNK_MAX {
        return Err(FwError::BadSize);
    }
    let bus = bus()?;
    let mut spi = bus.lock().await;

    if offset == 0 {
        poll_until_ok(&mut spi, |s| s.state == 1 || s.state == 2 || s.state == 4, 25_000).await?;
    }

    let mut cmd = FwDataCommand {
        offset,
        len: data.len() as u8,
        data: [0u8; FW_SPI_CHUNK_MAX],
    };
    cmd.data[..data.len()].copy_from_slice(data);
    spi.send(&cmd).await.map_err(|_| FwError::Busy)?;
    poll_until_ok(
        &mut spi,
        |s| s.error != 0 || s.offset >= offset + data.len() as u32 || s.state == 2 || s.state == 4,
        5_000,
    )
    .await
}

pub async fn front_commit() -> Result<(), FwError> {
    let bus = bus()?;
    let mut spi = bus.lock().await;
    spi.send(&FwCommitCommand)
        .await
        .map_err(|_| FwError::Busy)?;
    match poll_until_ok(
        &mut spi,
        |s| s.state == 3 || s.state == 4 || s.state == 0 || s.state == 2,
        5_000,
    )
    .await
    {
        Ok(()) => Ok(()),
        Err(FwError::Busy) => {
            Timer::after(Duration::from_millis(500)).await;
            Ok(())
        }
        Err(e) => Err(e),
    }
}

pub async fn front_abort() -> Result<(), FwError> {
    let bus = bus()?;
    let mut spi = bus.lock().await;
    spi.send(&FwAbortCommand)
        .await
        .map_err(|_| FwError::Busy)?;
    Ok(())
}

async fn poll_until_ok(
    spi: &mut ControlBus,
    mut done: impl FnMut(&FwStatusResponse) -> bool,
    timeout_ms: u64,
) -> Result<(), FwError> {
    let steps = (timeout_ms / 10).max(1);
    for _ in 0..steps {
        if let Ok(pkt) = spi.send(&FwStatusQuery).await {
            if let Some(st) = FwStatusResponse::deserialize(&pkt) {
                if st.error != 0 {
                    return Err(map_front_error(st.error));
                }
                if done(&st) {
                    return Ok(());
                }
            }
        }
        if let Ok(pkt) = spi.receive_packet().await {
            if let Some(st) = FwStatusResponse::deserialize(&pkt) {
                if st.error != 0 {
                    return Err(map_front_error(st.error));
                }
                if done(&st) {
                    return Ok(());
                }
            }
        }
        Timer::after(Duration::from_millis(10)).await;
    }
    Err(FwError::Busy)
}

fn map_front_error(code: u8) -> FwError {
    match code {
        2 => FwError::BadSize,
        3 => FwError::BadState,
        4 => FwError::BadOffset,
        5 => FwError::FlashErase,
        6 => FwError::FlashWrite,
        7 => FwError::CrcMismatch,
        9 => FwError::Busy,
        _ => FwError::Busy,
    }
}
