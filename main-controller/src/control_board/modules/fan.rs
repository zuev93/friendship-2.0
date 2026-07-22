use embassy_stm32::gpio::OutputType;
use embassy_stm32::peripherals::TIM4;
use embassy_stm32::time::Hertz;
use embassy_stm32::timer::low_level::CountingMode;
use embassy_stm32::timer::simple_pwm::{PwmPin, SimplePwm};
use embassy_stm32::timer::{Ch1, Channel, TimerPin};
use embassy_stm32::Peri;

use crate::app::events::PA_TEMPERATURES;
use crate::app::types::PaTemperatures;

const FAN_PWM_FREQ: Hertz = Hertz(25_000);

const TEMP_FAN_OFF_C: i16 = 35;
const TEMP_FAN_MIN_C: i16 = 40;
const TEMP_FAN_MAX_C: i16 = 65;

const DUTY_MIN: u8 = 30;
const DUTY_MAX: u8 = 100;

#[derive(Debug, defmt::Format)]
pub enum FanError {}

#[druzhba_macros::module(error = FanError)]
pub struct Fan {
    pwm: SimplePwm<'static, TIM4>,
    running: bool,

    #[dep(PA_TEMPERATURES)]
    temps: PaTemperatures,
}

impl Fan {
    pub fn new(tim: Peri<'static, TIM4>, pin: Peri<'static, impl TimerPin<TIM4, Ch1>>) -> Self {
        let ch1_pin = PwmPin::new(pin, OutputType::PushPull);
        let pwm = SimplePwm::new(
            tim,
            Some(ch1_pin),
            None,
            None,
            None,
            FAN_PWM_FREQ,
            CountingMode::EdgeAlignedUp,
        );
        Self {
            pwm,
            running: false,
            temps: PaTemperatures {
                driver_c: 0,
                final_c: 0,
            },
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        _mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, Self>,
        _spawner: embassy_executor::SendSpawner,
    ) {
    }

    async fn init(&mut self) -> Result<(), FanError> {
        self.apply_temps(0, 0);
        Ok(())
    }



    async fn update(&mut self, _change: FanDepChange) -> Result<(), FanError> {
        self.apply_temps(self.temps.driver_c, self.temps.final_c);
        Ok(())
    }

    fn apply_temps(&mut self, driver_c: i16, final_c: i16) {
        let worst = driver_c.max(final_c);
        let percent = self.compute_duty(worst);

        if percent == 0 {
            let mut ch = self.pwm.channel(Channel::Ch1);
            ch.set_duty_cycle_percent(0);
            ch.disable();
            self.running = false;
        } else {
            let mut ch = self.pwm.channel(Channel::Ch1);
            ch.set_duty_cycle_percent(percent);
            if !self.running {
                ch.enable();
                self.running = true;
            }
        }
    }

    fn compute_duty(&self, temp_c: i16) -> u8 {
        if temp_c < TEMP_FAN_OFF_C {
            return 0;
        }
        if temp_c < TEMP_FAN_MIN_C {
            if self.running {
                return DUTY_MIN;
            }
            return 0;
        }
        if temp_c >= TEMP_FAN_MAX_C {
            return DUTY_MAX;
        }
        let range = (TEMP_FAN_MAX_C - TEMP_FAN_MIN_C) as u32;
        let above = (temp_c - TEMP_FAN_MIN_C) as u32;
        let duty_range = (DUTY_MAX - DUTY_MIN) as u32;
        DUTY_MIN + (above * duty_range / range) as u8
    }
}
