use common::PlatformMutex;
use embassy_stm32::{
    dma::InterruptHandler,
    i2c::{
        self, mode as i2c_mode, ErrorInterruptHandler, EventInterruptHandler, I2c, RxDma, SclPin,
        SdaPin, TxDma,
    },
    interrupt::{self, typelevel::Binding},
    mode::{self},
    peripherals as stm_peripherals,
    sai::{self, Dma, FsPin, MclkPin, SckPin, SdPin},
    Peri,
};
use embassy_sync::mutex::Mutex;
use static_cell::StaticCell;

use crate::i2c_map::MainI2cMap;
use crate::main_board::modules::audio_panel::AudioPanel;
use crate::main_board::modules::crystal_filter::CrystalFilter;

use super::modules::if_amplifier::IfAmplifier;
use super::modules::mixer::Mixer;

#[derive(Debug, defmt::Format)]
pub enum MainBoardError {}

#[druzhba_macros::module(error = MainBoardError)]
pub struct MainBoard {
    #[submodule(enabled = false)]
    pub mixer: Mixer,

    #[submodule(enabled = false)]
    pub crystal_filter: CrystalFilter,

    #[submodule(enabled = false)]
    pub if_amplifier: IfAmplifier,

    #[submodule(enabled = false)]
    pub audio_panel: AudioPanel,
}

impl MainBoard {
    #[cfg(target_os = "none")]
    fn spawn_workers(_spawner: embassy_executor::SendSpawner) {}

    pub fn new<
        T1: i2c::Instance,
        D1: TxDma<T1>,
        D2: RxDma<T1>,
        SaiDmaA: Dma<stm_peripherals::SAI2, sai::A>,
        SaiDmaB: Dma<stm_peripherals::SAI2, sai::B>,
    >(
        main_i2c_map: MainI2cMap,
        irqs: impl interrupt::typelevel::Binding<T1::EventInterrupt, EventInterruptHandler<T1>>
            + interrupt::typelevel::Binding<T1::ErrorInterrupt, ErrorInterruptHandler<T1>>
            + Binding<D1::Interrupt, InterruptHandler<D1>>
            + Binding<D2::Interrupt, InterruptHandler<D2>>
            + Binding<SaiDmaA::Interrupt, InterruptHandler<SaiDmaA>>
            + Binding<SaiDmaB::Interrupt, InterruptHandler<SaiDmaB>>
            + 'static,
        i2c_periph: Peri<'static, T1>,
        sda: Peri<'static, impl SdaPin<T1>>,
        scl: Peri<'static, impl SclPin<T1>>,
        i2c_txdma: Peri<'static, D1>,
        i2c_rxdma: Peri<'static, D2>,
        sai_peri: Peri<'static, stm_peripherals::SAI2>,
        sai_sck: Peri<'static, impl SckPin<stm_peripherals::SAI2, sai::B>>,
        sai_sd_a: Peri<'static, impl SdPin<stm_peripherals::SAI2, sai::A>>,
        sai_sd_b: Peri<'static, impl SdPin<stm_peripherals::SAI2, sai::B>>,
        sai_fs: Peri<'static, impl FsPin<stm_peripherals::SAI2, sai::B>>,
        sai_mclk: Peri<'static, impl MclkPin<stm_peripherals::SAI2, sai::B>>,
        sai_dma_a: Peri<'static, SaiDmaA>,
        sai_dma_b: Peri<'static, SaiDmaB>,
    ) -> Self {
        let i2c_config = i2c::Config::default();
        let i2c4 = I2c::new(i2c_periph, scl, sda, i2c_txdma, i2c_rxdma, irqs, i2c_config);
        static I2C4_BUS: StaticCell<
            Mutex<PlatformMutex, I2c<'static, mode::Async, i2c_mode::Master>>,
        > = StaticCell::new();
        let i2c_mutex = I2C4_BUS.init(Mutex::new(i2c4));
        let (sai_a, sai_b) = sai::split_subblocks(sai_peri);

        Self {
            mixer: Mixer::new(main_i2c_map.si5351, i2c_mutex),
            crystal_filter: CrystalFilter::new(
                i2c_mutex,
                main_i2c_map.filter_pca9536,
                main_i2c_map.filter_nb_mcp4725,
            ),
            if_amplifier: IfAmplifier::new(
                i2c_mutex,
                main_i2c_map.if_amp_mcp4728,
                main_i2c_map.if_amp_ads1015_rssi,
            ),
            audio_panel: AudioPanel::new(
                i2c_mutex,
                main_i2c_map.audio_cs4272,
                main_i2c_map.audio_panel_pca9534,
                sai_a,
                sai_b,
                sai_sck,
                sai_sd_a,
                sai_sd_b,
                sai_fs,
                sai_mclk,
                sai_dma_a,
                sai_dma_b,
                irqs,
            ),
        }
    }

}
