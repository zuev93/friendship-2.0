use embassy_stm32::gpio::Input;
use embassy_stm32::pac;
use embassy_stm32::pac::timer::vals::{Ckd, FilterValue};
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

    pub fn apply_input_filter(&self) {
        match self {
            QeiEncoder::Tim1(_) => {
                pac::TIM1.cr1().modify(|w| w.set_ckd(Ckd::Div4));
                pac::TIM1.ccmr_input(0).modify(|w| {
                    w.set_icf(0, FilterValue::FdtsDiv32N8);
                    w.set_icf(1, FilterValue::FdtsDiv32N8);
                });
            }
            QeiEncoder::Tim3(_) => {
                pac::TIM3.cr1().modify(|w| w.set_ckd(Ckd::Div4));
                pac::TIM3.ccmr_input(0).modify(|w| {
                    w.set_icf(0, FilterValue::FdtsDiv32N8);
                    w.set_icf(1, FilterValue::FdtsDiv32N8);
                });
            }
            QeiEncoder::Tim4(_) => {
                pac::TIM4.cr1().modify(|w| w.set_ckd(Ckd::Div4));
                pac::TIM4.ccmr_input(0).modify(|w| {
                    w.set_icf(0, FilterValue::FdtsDiv32N8);
                    w.set_icf(1, FilterValue::FdtsDiv32N8);
                });
            }
        }
    }
}

impl QeiSetup {
    pub fn config() -> QeiConfig {
        let mut cfg = QeiConfig::default();
        cfg.ch1_pull = embassy_stm32::gpio::Pull::None;
        cfg.ch2_pull = embassy_stm32::gpio::Pull::None;
        cfg.mode = QeiMode::Mode2;
        cfg
    }
}

pub struct QeiSetup;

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
