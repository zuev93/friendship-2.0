use embassy_executor::Spawner;
use embassy_stm32::exti::{self};
use embassy_stm32::gpio::{Level, Output, Speed};
use embassy_stm32::{
    bind_interrupts, dma,
    i2c::{self},
    interrupt::typelevel as irq_types,
    peripherals as stm_peripherals,
    spi::{self},
    ucpd, usb, Config as StmConfig,
};

use embassy_stm32::rcc::{
    mux, AHBPrescaler, APBPrescaler, Hse, HseMode, Hsi48Config, LsConfig, LseConfig, LseDrive,
    LseMode, Pll, PllDiv, PllMul, PllPreDiv, PllSource, RtcClockSource, Sysclk, VoltageScale,
};
use embassy_stm32::time::Hertz;
use embassy_time::Timer;

use crate::{
    app::events::{FRONT_PANEL_READY, MAIN_BOARD_READY, MODE_CMD, PERIPHERALS_READY},
    app::tasks::arbiters::mode::ModeCommand,
    app::{cordic_math, AppSubsystem},
    control_board::control_board_subsystem::ControlBoardSybstem,
    front_panel::FrontPanelSubsystem,
    i2c_map::I2cMap,
    main_board::MainBoardSubsystem,
    peripherals::peripherals_subsystem::PeripheralsSubsystem,
};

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

pub struct Hardware {}

impl Hardware {
    pub async fn init_subsystem(spawner: Spawner) {
        let mut config = StmConfig::default();
        // config.enable_ucpd1_dead_battery = true;

        config.rcc.hse = Some(Hse {
            freq: Hertz(16_000_000),
            mode: HseMode::Oscillator,
        });
        config.rcc.pll1 = Some(Pll {
            source: PllSource::Hse,
            prediv: PllPreDiv::Div4,
            mul: PllMul::Mul125,
            divp: Some(PllDiv::Div2),
            divq: None,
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
        // config.rcc.mux.sai1sel = mux::Saisel::Pll1P;
        config.rcc.sys = Sysclk::Pll1P;
        config.rcc.voltage_scale = VoltageScale::Scale0;
        config.rcc.ahb_pre = AHBPrescaler::Div1;
        config.rcc.apb1_pre = APBPrescaler::Div1;
        config.rcc.apb2_pre = APBPrescaler::Div1;
        config.rcc.apb3_pre = APBPrescaler::Div1;

        // config.rcc.hsi48 = Some(Hsi48Config {
        //     sync_from_usb: false,
        // });
        // config.rcc.ls = LsConfig {
        //     rtc: RtcClockSource::Lse,
        //     lse: Some(LseConfig {
        //         frequency: Hertz(32_768),
        //         mode: LseMode::Oscillator(LseDrive::High),
        //     }),
        //     lsi: false,
        //     enable_backup_sram: true,
        // };
        let p = embassy_stm32::init(config);

        let cordic = cordic_math::init_global(p.CORDIC);

        AppSubsystem::init_subsystem(spawner, cordic, p.FMAC);

        let _swo_pin = p.PB3;

        let irqs = Irqs;
        let i2c_map = I2cMap::new();

        ControlBoardSybstem::init_subsystem(
            spawner,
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

        // MainBoardSubsystem::init_subsystem(
        //     spawner,
        //     i2c_map.main,
        //     irqs,
        //     p.I2C4,
        //     p.PD13,
        //     p.PD12,
        //     p.GPDMA1_CH0,
        //     p.GPDMA1_CH1,
        //     p.SAI2,
        //     p.PE12,
        //     p.PD11,
        //     p.PE11,
        //     p.PE13,
        //     p.PE14,
        //     p.GPDMA1_CH2,
        //     p.GPDMA1_CH3,
        // )
        // .await;
        MAIN_BOARD_READY.signal(());

        FrontPanelSubsystem::init_subsystem(
            spawner,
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

        // // PeripheralsSubsystem::init_subsystem(
        // //     spawner,
        // //     i2c_map.peripherals,
        // //     p.I2C2,
        // //     p.PB12,
        // //     p.PB10,
        // //     p.GPDMA2_CH4,
        // //     p.GPDMA2_CH5,
        // //     irqs,
        // //     cordic,
        // // );
        PERIPHERALS_READY.signal(());
    }
}
