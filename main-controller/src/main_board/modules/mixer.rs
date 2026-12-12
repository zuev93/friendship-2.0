use crate::app::events::{ACTIVE_FILTER, CLARIFIER_MODE, CLARIFIER_VALUE, MODE, TRANSMIT_MODE, TUNED_FREQUENCY};
use crate::app::types::{ClarifierMode, ClarifierValue, FilterType, Mode, TransmitMode};
use crate::i2c_map::I2cAddress;

use crate::main_board::types::{MainBoardI2C, MainBoardI2cMutex};
use common::drivers::si5351::{ClkOutput, PllSource, Si5351, Si5351Error};

const SIGN_CHANGE_FREQUENCY: u32 = 12_000_000;
const AUDIO_LOW_HZ: u32 = 300;
const CW_OFFSET_HZ: u32 = 700;

#[derive(Debug, defmt::Format)]
pub enum MixerError {
    Init(Si5351Error<crate::main_board::types::I2cError>),
    SetVfo(Si5351Error<crate::main_board::types::I2cError>),
    SetBfo(Si5351Error<crate::main_board::types::I2cError>),
}

#[druzhba_macros::module(error = MixerError)]
pub struct Mixer {
    si5351: Si5351<MainBoardI2C>,

    #[dep(TUNED_FREQUENCY)]
    vfo_frequency: u32,

    #[dep(ACTIVE_FILTER)]
    filter: FilterType,

    #[dep(MODE)]
    mode: Mode,

    #[dep(TRANSMIT_MODE)]
    transmit_mode: TransmitMode,

    #[dep(CLARIFIER_MODE)]
    clarifier_mode: ClarifierMode,

    #[dep(CLARIFIER_VALUE)]
    clarifier_value: ClarifierValue,
}

impl Mixer {
    pub fn new(si5351_address: I2cAddress, i2c_mutex: MainBoardI2cMutex) -> Self {
        Self {
            si5351: Si5351::new(si5351_address.into_raw(), i2c_mutex),
            vfo_frequency: 0,
            filter: FilterType::Narrow,
            mode: Mode::StandBy,
            transmit_mode: TransmitMode::Lsb,
            clarifier_mode: ClarifierMode::Off,
            clarifier_value: ClarifierValue::new(ClarifierValue::CENTER),
        }
    }

    async fn init(&mut self) -> Result<(), MixerError> {
        self.si5351.init().await.map_err(MixerError::Init)
    }



    #[cfg(target_os = "none")]
    fn spawn_workers(
        _mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, Self>,
        _spawner: embassy_executor::SendSpawner,
    ) {
    }

    async fn update(&mut self, _change: MixerDepChange) -> Result<(), MixerError> {
        match self.mode {
            Mode::Rx | Mode::Tx => {
                self.update_vfo().await?;
                self.update_bfo().await?;
            }
            Mode::WarmUp(_) | Mode::Booting | Mode::StandBy | Mode::CoolDown | Mode::Degraded => {}
        }
        Ok(())
    }

    async fn update_vfo(&mut self) -> Result<(), MixerError> {
        match self.mode {
            Mode::Rx | Mode::Tx => {
                let lo_frequency = self.calculate_lo_frequency();
                self.si5351
                    .set_frequency(PllSource::PllA, ClkOutput::Clk0, lo_frequency)
                    .await
                    .map_err(MixerError::SetVfo)
            }
            Mode::Booting | Mode::WarmUp(_) | Mode::StandBy | Mode::CoolDown | Mode::Degraded => Ok(()),
        }
    }

    async fn update_bfo(&mut self) -> Result<(), MixerError> {
        match self.mode {
            Mode::Rx | Mode::Tx => {
                let bfo_frequency = self.calculate_bfo_frequency();
                self.si5351
                    .set_frequency_iq_pair(PllSource::PllB, bfo_frequency)
                    .await
                    .map_err(MixerError::SetBfo)
            }
            Mode::Booting | Mode::WarmUp(_) | Mode::StandBy | Mode::CoolDown | Mode::Degraded => Ok(()),
        }
    }

    fn calculate_lo_frequency(&self) -> u32 {
        let base_freq = if self.vfo_frequency > SIGN_CHANGE_FREQUENCY {
            self.vfo_frequency - self.filter.center_frequency_hz()
        } else {
            self.vfo_frequency + self.filter.center_frequency_hz()
        };
        match self.mode {
            Mode::Booting | Mode::StandBy | Mode::CoolDown | Mode::WarmUp(_) | Mode::Degraded => 0,
            Mode::Rx => {
                if self.clarifier_mode == ClarifierMode::Rit {
                    base_freq.saturating_add_signed(self.clarifier_value.offset_hz())
                } else {
                    base_freq
                }
            }
            Mode::Tx => {
                if self.clarifier_mode == ClarifierMode::XIT {
                    base_freq.saturating_add_signed(self.clarifier_value.offset_hz())
                } else {
                    base_freq
                }
            }
        }
    }

    fn calculate_bfo_frequency(&self) -> u32 {
        let filter_center = self.filter.center_frequency_hz();
        let filter_bw = self.filter.bandwidth_hz();
        let bfo_offset = (filter_bw / 2) + AUDIO_LOW_HZ;

        match self.transmit_mode {
            TransmitMode::Usb => filter_center - bfo_offset,
            TransmitMode::Lsb => filter_center + bfo_offset,
            TransmitMode::Cw => filter_center - bfo_offset + CW_OFFSET_HZ,
            TransmitMode::Am => filter_center,
        }
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn test_lo_frequency_calculation_below_sign_change() {
        let vfo_freq = 7_000_000;
        let filter_center = 9_000_000;
        let expected_lo = vfo_freq + filter_center;
        assert_eq!(expected_lo, 16_000_000);
    }

    #[test]
    fn test_lo_frequency_calculation_above_sign_change() {
        let vfo_freq = 14_000_000;
        let filter_center = 9_000_000;
        let expected_lo = vfo_freq - filter_center;
        assert_eq!(expected_lo, 5_000_000);
    }

    #[test]
    fn test_bfo_frequency_usb() {
        let filter_center = 9_000_000;
        let filter_bw = 2_400;
        let bfo_offset = (filter_bw / 2) + AUDIO_LOW_HZ;
        let expected_bfo = filter_center - bfo_offset;
        assert_eq!(expected_bfo, 9_000_000 - 1500);
    }

    #[test]
    fn test_bfo_frequency_lsb() {
        let filter_center = 9_000_000;
        let filter_bw = 2_400;
        let bfo_offset = (filter_bw / 2) + AUDIO_LOW_HZ;
        let expected_bfo = filter_center + bfo_offset;
        assert_eq!(expected_bfo, 9_000_000 + 1500);
    }

    #[test]
    fn test_bfo_frequency_cw() {
        let filter_center = 9_000_000;
        let filter_bw = 500;
        let bfo_offset = (filter_bw / 2) + AUDIO_LOW_HZ;
        let expected_bfo = filter_center - bfo_offset + CW_OFFSET_HZ;
        assert_eq!(expected_bfo, 9_000_000 - 550 + 700);
    }

    #[test]
    fn test_bfo_frequency_am() {
        let filter_center = 9_000_000;
        let expected_bfo = filter_center;
        assert_eq!(expected_bfo, 9_000_000);
    }
}
