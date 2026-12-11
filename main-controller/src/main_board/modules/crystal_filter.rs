use crate::app::events::{MODE, NB_LEVEL};
use crate::app::types::{Mode, NbLevel, WarmUpPhase};
use crate::i2c_map::I2cAddress;
use crate::main_board::types::I2cError;
use crate::main_board::types::{MainBoardI2C, MainBoardI2cMutex, RssiDbm};
#[cfg(target_os = "none")]
use crate::runtime_stats::TaskId;
use common::drivers::mcp4725::MCP4725;
use common::drivers::pca9536::{Pca9536Error, Pin, PCA9536};

const DAC_12BIT_MAX: u32 = 4095;

const VDD_MV: u32 = 3300;
const NB_DELTA_MIN_MV: u32 = 50;
const NB_DELTA_MAX_MV: u32 = 1750;
const NB_LEVEL_MAX: u32 = 1000;
const ADC_MAX_RAW: i32 = 1656;
const ADC_FS_MV: i32 = 4096;
const IO_NB_OK: Pin = Pin::IO0;
const IO_NB_ON: Pin = Pin::IO1;
const IO_CONFIG: u8 = 0b1101;

#[derive(Debug, defmt::Format)]
pub enum CrystalFilterError {
    InitIo(Pca9536Error<I2cError>),
    SetNbOn(Pca9536Error<I2cError>),
    ReadNbActivity(Pca9536Error<I2cError>),
    SetNbThresholdDac(I2cError),
}

#[druzhba_macros::module(error = CrystalFilterError)]
pub struct CrystalFilter {
    io: PCA9536<MainBoardI2C>,
    nb_dac: MCP4725<MainBoardI2C>,

    #[dep(MODE)]
    mode: Mode,

    #[dep(NB_LEVEL)]
    nb_level: NbLevel,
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
            nb_level: NbLevel::new(1000),
        }
    }

    pub async fn read_nb_activity(&self) -> Result<bool, CrystalFilterError> {
        self.io
            .read_pin(IO_NB_OK)
            .await
            .map_err(CrystalFilterError::ReadNbActivity)
    }

    async fn update(&mut self, _change: CrystalFilterDepChange) -> Result<(), CrystalFilterError> {
        if matches!(
            self.mode,
            Mode::StandBy
                | Mode::CoolDown
                | Mode::Booting
                | Mode::WarmUp(WarmUpPhase::PowerSettle)
        ) {
            return Ok(());
        }
        self.io
            .write_pin(IO_NB_ON, true)
            .await
            .map_err(CrystalFilterError::SetNbOn)?;
        self.update_nb_threshold().await
    }

    async fn update_nb_threshold(&mut self) -> Result<(), CrystalFilterError> {
        if self.mode == Mode::Tx
            || self.mode == Mode::StandBy
            || self.mode == Mode::CoolDown
        {
            self.nb_dac
                .set_raw(DAC_12BIT_MAX as u16)
                .await
                .map_err(CrystalFilterError::SetNbThresholdDac)?;
            return Ok(());
        }

        let rssi = crate::main_board::events::CURRENT_RSSI1
            .try_get()
            .unwrap_or(RssiDbm { dbm: -120 });
        let rssi_mv = Self::rssi_to_mv(rssi);
        let delta_mv = Self::nb_delta_mv(self.nb_level);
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
        self.io
            .write_pin(IO_NB_ON, true)
            .await
            .map_err(CrystalFilterError::SetNbOn)
    }

    fn rssi_to_mv(rssi: RssiDbm) -> u32 {
        let raw_estimate = ((rssi.dbm as i32 + 120) * ADC_MAX_RAW / 100).max(0);
        let mv = (raw_estimate * ADC_FS_MV / 2048).max(0);
        mv as u32
    }

    pub fn nb_delta_mv(nb_level: NbLevel) -> u32 {
        let level = nb_level.raw().max(0) as u32;
        NB_DELTA_MIN_MV + (level * (NB_DELTA_MAX_MV - NB_DELTA_MIN_MV) / NB_LEVEL_MAX)
    }

    pub fn level_for_delta_mv(mv: u32) -> NbLevel {
        let mv = mv.clamp(NB_DELTA_MIN_MV, NB_DELTA_MAX_MV);
        let span = NB_DELTA_MAX_MV - NB_DELTA_MIN_MV;
        let level = (mv - NB_DELTA_MIN_MV) * NB_LEVEL_MAX / span;
        NbLevel::new(level as i16)
    }
}

#[cfg(target_os = "none")]
mod firmware {
    use super::*;
    use crate::app::events::NB_ACTIVE;
    use common::PlatformMutex;
    use embassy_executor::SendSpawner;
    use embassy_sync::mutex::Mutex;

    impl CrystalFilter {
        pub(super) fn spawn_workers(
            mutex: &'static Mutex<PlatformMutex, CrystalFilter>,
            spawner: SendSpawner,
        ) {
            spawner.spawn(nb_activity_task(mutex).unwrap());
        }
    }

    #[druzhba_macros::instrumented(TaskId::NbActivity)]
    #[embassy_executor::task]
    async fn nb_activity_task(mutex: &'static Mutex<PlatformMutex, CrystalFilter>) {
        loop {
            let mode = {
                let m = mutex.lock().await;
                m.mode
            };
            if mode == Mode::Rx || mode == Mode::Tx {
                match mutex.lock().await.read_nb_activity().await {
                    Ok(active) => {
                        common::log_info!(mod: "Xtal", "NB activity read: {}", active);
                        NB_ACTIVE.sender().send(!active);
                    }
                    Err(_e) => {
                        common::log_error!(mod: "Xtal", "NB activity read error");
                    }
                }
                embassy_time::Timer::after_millis(100).await;
            } else {
                embassy_time::Timer::after_millis(500).await;
            }
        }
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;
    use crate::app::types::NbLevel;

    #[test]
    fn test_rssi_to_mv_min() {
        let rssi = RssiDbm { dbm: -120 };
        let mv = CrystalFilter::rssi_to_mv(rssi);
        assert_eq!(mv, 0);
    }

    #[test]
    fn test_rssi_to_mv_mid() {
        let rssi = RssiDbm { dbm: -70 };
        let mv = CrystalFilter::rssi_to_mv(rssi);
        assert_eq!(mv, 1656);
    }

    #[test]
    fn test_rssi_to_mv_max() {
        let rssi = RssiDbm { dbm: -20 };
        let mv = CrystalFilter::rssi_to_mv(rssi);
        let raw_estimate = ((-20 + 120) * ADC_MAX_RAW / 100).max(0);
        let expected_mv = (raw_estimate * ADC_FS_MV / 2048).max(0) as u32;
        assert_eq!(mv, expected_mv);
    }

    #[test]
    fn test_level_for_delta_mv_1v() {
        let level = CrystalFilter::level_for_delta_mv(1000);
        let delta = CrystalFilter::nb_delta_mv(level);
        assert!((delta as i32 - 1000).abs() <= 2);
    }

    #[test]
    fn test_nb_delta_mv_min() {
        let nb_level = NbLevel::new(0);
        let delta = CrystalFilter::nb_delta_mv(nb_level);
        assert_eq!(delta, NB_DELTA_MIN_MV);
    }

    #[test]
    fn test_nb_delta_mv_max() {
        let nb_level = NbLevel::new(NB_LEVEL_MAX as i16);
        let delta = CrystalFilter::nb_delta_mv(nb_level);
        assert_eq!(delta, NB_DELTA_MAX_MV);
    }

    #[test]
    fn test_nb_delta_mv_mid() {
        let nb_level = NbLevel::new(NB_LEVEL_MAX as i16 / 2);
        let delta = CrystalFilter::nb_delta_mv(nb_level);
        let expected = NB_DELTA_MIN_MV
            + ((NB_LEVEL_MAX / 2) * (NB_DELTA_MAX_MV - NB_DELTA_MIN_MV) / NB_LEVEL_MAX);
        assert_eq!(delta, expected);
    }

    #[test]
    fn test_nb_threshold_calculation() {
        let rssi = RssiDbm { dbm: -70 };
        let nb_level = NbLevel::new(500);

        let rssi_mv = CrystalFilter::rssi_to_mv(rssi);
        let delta_mv = CrystalFilter::nb_delta_mv(nb_level);
        let threshold_mv = rssi_mv + delta_mv;

        assert!(threshold_mv > rssi_mv);
        assert!(threshold_mv <= VDD_MV);
    }

    #[test]
    fn test_nb_threshold_disabled() {
        let dac_code = DAC_12BIT_MAX;
        assert_eq!(dac_code, 4095);
    }
}
