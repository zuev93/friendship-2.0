use common::PlatformMutex;
use embassy_executor::SendSpawner;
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

pub struct MainBoard {
    // #[submodule]
    // pub mixer: Mixer,

    // #[submodule]
    // pub crystal_filter: CrystalFilter,

    // #[submodule]
    // pub if_amplifier: IfAmplifier,
    // #[submodule]
    // pub audio_panel: AudioPanel,
}

pub static MAIN_BOARD_READY: embassy_sync::signal::Signal<common::PlatformMutex, ()> =
    embassy_sync::signal::Signal::new();

impl MainBoard {
    pub fn signal_ready() {
        MAIN_BOARD_READY.signal(());
    }

    pub fn reset_ready() {
        MAIN_BOARD_READY.reset();
    }

    pub async fn wait_ready() {
        MAIN_BOARD_READY.wait().await;
    }
}

impl MainBoard {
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
        let _i2c_mutex = I2C4_BUS.init(Mutex::new(i2c4));
        let (_sai_a, _sai_b) = sai::split_subblocks(sai_peri);

        Self {}
    }

    pub fn init_audio_sai(&mut self, spawner: SendSpawner) {
        // let (sai_tx, sai_rx) = self.audio_panel.split_sai();
        // crate::main_board::tasks::audio::audio_panel_task::create_sai_tasks(spawner, sai_tx, sai_rx);
    }
}

impl common::module::Module for MainBoard {
    type Error = MainBoardError;
    type Change = ();

    fn update(
        &mut self,
        _change: Self::Change,
    ) -> impl core::future::Future<Output = Result<(), Self::Error>> + Send {
        async { Ok(()) }
    }
}

impl common::module::Spawnable for MainBoard {
    fn spawn_tasks(self, spawner: SendSpawner) {
        spawner.spawn(main_board_ready_task().unwrap());
    }
}

#[cfg(target_os = "none")]
#[embassy_executor::task]
async fn main_board_ready_task() {
    use crate::app::events::MODE;
    use crate::app::types::Mode;

    let mut mode_rx = MODE.receiver().unwrap();
    let mut prev = Mode::Booting;
    loop {
        let mode = mode_rx.changed().await;
        if matches!(mode, Mode::WarmUp)
            && matches!(prev, Mode::StandBy | Mode::Booting)
        {
            MainBoard::signal_ready();
        }
        prev = mode;
    }
}
