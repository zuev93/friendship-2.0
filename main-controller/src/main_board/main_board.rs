use common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_futures::join::join3;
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

use crate::app::events::MAIN_BOARD_READY;
use crate::i2c_map::MainI2cMap;
use crate::main_board::events::{CRYSTAL_FILTER_READY, IF_AMPLIFIER_READY, MIXER_READY};
use crate::main_board::modules::crystal_filter::CrystalFilter;
use common::module::Spawnable;

use super::modules::if_amplifier::IfAmplifier;
use super::modules::mixer::Mixer;

#[derive(Debug, defmt::Format)]
pub enum MainBoardError {
    Mixer,
    CrystalFilter,
    IfAmplifier,
}

#[druzhba_macros::module(error = MainBoardError)]
pub struct MainBoard {
    #[submodule]
    pub mixer: Mixer,

    #[submodule]
    pub crystal_filter: CrystalFilter,

    #[submodule]
    pub if_amplifier: IfAmplifier,
}

impl MainBoard {
    pub fn new<T1: i2c::Instance, D1: TxDma<T1>, D2: RxDma<T1>>(
        main_i2c_map: MainI2cMap,
        irqs: impl interrupt::typelevel::Binding<T1::EventInterrupt, EventInterruptHandler<T1>>
            + interrupt::typelevel::Binding<T1::ErrorInterrupt, ErrorInterruptHandler<T1>>
            + Binding<D1::Interrupt, InterruptHandler<D1>>
            + Binding<D2::Interrupt, InterruptHandler<D2>>
            + 'static,
        i2c_periph: Peri<'static, T1>,
        sda: Peri<'static, impl SdaPin<T1>>,
        scl: Peri<'static, impl SclPin<T1>>,
        i2c_txdma: Peri<'static, D1>,
        i2c_rxdma: Peri<'static, D2>,
        _sai_peri: Peri<'static, stm_peripherals::SAI2>,
        _sai_sck: Peri<'static, impl SckPin<stm_peripherals::SAI2, sai::B>>,
        _sai_sd_a: Peri<'static, impl SdPin<stm_peripherals::SAI2, sai::A>>,
        _sai_sd_b: Peri<'static, impl SdPin<stm_peripherals::SAI2, sai::B>>,
        _sai_fs: Peri<'static, impl FsPin<stm_peripherals::SAI2, sai::B>>,
        _sai_mclk: Peri<'static, impl MclkPin<stm_peripherals::SAI2, sai::B>>,
        _sai_dma_a: Peri<'static, impl Dma<stm_peripherals::SAI2, sai::A>>,
        _sai_dma_b: Peri<'static, impl Dma<stm_peripherals::SAI2, sai::B>>,
    ) -> Self {
        let i2c_config = i2c::Config::default();
        let i2c4 = I2c::new(i2c_periph, scl, sda, i2c_txdma, i2c_rxdma, irqs, i2c_config);
        static I2C4_BUS: StaticCell<
            Mutex<PlatformMutex, I2c<'static, mode::Async, i2c_mode::Master>>,
        > = StaticCell::new();
        let i2c_mutex = I2C4_BUS.init(Mutex::new(i2c4));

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
        }
    }

    pub fn spawn_ready_task(spawner: SendSpawner) {
        spawner.spawn(main_board_ready_task().unwrap());
    }
}

#[embassy_executor::task]
async fn main_board_ready_task() {
    join3(
        MIXER_READY.wait(),
        CRYSTAL_FILTER_READY.wait(),
        IF_AMPLIFIER_READY.wait(),
    )
    .await;
    MAIN_BOARD_READY.signal(());
}
