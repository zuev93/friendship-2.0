use druzhba_common::protocol_types::ButtonState;
use embassy_stm32::adc::{Adc, AdcChannel, SampleTime};
use embassy_stm32::peripherals::ADC1;
use embassy_stm32::Peri;

pub const ICOM_UP_DOWN_BTN_ID: u8 = 14;

const SAMPLE_TIME: SampleTime = SampleTime::Cycles245;

const RAW_UP_MAX: u16 = 100;
const RAW_DOWN_MAX: u16 = 600;
const RAW_OPEN_MIN: u16 = 2800;

pub struct IcomUpDownSense<P>
where
    P: AdcChannel<ADC1>,
{
    adc: Adc<'static, ADC1>,
    pin: P,
    stable: ButtonState,
    counter: u8,
}

impl<P> IcomUpDownSense<P>
where
    P: AdcChannel<ADC1>,
{
    pub fn new(adc: Peri<'static, ADC1>, pin: P) -> Self {
        Self {
            adc: Adc::new(adc),
            pin,
            stable: ButtonState::Released,
            counter: 0,
        }
    }

    pub fn poll(&mut self, debounce: u8) -> Option<ButtonState> {
        let raw = self.adc.blocking_read(&mut self.pin, SAMPLE_TIME);
        let level = Self::classify(raw);
        let Some(level) = level else {
            self.counter = 0;
            return None;
        };

        if level == self.stable {
            self.counter = 0;
            return None;
        }

        self.counter = self.counter.saturating_add(1);
        if self.counter < debounce {
            return None;
        }

        self.counter = 0;
        self.stable = level;
        Some(level)
    }

    fn classify(raw: u16) -> Option<ButtonState> {
        if raw >= RAW_OPEN_MIN {
            Some(ButtonState::Released)
        } else if raw <= RAW_UP_MAX {
            Some(ButtonState::PressedUp)
        } else if raw <= RAW_DOWN_MAX {
            Some(ButtonState::PressedDown)
        } else {
            None
        }
    }
}
