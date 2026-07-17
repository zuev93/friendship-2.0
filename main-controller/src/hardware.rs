use embassy_executor::SendSpawner;
use embassy_stm32::exti;
use embassy_stm32::{
    bind_interrupts, dma, i2c,
    interrupt::{self, typelevel as irq_types, InterruptExt, Priority},
    peripherals as stm_peripherals, ucpd, usb, Config as StmConfig,
};

use embassy_stm32::rcc::{
    mux, AHBPrescaler, APBPrescaler, Hse, HseMode, Hsi48Config, Pll, PllDiv, PllMul, PllPreDiv,
    PllSource, Sysclk, VoltageScale,
};
use embassy_stm32::time::Hertz;

use core::sync::atomic::{AtomicU32, Ordering};

use crate::{
    app::events::FRONT_PANEL_READY,
    app::{cordic_math, AppSubsystem},
    control_board::ControlBoard,
    front_panel::FrontPanelSubsystem,
    i2c_map::I2cMap,
    main_board::MainBoard,
    peripherals::Peripherals,
};

#[cfg(target_os = "none")]
pub static EXECUTOR_HIGH: embassy_executor::InterruptExecutor =
    embassy_executor::InterruptExecutor::new();
pub static BUSY_NESTING: AtomicU32 = AtomicU32::new(0);
pub static BUSY_CYCLES: AtomicU32 = AtomicU32::new(0);
static TOTAL_START: AtomicU32 = AtomicU32::new(0);

pub const CPU_MHZ: u32 = 250;

#[cortex_m_rt::interrupt]
unsafe fn EXTI14() {
    let start = cortex_m::peripheral::DWT::cycle_count();
    if BUSY_NESTING.fetch_add(1, Ordering::Relaxed) == 0 {
        TOTAL_START.store(start, Ordering::Relaxed);
    }
    #[cfg(target_os = "none")]
    EXECUTOR_HIGH.on_interrupt();
    if BUSY_NESTING.fetch_sub(1, Ordering::Relaxed) == 1 {
        let end = cortex_m::peripheral::DWT::cycle_count();
        let total_start = TOTAL_START.load(Ordering::Relaxed);
        BUSY_CYCLES.fetch_add(end.wrapping_sub(total_start), Ordering::Relaxed);
    }
}

bind_interrupts!(pub struct Irqs {
    I2C1_EV => i2c::EventInterruptHandler<stm_peripherals::I2C1>;
    I2C1_ER => i2c::ErrorInterruptHandler<stm_peripherals::I2C1>;
    I2C2_EV => i2c::EventInterruptHandler<stm_peripherals::I2C2>;
    I2C2_ER => i2c::ErrorInterruptHandler<stm_peripherals::I2C2>;
    I2C3_EV => i2c::EventInterruptHandler<stm_peripherals::I2C3>;
    I2C3_ER => i2c::ErrorInterruptHandler<stm_peripherals::I2C3>;
    I2C4_EV => i2c::EventInterruptHandler<stm_peripherals::I2C4>;
    I2C4_ER => i2c::ErrorInterruptHandler<stm_peripherals::I2C4>;
    EXTI13 => exti::InterruptHandler<irq_types::EXTI13>;
    UCPD1 => ucpd::InterruptHandler<stm_peripherals::UCPD1>;
    USB_DRD_FS => usb::InterruptHandler<stm_peripherals::USB>;
    GPDMA1_CHANNEL0 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH0>;
    GPDMA1_CHANNEL1 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH1>;
    GPDMA1_CHANNEL2 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH2>;
    GPDMA1_CHANNEL3 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH3>;
    GPDMA1_CHANNEL4 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH4>;
    GPDMA1_CHANNEL5 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH5>;
    GPDMA1_CHANNEL6 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH6>;
    GPDMA1_CHANNEL7 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH7>;
    GPDMA2_CHANNEL0 => dma::InterruptHandler<stm_peripherals::GPDMA2_CH0>;
    GPDMA2_CHANNEL1 => dma::InterruptHandler<stm_peripherals::GPDMA2_CH1>;
    GPDMA2_CHANNEL2 => dma::InterruptHandler<stm_peripherals::GPDMA2_CH2>;
    GPDMA2_CHANNEL3 => dma::InterruptHandler<stm_peripherals::GPDMA2_CH3>;
    GPDMA2_CHANNEL4 => dma::InterruptHandler<stm_peripherals::GPDMA2_CH4>;
    GPDMA2_CHANNEL5 => dma::InterruptHandler<stm_peripherals::GPDMA2_CH5>;
    GPDMA2_CHANNEL6 => dma::InterruptHandler<stm_peripherals::GPDMA2_CH6>;
    GPDMA2_CHANNEL7 => dma::InterruptHandler<stm_peripherals::GPDMA2_CH7>;
});

#[derive(Debug, defmt::Format)]
pub enum HardwareError {}

#[druzhba_macros::module(error = HardwareError)]
pub struct Hardware {
    #[submodule]
    pub control_board: ControlBoard,
    #[submodule]
    pub main_board: MainBoard,
    #[submodule]
    pub peripherals: Peripherals,
}

impl Hardware {
    pub async fn new(spawner: SendSpawner, usb_spawner: embassy_executor::Spawner) -> Self {
        let mut config = StmConfig::default();

        config.rcc.hse = Some(Hse {
            freq: Hertz(16_000_000),
            mode: HseMode::Oscillator,
        });
        config.rcc.pll1 = Some(Pll {
            source: PllSource::Hse,
            prediv: PllPreDiv::Div4,
            mul: PllMul::Mul125,
            divp: Some(PllDiv::Div2),
            divq: Some(PllDiv::Div2),
            divr: None,
        });
        config.rcc.pll2 = Some(Pll {
            source: PllSource::Hse,
            prediv: PllPreDiv::Div4,
            mul: PllMul::Mul128,
            divp: Some(PllDiv::Div8),
            divq: None,
            divr: None,
        });
        config.rcc.mux.spi1sel = mux::Spi1sel::Pll2P;
        // config.rcc.mux.spi2sel = mux::Spi2sel::Pll2P;
        config.rcc.mux.sai1sel = mux::Saisel::Pll1Q;
        config.rcc.hsi48 = Some(Hsi48Config {
            sync_from_usb: true,
        });
        config.rcc.mux.usbsel = mux::Usbsel::Hsi48;
        config.rcc.sys = Sysclk::Pll1P;
        config.rcc.voltage_scale = VoltageScale::Scale0;
        config.rcc.ahb_pre = AHBPrescaler::Div1;
        config.rcc.apb1_pre = APBPrescaler::Div1;
        config.rcc.apb2_pre = APBPrescaler::Div1;
        config.rcc.apb3_pre = APBPrescaler::Div1;

        // config.rcc.ls = LsConfig {
        //     rtc: RtcClockSource::Lse,
        //     lse: Some(LseConfig {
        //         frequency: Hertz(32_768),
        //         mode: LseMode::Oscillator(LseDrive::High),
        //     }),
        //     lsi: false,
        //     enable_backup_sram: true,
        // });
        crate::fw_update::sticky_mark(10);
        let p = embassy_stm32::init(config);
        crate::fw_update::sticky_mark(11);

        crate::fw_update::init_flash(p.FLASH);
        crate::fw_update::sticky_mark(12);

        let cordic = cordic_math::init_global(p.CORDIC);
        crate::fw_update::sticky_mark(13);

        // Under SWAP=1, full app task spawn currently panics; keep USB bring-up path.
        if crate::fw_update::banks_swapped() {
            crate::fw_update::sticky_mark(1310);
        } else {
            AppSubsystem::init_subsystem(spawner.clone(), cordic, p.FMAC);
        }
        crate::fw_update::sticky_mark(14);

        let _swo_pin = p.PB3;

        let irqs = Irqs;
        let i2c_map = I2cMap::new();
        crate::fw_update::sticky_mark(15);

        let control_board = ControlBoard::new(
            spawner.clone(),
            usb_spawner,
            i2c_map.control_board,
            p.PD14,
            p.PD15,
            p.I2C3,
            p.PC9,
            p.PA8,
            p.GPDMA2_CH6,
            p.GPDMA2_CH7,
            irqs,
            p.SPI2,
            p.PB15,
            p.PA3,
            p.PA9,
            p.PC6,
            p.GPDMA2_CH0,
            p.UCPD1,
            p.PB13,
            p.PB14,
            p.GPDMA1_CH6,
            p.GPDMA1_CH7,
            p.PA15,
            p.TIM4,
            p.PB6,
            p.RTC,
            p.IWDG,
            p.PD0,
            p.PD1,
            p.PA10,
            p.USB,
            p.PA12,
            p.PA11,
            irqs,
        )
        .await;
        crate::fw_update::sticky_mark(16);

        let mut main_board = MainBoard::new(
            i2c_map.main,
            irqs,
            p.I2C4,
            p.PD13,
            p.PD12,
            p.GPDMA1_CH0,
            p.GPDMA1_CH1,
            p.SAI2,
            p.PE12,
            p.PD11,
            p.PE11,
            p.PE13,
            p.PE14,
            p.GPDMA1_CH2,
            p.GPDMA1_CH3,
        );

        main_board.init_audio_sai(spawner.clone());

        FrontPanelSubsystem::init_subsystem(
            spawner.clone(),
            p.SPI1,
            p.PB5,
            p.PB4,
            p.PA5,
            p.GPDMA1_CH4,
            p.GPDMA1_CH5,
            p.PA4,
            p.PC13,
            p.EXTI13,
            irqs,
            p.SAI1,
            p.PE5,
            p.PE6,
            p.PE3,
            p.PE4,
            p.PE2,
            p.GPDMA2_CH2,
            p.GPDMA2_CH1,
        )
        .await;
        FRONT_PANEL_READY.signal(());

        let peripherals_i2c_mutex = {
            use common::PlatformMutex;
            use embassy_stm32::i2c::{self, mode as i2c_mode, I2c};
            use embassy_stm32::mode;
            use embassy_sync::mutex::Mutex;
            use static_cell::StaticCell;

            static I2C2_BUS: StaticCell<
                Mutex<PlatformMutex, I2c<'static, mode::Async, i2c_mode::Master>>,
            > = StaticCell::new();

            let i2c_config = i2c::Config::default();
            let i2c2 = I2c::new(
                p.I2C2,
                p.PB10,
                p.PB12,
                p.GPDMA2_CH4,
                p.GPDMA2_CH5,
                irqs,
                i2c_config,
            );
            I2C2_BUS.init(Mutex::new(i2c2))
        };

        let peripherals: Peripherals = Peripherals::new(peripherals_i2c_mutex, i2c_map.peripherals, cordic);

        Hardware {
            control_board,
            main_board,
            peripherals,
        }
    }
}

#[cfg(target_os = "none")]
pub fn start_app_executor() -> SendSpawner {
    let irq = interrupt::EXTI14;
    irq.set_priority(Priority::P3);
    EXECUTOR_HIGH.start(irq)
}
