use embassy_stm32::exti::ExtiInput;
use embassy_stm32::gpio::Input;
use embassy_stm32::mode::Async;
use embassy_stm32::timer::qei::{Config as QeiConfig, Qei, QeiMode};

pub enum QeiEncoder {
    Tim1(Qei<'static, embassy_stm32::peripherals::TIM1>),
    Tim3(Qei<'static, embassy_stm32::peripherals::TIM3>),
    Tim4(Qei<'static, embassy_stm32::peripherals::TIM4>),
}

impl QeiEncoder {
    pub fn count(&self) -> u16 {
        match self {
            QeiEncoder::Tim1(q) => q.count(),
            QeiEncoder::Tim3(q) => q.count(),
            QeiEncoder::Tim4(q) => q.count(),
        }
    }
}

pub fn qei_config() -> QeiConfig {
    let mut cfg = QeiConfig::default();
    cfg.ch1_pull = embassy_stm32::gpio::Pull::None;
    cfg.ch2_pull = embassy_stm32::gpio::Pull::None;
    cfg.mode = QeiMode::Mode3;
    cfg
}

pub struct SoftwareEncoder {
    pub channel_a: Input<'static>,
    pub channel_b: Input<'static>,
}

pub struct QeiEncoders {
    pub encoders: [Option<QeiEncoder>; 3],
}

pub struct SoftwareEncoders {
    pub encoders: [Option<SoftwareEncoder>; 6],
}
