
use crate::app::events::{MODE, VOLUME};

use crate::app::types::{Mode, Volume};

use crate::consts::ADC_BUFFER_SIZE;

use crate::i2c_map::I2cAddress;

use crate::main_board::types::{I2cError, MainBoardI2C, MainBoardI2cMutex};


use common::drivers::cs4272::Cs4272;

use common::drivers::tca9537::{Pin, Tca9537};


use embassy_stm32::peripherals as stm_peripherals;

use embassy_stm32::sai::{self, Dma, FsPin, MclkPin, Sai, SckPin, SdPin, TxRx};

use embassy_stm32::Peri;

use static_cell::StaticCell;


static TX_BUFFER: StaticCell<[u32; ADC_BUFFER_SIZE]> = StaticCell::new();

static RX_BUFFER: StaticCell<[u32; ADC_BUFFER_SIZE]> = StaticCell::new();

static SAI_TX: StaticCell<Sai<'static, stm_peripherals::SAI2, u32>> = StaticCell::new();

static SAI_RX: StaticCell<Sai<'static, stm_peripherals::SAI2, u32>> = StaticCell::new();

const PIN_SLCT: Pin = Pin::Pin0;
const PIN_RST: Pin = Pin::Pin1;
const PIN_VA_EN: Pin = Pin::Pin2;
const VA_RAIL_PRE_MS: u64 = 200;
const VA_RAIL_SETTLE_MS: u64 = 80;

#[derive(Debug, defmt::Format)]
pub enum AudioPanelError {
    IoInit(I2cError),
    IoConfig(I2cError),
    CodecInit(I2cError),
    CodecSet(I2cError),
    SaiMissing,
    SaiStart(sai::Error),
}


#[druzhba_macros::module(error = AudioPanelError)]
pub struct AudioPanel {
    audio_codec: Cs4272<MainBoardI2C>,
    io: Tca9537<MainBoardI2C>,
    sai_tx: Option<&'static mut Sai<'static, stm_peripherals::SAI2, u32>>,
    sai_rx: Option<&'static mut Sai<'static, stm_peripherals::SAI2, u32>>,

    #[dep(MODE)]
    mode: Mode,

    #[dep(VOLUME)]
    volume: Volume,
}

impl AudioPanel {
    pub fn new<SaiDmaA: Dma<stm_peripherals::SAI2, sai::A>, SaiDmaB: Dma<stm_peripherals::SAI2, sai::B>>(
        i2c: MainBoardI2cMutex,
        cs4272_addr: I2cAddress,
        tca9537_addr: I2cAddress,
        sub_block_a: sai::SubBlock<'static, stm_peripherals::SAI2, sai::A>,
        sub_block_b: sai::SubBlock<'static, stm_peripherals::SAI2, sai::B>,
        sck: Peri<'static, impl SckPin<stm_peripherals::SAI2, sai::B>>,
        sd_a: Peri<'static, impl SdPin<stm_peripherals::SAI2, sai::A>>,
        sd_b: Peri<'static, impl SdPin<stm_peripherals::SAI2, sai::B>>,
        fs: Peri<'static, impl FsPin<stm_peripherals::SAI2, sai::B>>,
        mclk: Peri<'static, impl MclkPin<stm_peripherals::SAI2, sai::B>>,
        dma_a: Peri<'static, SaiDmaA>,
        dma_b: Peri<'static, SaiDmaB>,
        irqs: impl embassy_stm32::interrupt::typelevel::Binding<SaiDmaA::Interrupt, embassy_stm32::dma::InterruptHandler<SaiDmaA>>
            + embassy_stm32::interrupt::typelevel::Binding<SaiDmaB::Interrupt, embassy_stm32::dma::InterruptHandler<SaiDmaB>>
            + 'static,
    ) -> Self {
        let cs4272 = Cs4272::new(cs4272_addr.into(), i2c);
        let tca9537 = Tca9537::new(tca9537_addr.into(), i2c);

        let mut tx_config = sai::Config::new();
        tx_config.mode = sai::Mode::Master;
        tx_config.tx_rx = TxRx::Transmitter;
        tx_config.sync_output = true;
        tx_config.data_size = sai::DataSize::Data24;
        tx_config.stereo_mono = sai::StereoMono::Stereo;
        tx_config.frame_sync_offset = sai::FrameSyncOffset::BeforeFirstBit;
        tx_config.frame_sync_polarity = sai::FrameSyncPolarity::ActiveLow;
        tx_config.frame_sync_active_level_length = sai::word::U7(32);
        tx_config.frame_sync_definition = sai::FrameSyncDefinition::ChannelIdentification;
        tx_config.frame_length = 64;
        tx_config.slot_size = sai::SlotSize::Channel32;
        tx_config.slot_count = sai::word::U4(2);
        tx_config.slot_enable = 0b11;
        tx_config.bit_order = sai::BitOrder::MsbFirst;
        tx_config.clock_strobe = sai::ClockStrobe::Falling;
        tx_config.output_drive = sai::OutputDrive::Immediately;
        tx_config.fifo_threshold = sai::FifoThreshold::ThreeQuarters;

        let mut rx_config = sai::Config::new();
        rx_config.tx_rx = TxRx::Receiver;
        rx_config.sync_input = sai::SyncInput::Internal;
        rx_config.data_size = sai::DataSize::Data24;
        rx_config.stereo_mono = sai::StereoMono::Stereo;
        rx_config.frame_sync_offset = sai::FrameSyncOffset::BeforeFirstBit;
        rx_config.frame_sync_polarity = sai::FrameSyncPolarity::ActiveLow;
        rx_config.frame_sync_active_level_length = sai::word::U7(32);
        rx_config.frame_sync_definition = sai::FrameSyncDefinition::ChannelIdentification;
        rx_config.frame_length = 64;
        rx_config.slot_size = sai::SlotSize::Channel32;
        rx_config.slot_count = sai::word::U4(2);
        rx_config.slot_enable = 0b11;
        rx_config.bit_order = sai::BitOrder::MsbFirst;
        rx_config.clock_strobe = sai::ClockStrobe::Falling;
        rx_config.fifo_threshold = sai::FifoThreshold::ThreeQuarters;

        let tx_buffer = TX_BUFFER.init([0u32; ADC_BUFFER_SIZE]);
        let rx_buffer = RX_BUFFER.init([0u32; ADC_BUFFER_SIZE]);

        let sai_tx = Sai::new_asynchronous_with_mclk(
            sub_block_b,
            sck,
            sd_b,
            fs,
            mclk,
            dma_b,
            tx_buffer,
            irqs,
            tx_config,
        );
        let sai_rx = Sai::new_synchronous(sub_block_a, sd_a, dma_a, rx_buffer, irqs, rx_config);

        let sai_tx = SAI_TX.init(sai_tx);
        let sai_rx = SAI_RX.init(sai_rx);

        Self {
            audio_codec: cs4272,
            io: tca9537,
            sai_tx: Some(sai_tx),
            sai_rx: Some(sai_rx),
            mode: Mode::StandBy,
            volume: Volume::new(0),
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, Self>,
        spawner: embassy_executor::SendSpawner,
    ) {
        spawner.spawn(
            crate::main_board::tasks::audio::audio_panel_task::audio_panel_sai_bootstrap(
                mutex, spawner,
            )
            .unwrap(),
        );
    }

    async fn update(&mut self, _change: AudioPanelDepChange) -> Result<(), AudioPanelError> {
        match self.mode {
            Mode::Rx => {
                self.set_mute(false).await?;
                self.set_signal_detector_to_adc().await?;
                let atten = Self::volume_to_attenuation(self.volume.raw());
                self.set_dac_volume(atten).await
            }
            Mode::Tx => {
                self.set_signal_detector_to_dac().await?;
                let atten = Self::volume_to_attenuation(self.volume.raw());
                self.set_dac_volume(atten).await
            }
            Mode::CoolDown | Mode::Degraded => self.set_mute(true).await,
            Mode::WarmUp | Mode::Booting | Mode::StandBy => Ok(()),
        }
    }

    pub fn split_sai(
        &mut self,
    ) -> (
        &'static mut Sai<'static, stm_peripherals::SAI2, u32>,
        &'static mut Sai<'static, stm_peripherals::SAI2, u32>,
    ) {
        let tx = self.sai_tx.take().expect("SAI TX already split");
        let rx = self.sai_rx.take().expect("SAI RX already split");
        (tx, rx)
    }

    async fn init(&mut self) -> Result<(), AudioPanelError> {
        self.io
            .init()
            .await
            .map_err(AudioPanelError::IoInit)?;

        self.enable_va_rail().await?;

        self.io
            .set_pin_direction(PIN_SLCT, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;

        self.io
            .set_pin_direction(PIN_RST, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;

        self.sai_tx
            .as_mut()
            .ok_or(AudioPanelError::SaiMissing)?
            .write(&[0u32; 16])
            .await
            .map_err(AudioPanelError::SaiStart)?;

        self.sai_rx
            .as_mut()
            .ok_or(AudioPanelError::SaiMissing)?
            .start()
            .map_err(AudioPanelError::SaiStart)?;

        self.reset_codec().await?;

        self.audio_codec
            .init()
            .await
            .map_err(AudioPanelError::CodecInit)?;

        self.set_hpf(false).await?;

        crate::main_board::events::AUDIO_PANEL_SAI_GO.signal(());
        Ok(())
    }



    async fn enable_va_rail(&mut self) -> Result<(), AudioPanelError> {
        embassy_time::Timer::after_millis(VA_RAIL_PRE_MS).await;
        self.io
            .write_pin(PIN_VA_EN, true)
            .await
            .map_err(AudioPanelError::IoConfig)?;
        self.io
            .set_pin_direction(PIN_VA_EN, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;
        embassy_time::Timer::after_millis(VA_RAIL_SETTLE_MS).await;
        Ok(())
    }

    async fn reset_codec(&mut self) -> Result<(), AudioPanelError> {
        self.io
            .write_pin(PIN_RST, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;

        embassy_time::Timer::after_millis(10).await;

        self.io
            .write_pin(PIN_RST, true)
            .await
            .map_err(AudioPanelError::IoConfig)?;

        embassy_time::Timer::after_millis(1).await;

        Ok(())
    }

    pub async fn set_dac_volume(&mut self, attenuation_half_db: u8) -> Result<(), AudioPanelError> {
        self.audio_codec
            .set_dac_volume(attenuation_half_db)
            .await
            .map_err(AudioPanelError::CodecSet)
    }

    async fn set_mute(&mut self, mute: bool) -> Result<(), AudioPanelError> {
        self.audio_codec
            .set_mute(mute)
            .await
            .map_err(AudioPanelError::CodecSet)
    }

    async fn set_hpf(&mut self, enabled: bool) -> Result<(), AudioPanelError> {
        self.audio_codec
            .set_hpf(enabled)
            .await
            .map_err(AudioPanelError::CodecSet)
    }

    async fn set_signal_detector_to_adc(&mut self) -> Result<(), AudioPanelError> {
        self.io
            .write_pin(PIN_SLCT, false)
            .await
            .map_err(AudioPanelError::IoConfig)?;
        Ok(())
    }

    async fn set_signal_detector_to_dac(&mut self) -> Result<(), AudioPanelError> {
        self.io
            .write_pin(PIN_SLCT, true)
            .await
            .map_err(AudioPanelError::IoConfig)?;
        Ok(())
    }

    fn volume_to_attenuation(raw: i16) -> u8 {
        let pct = ((raw.max(0) as u32 * 100) / 1000).min(100);
        if pct == 0 {
            return 0xFF;
        }
        let atten_half_db = ((100 - pct) * 255) / 100;
        atten_half_db as u8
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn test_volume_to_attenuation_min() {
        assert_eq!(AudioPanel::volume_to_attenuation(0), 0xFF);
    }

    #[test]
    fn test_volume_to_attenuation_max() {
        assert_eq!(AudioPanel::volume_to_attenuation(1000), 0);
    }

    #[test]
    fn test_volume_to_attenuation_mid() {
        let atten = AudioPanel::volume_to_attenuation(500);
        assert!(atten > 100 && atten < 150);
    }

    #[test]
    fn test_volume_to_attenuation_quarter() {
        let atten = AudioPanel::volume_to_attenuation(250);
        assert!(atten > 170 && atten < 210);
    }

    #[test]
    fn test_volume_to_attenuation_negative() {
        assert_eq!(AudioPanel::volume_to_attenuation(-100), 0xFF);
    }

    #[test]
    fn test_volume_to_attenuation_over_max() {
        assert_eq!(AudioPanel::volume_to_attenuation(1500), 0);
    }
}
