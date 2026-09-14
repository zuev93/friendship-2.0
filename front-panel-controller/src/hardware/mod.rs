pub mod buffered_display;
mod button;
pub mod display;
mod encoder;
pub mod icom_up_down;
mod led;
mod spi_link;
mod wm8940;

pub use button::*;
pub use display::*;
pub use encoder::*;
pub use icom_up_down::{IcomUpDownSense, ICOM_UP_DOWN_BTN_ID};
pub type IcomUpDown = IcomUpDownSense<embassy_stm32::Peri<'static, stm_peripherals::PA7>>;
pub use led::*;
pub use spi_link::*;

use druzhba_common::drivers::wm8940::Wm8940;
use embassy_executor::{InterruptExecutor, SendSpawner};
use embassy_stm32::{
    bind_interrupts, dma,
    exti::{self, ExtiInput},
    gpio::{Input, Level, Output, Pull, Speed},
    i2c::{self, I2c},
    interrupt::{self, typelevel as irqs, InterruptExt, Priority},
    mode::{ Async},
    peripherals::{self as stm_peripherals},
    timer::qei::Qei,
    Config,
};
use embassy_stm32::rcc::{
    mux, AHBPrescaler, APBPrescaler, Hse, HseMode, Pll, PllDiv, PllMul, PllPreDiv, PllSource,
    Sysclk, VoltageScale,
};
use embassy_stm32::time::Hertz;

bind_interrupts!(pub struct Irqs {
   EXTI0 => exti::InterruptHandler<irqs::EXTI0>;
   EXTI1 => exti::InterruptHandler<irqs::EXTI1>;
   EXTI2 => exti::InterruptHandler<irqs::EXTI2>;
   EXTI3 => exti::InterruptHandler<irqs::EXTI3>;
   EXTI4 => exti::InterruptHandler<irqs::EXTI4>;
   EXTI5 => exti::InterruptHandler<irqs::EXTI5>;
   EXTI6 => exti::InterruptHandler<irqs::EXTI6>;
   EXTI7 => exti::InterruptHandler<irqs::EXTI7>;
   EXTI8 => exti::InterruptHandler<irqs::EXTI8>;
   EXTI9 => exti::InterruptHandler<irqs::EXTI9>;
   EXTI10 => exti::InterruptHandler<irqs::EXTI10>;
   EXTI11 => exti::InterruptHandler<irqs::EXTI11>;
   EXTI14 => exti::InterruptHandler<irqs::EXTI14>;
   EXTI15 => exti::InterruptHandler<irqs::EXTI15>;
   I2C1_EV => i2c::EventInterruptHandler<stm_peripherals::I2C1>;
   I2C1_ER => i2c::ErrorInterruptHandler<stm_peripherals::I2C1>;
    GPDMA1_CHANNEL0 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH0>;
    GPDMA1_CHANNEL1 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH1>;
    GPDMA1_CHANNEL2 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH2>;
    GPDMA1_CHANNEL3 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH3>;
    GPDMA1_CHANNEL4 => dma::InterruptHandler<stm_peripherals::GPDMA1_CH4>;
});

use core::sync::atomic::{AtomicU32, Ordering};
static EXECUTOR_HIGH: InterruptExecutor = InterruptExecutor::new();
static EXECUTOR_UI: InterruptExecutor = InterruptExecutor::new();

static BUSY_NESTING: AtomicU32 = AtomicU32::new(0);
pub static BUSY_CYCLES: AtomicU32 = AtomicU32::new(0);
static TOTAL_START: AtomicU32 = AtomicU32::new(0);

pub const CPU_MHZ: u32 = 250;

#[cortex_m_rt::interrupt]
unsafe fn EXTI13() {
    let start = cortex_m::peripheral::DWT::cycle_count();
    if BUSY_NESTING.fetch_add(1, Ordering::Relaxed) == 0 {
        TOTAL_START.store(start, Ordering::Relaxed);
    }
    EXECUTOR_HIGH.on_interrupt();
    if BUSY_NESTING.fetch_sub(1, Ordering::Relaxed) == 1 {
        let end = cortex_m::peripheral::DWT::cycle_count();
        let total_start = TOTAL_START.load(Ordering::Relaxed);
        BUSY_CYCLES.fetch_add(end.wrapping_sub(total_start), Ordering::Relaxed);
    }
}

#[cortex_m_rt::interrupt]
unsafe fn EXTI12() {
    let start = cortex_m::peripheral::DWT::cycle_count();
    if BUSY_NESTING.fetch_add(1, Ordering::Relaxed) == 0 {
        TOTAL_START.store(start, Ordering::Relaxed);
    }
    EXECUTOR_UI.on_interrupt();
    if BUSY_NESTING.fetch_sub(1, Ordering::Relaxed) == 1 {
        let end = cortex_m::peripheral::DWT::cycle_count();
        let total_start = TOTAL_START.load(Ordering::Relaxed);
        BUSY_CYCLES.fetch_add(end.wrapping_sub(total_start), Ordering::Relaxed);
    }
}

pub struct Hardware {
    pub qei_encoders: QeiEncoders,
    pub software_encoders: SoftwareEncoders,
    pub buttons: Buttons,
    pub icom_up_down: IcomUpDown,
    pub leds: Leds,
    pub spi_link: SpiLink,
    pub headphones_detect: ExtiInput<'static, Async>,
    pub displays: &'static Displays,
    pub spawner_high: SendSpawner,
    pub spawner_ui: SendSpawner,
    pub wm8940: Wm8940<I2c<'static, Async, i2c::Master>>,
}

pub fn init() -> Hardware {
    let mut config = Config::default();
    config.rcc.hse = Some(Hse {
        freq: Hertz(16_000_000),
        mode: HseMode::Oscillator,
    });
    config.rcc.pll1 = Some(Pll {
        source: PllSource::Hse,
        prediv: PllPreDiv::Div4,
        mul: PllMul::Mul125,
        divp: Some(PllDiv::Div2), // 250MHz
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
    config.rcc.mux.spi2sel = mux::Spi2sel::Pll2P;
    config.rcc.sys = Sysclk::Pll1P;
    config.rcc.voltage_scale = VoltageScale::Scale0;
    config.rcc.ahb_pre = AHBPrescaler::Div1;
    config.rcc.apb1_pre = APBPrescaler::Div1;
    config.rcc.apb2_pre = APBPrescaler::Div1;
    config.rcc.apb3_pre = APBPrescaler::Div1;

    let p = embassy_stm32::init(config);

    unsafe {
        let mut cp = cortex_m::Peripherals::steal();
        cp.DCB.enable_trace();
        cp.DWT.enable_cycle_counter();
    }

    let irq = interrupt::EXTI13;
    irq.set_priority(Priority::P3);
    let spawner_high = EXECUTOR_HIGH.start(irq);

    let irq_ui = interrupt::EXTI12;
    irq_ui.set_priority(Priority::P4);
    let spawner_ui = EXECUTOR_UI.start(irq_ui);

    let irqs = Irqs;

    Hardware {
        qei_encoders: QeiEncoders {
            encoders: [
                {
                    let e = QeiEncoder::Tim1(Qei::new(p.TIM1, p.PA8, p.PA9, QeiSetup::config()));
                    e.apply_input_filter();
                    Some(e)
                }, // 2
                {
                    let e = QeiEncoder::Tim4(Qei::new(p.TIM4, p.PD13, p.PD12, QeiSetup::config()));
                    e.apply_input_filter();
                    Some(e)
                }, // 5.1
                {
                    let e = QeiEncoder::Tim3(Qei::new(p.TIM3, p.PC6, p.PC7, QeiSetup::config()));
                    e.apply_input_filter();
                    Some(e)
                }, // 5.2
            ],
        },
        software_encoders: SoftwareEncoders {
            encoders: [
                Some(SoftwareEncoder {
                    channel_a: Input::new(p.PA15, Pull::None),
                    channel_b: Input::new(p.PC10, Pull::None),
                }), // 1.1
                Some(SoftwareEncoder {
                    channel_a: Input::new(p.PD3, Pull::None),
                    channel_b: Input::new(p.PD4, Pull::None),
                }), // 3.2
                Some(SoftwareEncoder {
                    channel_a: Input::new(p.PD1, Pull::None),
                    channel_b: Input::new(p.PD2, Pull::None),
                }), // 4.1
                Some(SoftwareEncoder {
                    channel_a: Input::new(p.PC11, Pull::Up),
                    channel_b: Input::new(p.PC12, Pull::Up),
                }), // 4.2
                Some(SoftwareEncoder {
                    channel_a: Input::new(p.PA11, Pull::None),
                    channel_b: Input::new(p.PA10, Pull::None),
                }), // 1.2
                Some(SoftwareEncoder {
                    channel_a: Input::new(p.PE5, Pull::None),
                    channel_b: Input::new(p.PE6, Pull::None),
                }), // 3.1
            ],
        },
        buttons: Buttons {
            buttons: [
                Button::new(Input::new(p.PE4, Pull::Up)),  //1
                Button::new(Input::new(p.PE3, Pull::Up)),  //2
                Button::new(Input::new(p.PE2, Pull::Up)),  //3
                Button::new(Input::new(p.PE9, Pull::Up)),  //4я
                Button::new(Input::new(p.PB14, Pull::Up)), //5
                Button::new(Input::new(p.PD14, Pull::Up)), //6
                Button::new(Input::new(p.PD9, Pull::Up)),  // 7
                Button::new(Input::new(p.PD5, Pull::Up)),  // encoder 1
                Button::new(Input::new(p.PD0, Pull::Up)),  // encoder 2
                Button::new(Input::new(p.PA12, Pull::Up)), // encoder 3
                Button::new(Input::new(p.PC8, Pull::Up)),  // encoder 4
                Button::new(Input::new(p.PC9, Pull::Up)),  // encoder 5
                Button::new(Input::new(p.PB4, Pull::Up)),  // 12 ptt
                Button::new(Input::new(p.PB8, Pull::Up)),  // 13 sql
            ],
        },
        icom_up_down: IcomUpDownSense::new(p.ADC1, p.PA7),
        leds: Leds {
            leds: [
                Led::new(p.PA1, p.PA2),   // 1
                Led::new(p.PC2, p.PC3),   // 2
                Led::new(p.PC13, p.PC0),  // 3
                Led::new(p.PB12, p.PE10), // 4
                Led::new(p.PB15, p.PB13), // 5
                Led::new(p.PD15, p.PD11), // 6
                Led::new(p.PD10, p.PD8),  // 7
            ],
        },
        headphones_detect: ExtiInput::new(p.PE0, p.EXTI0, Pull::Up, Irqs),
        wm8940: wm8940::new_wm8940(p.I2C1, p.PB6, p.PB7, p.GPDMA1_CH0, p.GPDMA1_CH1),
        spi_link: SpiLink::new(
            p.SPI1,
            p.PA5,
            p.PB5,
            p.PA6,
            p.PA4,
            p.GPDMA1_CH3,
            p.GPDMA1_CH4,
            Output::new(p.PB1, Level::Low, Speed::High),
            irqs,
        ),
        displays: Displays::new(
            p.SPI2,
            p.PB10,
            p.PC1,
            p.GPDMA1_CH2,
            p.PE8,
            p.PE13,
            p.PE14,
            p.PE15,
            p.PE12,
            p.TIM2,
            p.PA0,
            irqs,
        )
        .leak(),
        spawner_high,
        spawner_ui,
    }
}
