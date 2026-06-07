use crate::app::events::{MODE, NB_ACTIVE, NB_ENABLED, NB_LEVEL};
use crate::app::types::{Mode, NbLevel};
use crate::i2c_map::I2cAddress;
use crate::main_board::events::{CRYSTAL_FILTER_READY, CURRENT_RSSI1};
use crate::main_board::types::{MainBoardI2C, MainBoardI2cMutex, RssiDbm};
use crate::runtime_stats::TaskId;
use common::drivers::mcp4725::MCP4725;
use common::drivers::pca9536::{Pca9536Error, Pin, PCA9536};
use common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, Either};
use embassy_stm32::i2c::Error as I2cError;
use embassy_sync::mutex::Mutex;

use common::module::{Module, Spawnable};
use static_cell::StaticCell;

const DAC_12BIT_MAX: u32 = 4095;

const IO_NB_OK: Pin = Pin::IO0;
const IO_NB_ON: Pin = Pin::IO1;

const IO_CONFIG: u8 = 0b0001;

const VDD_MV: u32 = 3300;
const NB_DELTA_MIN_MV: u32 = 50;
const NB_DELTA_MAX_MV: u32 = 1500;
const NB_LEVEL_MAX: u32 = 1000;
const ADC_MAX_RAW: i32 = 1656;
const ADC_FS_MV: i32 = 4096;

#[derive(Debug, defmt::Format)]
pub enum CrystalFilterError {
    InitIo(Pca9536Error<I2cError>),
    SetNbOn(Pca9536Error<I2cError>),
    ReadNbActivity(Pca9536Error<I2cError>),
    SetNbThresholdDac(I2cError),
}

impl CrystalFilterError {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::InitIo(_) => "Crystal filter IO init failed",
            Self::SetNbOn(_) => "Crystal filter set NB_ON failed",
            Self::ReadNbActivity(_) => "Crystal filter read NB activity failed",
            Self::SetNbThresholdDac(_) => "Crystal filter set NB threshold DAC failed",
        }
    }
}

#[druzhba_macros::module(
    task_id = TaskId::CrystalFilter,
    error = CrystalFilterError,
    skip_spawnable
)]
pub struct CrystalFilter {
    io: PCA9536<MainBoardI2C>,
    nb_dac: MCP4725<MainBoardI2C>,

    #[dep(MODE)]
    mode: Mode,

    #[dep(NB_ENABLED)]
    nb_enabled: bool,

    #[dep(NB_LEVEL)]
    nb_level: NbLevel,

    #[dep(CURRENT_RSSI1)]
    last_rssi: RssiDbm,
}

impl Spawnable for CrystalFilter {
    fn spawn_tasks(self, spawner: SendSpawner) {
        static MODULE: StaticCell<Mutex<PlatformMutex, CrystalFilter>> = StaticCell::new();
        let mutex = MODULE.init(Mutex::new(self));
        Self::spawn_primary_task(mutex, spawner);
        spawner.spawn(nb_activity_task(mutex).unwrap());
    }
}

impl CrystalFilter {
    pub fn new(
        i2c: MainBoardI2cMutex,
        pca9536_addr: I2cAddress,
        nb_mcp4725_addr: I2cAddress,
    ) -> Self {
        let io = PCA9536::new(pca9536_addr.into(), i2c);
        let nb_dac = MCP4725::new(nb_mcp4725_addr.into(), i2c);
        Self {
            io,
            nb_dac,
            mode: Mode::StandBy,
            nb_enabled: false,
            nb_level: NbLevel::new(0),
            last_rssi: RssiDbm { dbm: -120 },
        }
    }

    pub async fn read_nb_activity(&self) -> Result<bool, CrystalFilterError> {
        self.io
            .read_pin(IO_NB_OK)
            .await
            .map_err(CrystalFilterError::ReadNbActivity)
    }

    async fn update(&mut self) -> Result<(), CrystalFilterError> {
        if self.mode == Mode::WarmUp {
            self.init().await?;
        }
        if self.mode == Mode::StandBy || self.mode == Mode::Booting {
            return Ok(());
        }
        let nb_on = self.nb_enabled && self.mode == Mode::Rx;
        self.io
            .write_pin(IO_NB_ON, nb_on)
            .await
            .map_err(CrystalFilterError::SetNbOn)?;
        self.update_nb_threshold().await
    }

    async fn update_nb_threshold(&mut self) -> Result<(), CrystalFilterError> {
        if !self.nb_enabled || self.mode == Mode::Tx || self.mode == Mode::StandBy {
            self.nb_dac
                .set_raw(DAC_12BIT_MAX as u16)
                .await
                .map_err(CrystalFilterError::SetNbThresholdDac)?;
            return Ok(());
        }

        let rssi_mv = rssi_to_mv(self.last_rssi);
        let delta_mv = nb_delta_mv(self.nb_level);
        let threshold_mv = rssi_mv + delta_mv;
        let dac_code = (threshold_mv * DAC_12BIT_MAX / VDD_MV).min(DAC_12BIT_MAX);

        self.nb_dac
            .set_raw(dac_code as u16)
            .await
            .map_err(CrystalFilterError::SetNbThresholdDac)?;

        Ok(())
    }

    async fn init(&mut self) -> Result<(), CrystalFilterError> {
        self.io
            .init(IO_CONFIG)
            .await
            .map_err(CrystalFilterError::InitIo)?;
        CRYSTAL_FILTER_READY.signal(());
        Ok(())
    }
}

#[druzhba_macros::instrumented(TaskId::NbActivity)]
#[embassy_executor::task]
async fn nb_activity_task(mutex: &'static Mutex<PlatformMutex, CrystalFilter>) {
    loop {
        let mode = mutex.lock().await.mode;
        if mode == Mode::Rx || mode == Mode::Tx {
            match mutex.lock().await.read_nb_activity().await {
                Ok(active) => {
                    NB_ACTIVE.sender().send(!active);
                }
                Err(e) => {
                    defmt::error!("NB activity read error: {}", e);
                }
            }
        }
        embassy_time::Timer::after_millis(100).await;
    }
}

fn rssi_to_mv(rssi: RssiDbm) -> u32 {
    let raw_estimate = ((rssi.dbm as i32 + 120) * ADC_MAX_RAW / 100).max(0);
    let mv = (raw_estimate * ADC_FS_MV / 2048).max(0);
    mv as u32
}

fn nb_delta_mv(nb_level: NbLevel) -> u32 {
    let level = nb_level.raw().max(0) as u32;
    NB_DELTA_MIN_MV + (level * (NB_DELTA_MAX_MV - NB_DELTA_MIN_MV) / NB_LEVEL_MAX)
}
