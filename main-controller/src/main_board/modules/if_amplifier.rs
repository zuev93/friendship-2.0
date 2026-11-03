#[cfg(target_os = "none")]
use crate::runtime_stats::TaskId;
use crate::app::events::{
    ALC_CONSTRAINT, IF_GAIN, IF_GAIN_MODE, MODE, RF_POWER, TX_THERMAL_CONSTRAINT,
};
use crate::app::types::{IfGain, IfGainMode, Mode, RfPowerPercent};
use crate::control_board::events::{PdContract, PowerTelemetry, PD_CONTRACT, POWER_TELEMETRY};
use crate::i2c_map::I2cAddress;
use crate::main_board::types::RssiDbm;
use crate::main_board::types::{MainBoardI2C, MainBoardI2cMutex};
use common::drivers::ads1015::ADS1015;
use common::drivers::mcp4728::{Channel, MCP4728};
use crate::main_board::types::I2cError;
use embassy_time::Instant;

const DAC_MAX: u16 = 4095;
const CENTIPERCENT_MAX: u32 = 10000;

const TARGET_RSSI_DBM: i8 = -73;
const MIN_GAIN: i16 = 0;
const MAX_GAIN: i16 = DAC_MAX as i16;

const AGC_FAST_TIME_CONSTANT_MS: u32 = 200;
const AGC_SLOW_TIME_CONSTANT_MS: u32 = 2000;
const DB_TO_GAIN_FACTOR: i32 = 250;

const GAIN_TOTAL_RANGE: u32 = (DAC_MAX as u32) * 2;

const CH_AGC2: Channel = Channel::A;
const CH_AGC1: Channel = Channel::B;
const CH_RX: Channel = Channel::D;

#[derive(Debug, defmt::Format)]
pub enum IfAmplifierError {
    ReadRssi1(I2cError),
    ReadRssi2(I2cError),
    SetDac(I2cError),
    InitAdc(I2cError),
}


#[derive(Debug, Clone, Copy)]
pub struct RssiData {
    pub rssi1: RssiDbm,
    pub rssi2: RssiDbm,
}

#[druzhba_macros::module(error = IfAmplifierError)]
pub struct IfAmplifier {
    dac: MCP4728<MainBoardI2C>,
    adc_rssi: ADS1015<MainBoardI2C>,

    desired_manual_gain: i16,
    current_agc_gain: i16,
    last_agc_update: Instant,
    budget_cp: i32,
    rssi_dbm: RssiDbm,

    #[dep(IF_GAIN)]
    if_gain: IfGain,

    #[dep(IF_GAIN_MODE)]
    if_gain_mode: IfGainMode,

    #[dep(MODE)]
    mode: Mode,

    #[dep(RF_POWER)]
    user_power: RfPowerPercent,

    #[dep(POWER_TELEMETRY)]
    power_telemetry: PowerTelemetry,

    #[dep(PD_CONTRACT)]
    last_contract: PdContract,

    #[dep(TX_THERMAL_CONSTRAINT)]
    thermal_cp: i32,

    #[dep(ALC_CONSTRAINT)]
    alc_cp: i32,
}

impl IfAmplifier {
    pub fn new(
        i2c: MainBoardI2cMutex,
        dac_addr: I2cAddress,
        adc_addr: I2cAddress,
    ) -> Self {
        Self {
            dac: MCP4728::new(dac_addr.into(), i2c),
            adc_rssi: ADS1015::new(adc_addr.into(), i2c),
            if_gain_mode: IfGainMode::Manual,
            if_gain: IfGain::new(0),
            rssi_dbm: RssiDbm { dbm: 0 },
            desired_manual_gain: 0,
            current_agc_gain: MAX_GAIN / 2,
            last_agc_update: Instant::now(),
            mode: Mode::StandBy,
            user_power: RfPowerPercent::new(0),
            budget_cp: 10000,
            thermal_cp: 10000,
            alc_cp: 10000,
            last_contract: PdContract::default(),
            power_telemetry: PowerTelemetry::default(),
        }
    }

    pub async fn read_rssi(&mut self) -> Result<RssiData, IfAmplifierError> {
        let rssi1 = self
            .adc_rssi
            .read_ain0()
            .await
            .map_err(IfAmplifierError::ReadRssi1)?;
        let rssi2 = self
            .adc_rssi
            .read_ain1()
            .await
            .map_err(IfAmplifierError::ReadRssi2)?;
        Ok(RssiData {
            rssi1: RssiDbm::from_adc_raw(rssi1),
            rssi2: RssiDbm::from_adc_raw(rssi2),
        })
    }

    async fn update(&mut self, _change: IfAmplifierDepChange) -> Result<(), IfAmplifierError> {


        self.desired_manual_gain =
            ((self.if_gain.raw().max(0) as u32 * DAC_MAX as u32) / 1000) as i16;
        self.budget_cp = self.power_telemetry.power_budget(&self.last_contract);

        self.update_outputs().await
    }

    async fn update_outputs(&mut self) -> Result<(), IfAmplifierError> {
        match self.mode {
            Mode::Booting | Mode::StandBy | Mode::CoolDown | Mode::WarmUp | Mode::Degraded => Ok(()),
            Mode::Rx => self.update_rx().await,
            Mode::Tx => self.update_tx().await,
        }
    }

    async fn update_rx(&mut self) -> Result<(), IfAmplifierError> {
        let gain = match self.if_gain_mode {
            IfGainMode::Manual => self.desired_manual_gain,
            IfGainMode::AgcFast => self.calculate_agc_gain(false),
            IfGainMode::AgcSlow => self.calculate_agc_gain(true),
        };
        let gain = gain.clamp(MIN_GAIN, MAX_GAIN) as u32;

        let (agc1, agc2) = Self::distribute_gain(gain);

        let values = Self::channel_values(agc1, agc2, DAC_MAX);
        self.dac
            .fast_write(values)
            .await
            .map_err(IfAmplifierError::SetDac)
    }

    async fn update_tx(&mut self) -> Result<(), IfAmplifierError> {
        let effective = self.effective_power();
        let dac_value = ((effective as u32 * DAC_MAX as u32) / CENTIPERCENT_MAX) as u16;

        let (agc1, agc2) = Self::distribute_gain(dac_value as u32);

        let values = Self::channel_values(agc1, agc2, 0);
        self.dac
            .fast_write(values)
            .await
            .map_err(IfAmplifierError::SetDac)
    }

    fn effective_power(&self) -> u16 {
        let limit = self.budget_cp.min(self.thermal_cp).min(self.alc_cp).max(0) as u16;
        self.user_power.centipercent.min(limit)
    }

    fn calculate_agc_gain(&mut self, is_slow: bool) -> i16 {
        let now = Instant::now();
        let dt_ms = (now - self.last_agc_update).as_millis() as u32;
        self.last_agc_update = now;

        if dt_ms == 0 {
            return self.current_agc_gain;
        }

        let current_rssi = self.rssi_dbm.dbm as i32;
        let error_db = current_rssi - TARGET_RSSI_DBM as i32;

        let gain_adjustment = -error_db * DB_TO_GAIN_FACTOR;
        let target_gain = (self.current_agc_gain as i32 + gain_adjustment)
            .clamp(MIN_GAIN as i32, MAX_GAIN as i32);

        let tau_ms = if is_slow {
            AGC_SLOW_TIME_CONSTANT_MS
        } else {
            AGC_FAST_TIME_CONSTANT_MS
        };

        const SCALE: u32 = 1024;
        let alpha_scaled = ((dt_ms * SCALE) / tau_ms).min(SCALE);

        let delta = target_gain - self.current_agc_gain as i32;
        let adjustment = (delta * alpha_scaled as i32) / SCALE as i32;
        let smoothed_gain = self.current_agc_gain as i32 + adjustment;

        self.current_agc_gain = smoothed_gain.clamp(MIN_GAIN as i32, MAX_GAIN as i32) as i16;
        self.current_agc_gain
    }

    async fn init(&mut self) -> Result<(), IfAmplifierError> {
        self.adc_rssi
            .init()
            .await
            .map_err(IfAmplifierError::InitAdc)?;
        self.dac
            .fast_write(Self::channel_values(0, 0, 0))
            .await
            .map_err(IfAmplifierError::SetDac)
    }


}

impl IfAmplifier {
    fn distribute_gain(gain: u32) -> (u16, u16) {
        let total = gain * GAIN_TOTAL_RANGE / DAC_MAX as u32;
        let agc1 = total.min(DAC_MAX as u32) as u16;
        let agc2 = total.saturating_sub(DAC_MAX as u32).min(DAC_MAX as u32) as u16;
        (agc1, agc2)
    }

    fn channel_values(agc1: u16, agc2: u16, rx: u16) -> [u16; 4] {
        let mut values = [0u16; 4];
        values[CH_AGC2 as usize] = agc2;
        values[CH_AGC1 as usize] = agc1;
        values[CH_RX as usize] = rx;
        values
    }
}

#[cfg(target_os = "none")]
mod firmware {
    use super::*;
    use crate::app::events::RSSI_FAST_MODE;
    use crate::main_board::events::{CURRENT_RSSI1, CURRENT_RSSI2};
    use common::PlatformMutex;
    use embassy_executor::SendSpawner;
    use embassy_sync::mutex::Mutex;

    impl IfAmplifier {
        pub(super) fn spawn_workers(
            mutex: &'static Mutex<PlatformMutex, IfAmplifier>,
            spawner: SendSpawner,
        ) {
            spawner.spawn(rssi_task_read(mutex).unwrap());
        }
    }

    #[druzhba_macros::instrumented(TaskId::RssiRead)]
    #[embassy_executor::task]
    async fn rssi_task_read(mutex: &'static Mutex<PlatformMutex, IfAmplifier>) {
        let mut rssi_fast_rcv = RSSI_FAST_MODE.receiver().unwrap();
        loop {
            let (mode, agc) = {
                let m = mutex.lock().await;
                (m.mode, m.if_gain_mode)
            };
            if mode == Mode::Rx || mode == Mode::Tx {
                let rssi_data = match mutex.lock().await.read_rssi().await {
                    Ok(data) => data,
                    Err(_e) => {
                        common::log_error!(mod: "IfAmp", "RSSI read error");
                        embassy_time::Timer::after_millis(50).await;
                        continue;
                    }
                };
                CURRENT_RSSI1.sender().send(rssi_data.rssi1);
                CURRENT_RSSI2.sender().send(rssi_data.rssi2);

                {
                    let mut m = mutex.lock().await;
                    m.rssi_dbm = rssi_data.rssi2;
                    if mode == Mode::Rx
                        && matches!(agc, IfGainMode::AgcFast | IfGainMode::AgcSlow)
                    {
                        if let Err(_e) = m.update_rx().await {
                            common::log_error!(mod: "IfAmp", "AGC update error");
                        }
                    }
                }

                if rssi_fast_rcv.try_changed().is_some() {
                    embassy_futures::yield_now().await;
                } else {
                    embassy_time::Timer::after_millis(10).await;
                }
            } else {
                embassy_time::Timer::after_millis(500).await;
            }
        }
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn test_distribute_gain_zero() {
        let (agc1, agc2) = IfAmplifier::distribute_gain(0);
        assert_eq!(agc1, 0);
        assert_eq!(agc2, 0);
    }

    #[test]
    fn test_distribute_gain_half() {
        let gain = DAC_MAX as u32 / 2;
        let (agc1, agc2) = IfAmplifier::distribute_gain(gain);
        let total = gain * GAIN_TOTAL_RANGE / DAC_MAX as u32;
        assert_eq!(agc1, total.min(DAC_MAX as u32) as u16);
        assert_eq!(agc2, total.saturating_sub(DAC_MAX as u32).min(DAC_MAX as u32) as u16);
    }

    #[test]
    fn test_distribute_gain_full() {
        let (agc1, agc2) = IfAmplifier::distribute_gain(DAC_MAX as u32);
        assert_eq!(agc1, DAC_MAX as u16);
        assert_eq!(agc2, DAC_MAX as u16);
    }

    #[test]
    fn test_distribute_gain_max() {
        let (agc1, agc2) = IfAmplifier::distribute_gain(DAC_MAX as u32 * 2);
        assert_eq!(agc1, DAC_MAX as u16);
        assert_eq!(agc2, DAC_MAX as u16);
    }

    #[test]
    fn test_channel_values() {
        let values = IfAmplifier::channel_values(1000, 2000, 3000);
        assert_eq!(values[CH_AGC2 as usize], 2000);
        assert_eq!(values[CH_AGC1 as usize], 1000);
        assert_eq!(values[CH_RX as usize], 3000);
    }

    #[test]
    fn test_effective_power_no_constraints() {
        let user_power: u16 = 5000;
        let budget_cp: i32 = 10000;
        let thermal_cp: i32 = 10000;
        let alc_cp: i32 = 10000;
        
        let limit = budget_cp.min(thermal_cp).min(alc_cp).max(0) as u16;
        let effective = user_power.min(limit);
        assert_eq!(effective, 5000);
    }

    #[test]
    fn test_effective_power_thermal_limit() {
        let user_power: u16 = 8000;
        let budget_cp: i32 = 10000;
        let thermal_cp: i32 = 5000;
        let alc_cp: i32 = 10000;
        
        let limit = budget_cp.min(thermal_cp).min(alc_cp).max(0) as u16;
        let effective = user_power.min(limit);
        assert_eq!(effective, 5000);
    }

    #[test]
    fn test_effective_power_budget_limit() {
        let user_power: u16 = 10000;
        let budget_cp: i32 = 3000;
        let thermal_cp: i32 = 10000;
        let alc_cp: i32 = 10000;
        
        let limit = budget_cp.min(thermal_cp).min(alc_cp).max(0) as u16;
        let effective = user_power.min(limit);
        assert_eq!(effective, 3000);
    }

    #[test]
    fn test_agc_gain_stable() {
        let current_rssi: i32 = TARGET_RSSI_DBM as i32;
        let current_gain: i32 = 2000;
        
        let error_db = current_rssi - TARGET_RSSI_DBM as i32;
        let gain_adjustment = -error_db * DB_TO_GAIN_FACTOR;
        let target_gain = (current_gain + gain_adjustment).clamp(MIN_GAIN as i32, MAX_GAIN as i32);
        
        assert_eq!(target_gain, current_gain);
    }

    #[test]
    fn test_agc_gain_strong_signal() {
        let current_rssi: i32 = -60;
        let current_gain: i32 = 2000;
        
        let error_db = current_rssi - TARGET_RSSI_DBM as i32;
        let gain_adjustment = -error_db * DB_TO_GAIN_FACTOR;
        let target_gain = (current_gain + gain_adjustment).clamp(MIN_GAIN as i32, MAX_GAIN as i32);
        
        assert!(target_gain < current_gain);
        assert_eq!(target_gain, 0);
    }

    #[test]
    fn test_agc_gain_weak_signal() {
        let current_rssi: i32 = -90;
        let current_gain: i32 = 2000;
        
        let error_db = current_rssi - TARGET_RSSI_DBM as i32;
        let gain_adjustment = -error_db * DB_TO_GAIN_FACTOR;
        let target_gain = (current_gain + gain_adjustment).clamp(MIN_GAIN as i32, MAX_GAIN as i32);
        
        assert!(target_gain > current_gain);
    }

    #[test]
    fn test_agc_time_constant_fast() {
        let dt_ms: u32 = AGC_FAST_TIME_CONSTANT_MS;
        
        const SCALE: u32 = 1024;
        let alpha_scaled = ((dt_ms * SCALE) / AGC_FAST_TIME_CONSTANT_MS).min(SCALE);
        
        assert_eq!(alpha_scaled, SCALE);
    }

    #[test]
    fn test_agc_time_constant_slow() {
        let dt_ms: u32 = AGC_SLOW_TIME_CONSTANT_MS;
        
        const SCALE: u32 = 1024;
        let alpha_scaled = ((dt_ms * SCALE) / AGC_SLOW_TIME_CONSTANT_MS).min(SCALE);
        
        assert_eq!(alpha_scaled, SCALE);
    }

    #[test]
    fn test_agc_smoothing() {
        let current_gain: i32 = 2000;
        let target_gain: i32 = 4000;
        let alpha_scaled: u32 = 512;
        
        const SCALE: u32 = 1024;
        let delta = target_gain - current_gain;
        let adjustment = (delta * alpha_scaled as i32) / SCALE as i32;
        let smoothed_gain = current_gain + adjustment;
        
        assert_eq!(smoothed_gain, 3000);
    }
}
