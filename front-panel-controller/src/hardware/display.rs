use druzhba_common::{
    drivers::st7789::{Rotation, ST7789},
    error, PlatformMutex,
};
use embassy_stm32::{
    gpio::{Level, Output, OutputType, Pin, Speed},
    interrupt::typelevel::Binding,
    mode,
    peripherals::*,
    spi::{self, MosiPin, RxDma, SckPin, Spi, TxDma},
    time::Hertz,
    timer::{
        low_level::CountingMode,
        simple_pwm::{PwmPin, SimplePwm},
        Ch1, Channel, TimerPin,
    },
    Peri,
};
use embassy_sync::mutex::Mutex;
use embassy_time::Timer;
use static_cell::StaticCell;

use super::buffered_display::{BufferedDisplay, BUFFER_SIZE};
use crate::hardware::Irqs;

#[link_section = ".display1"]
static mut FB1: [[u8; BUFFER_SIZE]; 2] = [[0u8; BUFFER_SIZE]; 2];

#[link_section = ".display2"]
static mut FB2: [[u8; BUFFER_SIZE]; 2] = [[0u8; BUFFER_SIZE]; 2];

#[link_section = ".display3"]
static mut FB3: [[u8; BUFFER_SIZE]; 2] = [[0u8; BUFFER_SIZE]; 2];

const DISPLAY_SPI_FREQUENCY: Hertz = Hertz(15_000_000);
const BACKLIGHT_PWM_FREQ: Hertz = Hertz(1_000);
const DISPLAY_RESET_DELAY_MS: u64 = 10;

pub struct Display {
    pub driver:
        ST7789<Spi<'static, mode::Async, spi::mode::Master>, Output<'static>, Output<'static>>,
    pub fb: BufferedDisplay,
    index: usize,
}

impl Display {
    fn new(
        driver: ST7789<
            Spi<'static, mode::Async, spi::mode::Master>,
            Output<'static>,
            Output<'static>,
        >,
        fb: BufferedDisplay,
        index: usize,
    ) -> Self {
        Self { driver, fb, index }
    }

    pub fn count_frame(&self) {
        druzhba_front_panel_controller::state::fps::increment(self.index);
    }
}

pub struct Displays {
    pub displays: [Display; 3],
    reset: Output<'static>,
    backlight: SimplePwm<'static, TIM2>,
}

impl Displays {
    pub fn as_mutex(self) -> &'static Mutex<PlatformMutex, Self> {
        static DISPLAYS_MUTEX: StaticCell<Mutex<PlatformMutex, Displays>> = StaticCell::new();
        DISPLAYS_MUTEX.init(Mutex::new(self))
    }

    pub fn new<T: spi::Instance, D1: TxDma<T>>(
        spi2: Peri<'static, T>,
        sck: Peri<'static, impl SckPin<T>>,
        mosi: Peri<'static, impl MosiPin<T>>,
        tx_dma: Peri<'static, D1>,
        dc_pin: Peri<'static, impl Pin>,
        cs1_pin: Peri<'static, impl Pin>,
        cs2_pin: Peri<'static, impl Pin>,
        cs3_pin: Peri<'static, impl Pin>,
        reset_pin: Peri<'static, impl Pin>,
        backlight_tim: Peri<'static, TIM2>,
        backlight_pin: Peri<'static, impl TimerPin<TIM2, Ch1>>,
        irqs: impl Binding<D1::Interrupt, embassy_stm32::dma::InterruptHandler<D1>> + 'static,
    ) -> Self {
        let mut spi_config = spi::Config::default();
        spi_config.frequency = DISPLAY_SPI_FREQUENCY;

        let spi2 = Spi::new_txonly(spi2, sck, mosi, tx_dma, irqs, spi_config);

        let spi2_mutex: &'static Mutex<
            PlatformMutex,
            Spi<'static, mode::Async, spi::mode::Master>,
        > = {
            static SPI2_MUTEX: StaticCell<
                Mutex<PlatformMutex, Spi<'static, mode::Async, spi::mode::Master>>,
            > = StaticCell::new();
            SPI2_MUTEX.init(Mutex::new(spi2))
        };

        let dc = Output::new(dc_pin, Level::Low, Speed::VeryHigh);
        let dc_mutex: &'static Mutex<PlatformMutex, Output<'static>> = {
            static DC_MUTEX: StaticCell<Mutex<PlatformMutex, Output<'static>>> = StaticCell::new();
            DC_MUTEX.init(Mutex::new(dc))
        };

        let cs1 = Output::new(cs1_pin, Level::High, Speed::VeryHigh);
        let cs2 = Output::new(cs2_pin, Level::High, Speed::VeryHigh);
        let cs3 = Output::new(cs3_pin, Level::High, Speed::VeryHigh);
        let reset = Output::new(reset_pin, Level::High, Speed::VeryHigh);

        let bl_pin = PwmPin::new(backlight_pin, OutputType::PushPull);
        let backlight = SimplePwm::new(
            backlight_tim,
            Some(bl_pin),
            None,
            None,
            None,
            BACKLIGHT_PWM_FREQ,
            CountingMode::EdgeAlignedUp,
        );

        let display1 = Display::new(
            ST7789::new(spi2_mutex, dc_mutex, cs1, Rotation::Landscape270),
            BufferedDisplay::new(unsafe { &mut *core::ptr::addr_of_mut!(FB1) }),
            0,
        );
        let display2 = Display::new(
            ST7789::new(spi2_mutex, dc_mutex, cs2, Rotation::Landscape270),
            BufferedDisplay::new(unsafe { &mut *core::ptr::addr_of_mut!(FB2) }),
            1,
        );
        let display3 = Display::new(
            ST7789::new(spi2_mutex, dc_mutex, cs3, Rotation::Landscape270),
            BufferedDisplay::new(unsafe { &mut *core::ptr::addr_of_mut!(FB3) }),
            2,
        );

        Self {
            displays: [display1, display2, display3],
            reset,
            backlight,
        }
    }

    pub fn set_brightness(&mut self, percent: u8) {
        let percent = percent.min(100);
        if percent == 0 {
            self.backlight.channel(Channel::Ch1).disable();
        } else {
            let mut ch = self.backlight.channel(Channel::Ch1);
            ch.set_duty_cycle_percent(percent);
            ch.enable();
        }
    }

    pub async fn flush_all(&mut self) {
        for display in &mut self.displays {
            let front = display.fb.swap();
            let _ = display.driver.draw(front).await;
        }
    }

    pub async fn init(&mut self) {
        self.reset.set_low();
        Timer::after_millis(DISPLAY_RESET_DELAY_MS).await;
        self.reset.set_high();
        Timer::after_millis(DISPLAY_RESET_DELAY_MS).await;

        for (i, display) in self.displays.iter_mut().enumerate() {
            if let Err(_) = display.driver.init().await {
                let msg = match i {
                    0 => "Display 1 init failed",
                    1 => "Display 2 init failed",
                    _ => "Display 3 init failed",
                };
                error::error(msg).await;
            }
        }

        self.set_brightness(50);
    }
}
