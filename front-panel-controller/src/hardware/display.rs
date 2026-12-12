use core::sync::atomic::{AtomicBool, Ordering};

use druzhba_common::{
    drivers::st7789::{Error as St7789Error, Rotation, WindowWrite, ST7789},
    PlatformMutex,
};
use embassy_stm32::{
    gpio::{Level, Output, OutputType, Pin, Speed},
    interrupt::typelevel::Binding,
    mode,
    peripherals::*,
    spi::{self, MosiPin, SckPin, Spi, TxDma},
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

#[link_section = ".display1"]
static mut FB1: [[u8; BUFFER_SIZE]; 2] = [[0u8; BUFFER_SIZE]; 2];

#[link_section = ".display2"]
static mut FB2: [[u8; BUFFER_SIZE]; 2] = [[0u8; BUFFER_SIZE]; 2];

#[link_section = ".display3"]
static mut FB3: [[u8; BUFFER_SIZE]; 2] = [[0u8; BUFFER_SIZE]; 2];

// SPI2 kernel PLL2P=64 MHz; request 32_000_000 → embassy Div2 → real bus 32 MHz.
// Exceeds ST7789V TSCYCW 66 ns (ST7789V_v1.0 p.43); owner-approved out-of-spec experiment.
// Flip back to 16 MHz (Div4): Hertz(16_000_000).
const DISPLAY_SPI_FREQUENCY: Hertz = Hertz(32_000_000);
const BACKLIGHT_PWM_FREQ: Hertz = Hertz(1_000);
const DISPLAY_RESET_DELAY_MS: u64 = 10;

static DISPLAYS_READY: AtomicBool = AtomicBool::new(false);

pub fn displays_ready() -> bool {
    DISPLAYS_READY.load(Ordering::Acquire)
}

pub type DisplayDriver =
    ST7789<Spi<'static, mode::Async, spi::mode::Master>, Output<'static>, Output<'static>>;

pub struct Display {
    pub driver: DisplayDriver,
    pub fb: BufferedDisplay,
    index: usize,
}

impl Display {
    fn new(driver: DisplayDriver, fb: BufferedDisplay, index: usize) -> Self {
        Self { driver, fb, index }
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn count_frame(&self) {
        druzhba_front_panel_controller::state::fps::increment(self.index);
    }

    pub fn reset_spi_wait_us(&self) {
        self.driver.reset_spi_wait_us();
    }

    pub fn take_spi_wait_us(&self) -> u32 {
        self.driver.take_spi_wait_us()
    }

    pub async fn present_back(&mut self) -> bool {
        let ptr = self.fb.pixels() as *const [u8; BUFFER_SIZE];
        let pixels = unsafe { &*ptr };
        self.driver.draw(pixels).await.is_ok()
    }

    pub async fn present_region(&mut self, x: u16, y: u16, w: u16, h: u16) -> bool {
        self.present_fb_window(x, y, y, w, h).await
    }

    pub async fn present_regions(&mut self, regions: &[(u16, u16, u16, u16)]) -> bool {
        use super::buffered_display::{HEIGHT, WIDTH};

        if regions.is_empty() {
            return true;
        }

        const MAX_REGIONS: usize = 8;
        if regions.len() > MAX_REGIONS {
            return false;
        }

        let ptr = self.fb.pixels() as *const [u8; BUFFER_SIZE];
        let pixels = unsafe { &*ptr };

        let mut windows = [WindowWrite::EMPTY; MAX_REGIONS];
        let mut n = 0usize;
        for &(x, y, w, h) in regions {
            if w == 0 || h == 0 {
                continue;
            }
            if (x as usize) >= WIDTH
                || (y as usize) >= HEIGHT
                || (x as usize + w as usize) > WIDTH
                || (y as usize + h as usize) > HEIGHT
            {
                return false;
            }

            if x == 0 && w as usize == WIDTH {
                let start = y as usize * WIDTH * 2;
                let len = h as usize * WIDTH * 2;
                windows[n] = WindowWrite {
                    x,
                    y,
                    w,
                    h,
                    pixels: &pixels[start..start + len],
                    stride_bytes: w as usize * 2,
                };
            } else {
                let start = (y as usize * WIDTH + x as usize) * 2;
                let row_bytes = w as usize * 2;
                let last = start + (h as usize - 1) * WIDTH * 2 + row_bytes;
                windows[n] = WindowWrite {
                    x,
                    y,
                    w,
                    h,
                    pixels: &pixels[start..last],
                    stride_bytes: WIDTH * 2,
                };
            }
            n += 1;
        }

        self.driver.write_windows(&windows[..n]).await.is_ok()
    }

    pub async fn present_pixels(&mut self, x: u16, y: u16, w: u16, h: u16, pixels: &[u8]) -> bool {
        use super::buffered_display::{HEIGHT, WIDTH};

        if x as usize + w as usize > WIDTH
            || y as usize + h as usize > HEIGHT
            || pixels.len() != w as usize * h as usize * 2
        {
            return false;
        }
        self.driver.write_window(x, y, w, h, pixels).await.is_ok()
    }

    pub async fn present_fb_window(
        &mut self,
        x: u16,
        screen_y: u16,
        fb_y: u16,
        w: u16,
        h: u16,
    ) -> bool {
        use super::buffered_display::{HEIGHT, WIDTH};

        if w == 0 || h == 0 {
            return true;
        }
        if (x as usize) >= WIDTH
            || (screen_y as usize) >= HEIGHT
            || (fb_y as usize) >= HEIGHT
            || (x as usize + w as usize) > WIDTH
            || (screen_y as usize + h as usize) > HEIGHT
            || (fb_y as usize + h as usize) > HEIGHT
        {
            return false;
        }

        let ptr = self.fb.pixels() as *const [u8; BUFFER_SIZE];
        let pixels = unsafe { &*ptr };

        if x == 0 && w as usize == WIDTH {
            let start = fb_y as usize * WIDTH * 2;
            let len = h as usize * WIDTH * 2;
            return self
                .driver
                .write_window(x, screen_y, w, h, &pixels[start..start + len])
                .await
                .is_ok();
        }

        let start = (fb_y as usize * WIDTH + x as usize) * 2;
        let row_bytes = w as usize * 2;
        let last = start + (h as usize - 1) * WIDTH * 2 + row_bytes;
        self.driver
            .write_window_rows(x, screen_y, w, h, &pixels[start..last], WIDTH * 2)
            .await
            .is_ok()
    }
}

pub type DisplaySlot = Mutex<PlatformMutex, Display>;

struct DisplayControl {
    reset: Output<'static>,
    backlight: SimplePwm<'static, TIM2>,
}

pub struct Displays {
    slots: [&'static DisplaySlot; 3],
    control: &'static Mutex<PlatformMutex, DisplayControl>,
}

impl Displays {
    pub fn slot(&self, index: usize) -> &'static DisplaySlot {
        self.slots[index]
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

        let cs1 = Output::new(cs1_pin, Level::Low, Speed::VeryHigh);
        let cs2 = Output::new(cs2_pin, Level::Low, Speed::VeryHigh);
        let cs3 = Output::new(cs3_pin, Level::Low, Speed::VeryHigh);
        let reset = Output::new(reset_pin, Level::Low, Speed::VeryHigh);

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

        let display0 = Display::new(
            ST7789::new(spi2_mutex, dc_mutex, cs1, Rotation::Landscape270),
            BufferedDisplay::new(unsafe { &mut *core::ptr::addr_of_mut!(FB1) }),
            0,
        );
        let display1 = Display::new(
            ST7789::new(spi2_mutex, dc_mutex, cs2, Rotation::Landscape270),
            BufferedDisplay::new(unsafe { &mut *core::ptr::addr_of_mut!(FB2) }),
            1,
        );
        let display2 = Display::new(
            ST7789::new(spi2_mutex, dc_mutex, cs3, Rotation::Landscape270),
            BufferedDisplay::new(unsafe { &mut *core::ptr::addr_of_mut!(FB3) }),
            2,
        );

        static SLOT0: StaticCell<DisplaySlot> = StaticCell::new();
        static SLOT1: StaticCell<DisplaySlot> = StaticCell::new();
        static SLOT2: StaticCell<DisplaySlot> = StaticCell::new();
        static CONTROL: StaticCell<Mutex<PlatformMutex, DisplayControl>> = StaticCell::new();

        let slots = [
            &*SLOT0.init(Mutex::new(display0)),
            &*SLOT1.init(Mutex::new(display1)),
            &*SLOT2.init(Mutex::new(display2)),
        ];
        let control = &*CONTROL.init(Mutex::new(DisplayControl { reset, backlight }));

        Self { slots, control }
    }

    pub fn leak(self) -> &'static Displays {
        static CELL: StaticCell<Displays> = StaticCell::new();
        CELL.init(self)
    }

    pub async fn set_brightness(&self, percent: u8) {
        let mut ctl = self.control.lock().await;
        let percent = percent.min(100);
        if percent == 0 {
            ctl.backlight.channel(Channel::Ch1).disable();
        } else {
            let mut ch = ctl.backlight.channel(Channel::Ch1);
            ch.set_duty_cycle_percent(percent);
            ch.enable();
        }
    }

    pub async fn flush_all(&self) {
        for slot in self.slots {
            let mut d = slot.lock().await;
            let _ = d.present_back().await;
        }
    }

    pub async fn init(&self) {
        DISPLAYS_READY.store(false, Ordering::Release);
        for (i, slot) in self.slots.iter().enumerate() {
            let mut d = slot.lock().await;
            if d.driver.wake().await.is_err() {
                druzhba_common::log_error!(mod: "Disp", "Display {} wake failed", i + 1);
            }
        }
        {
            let mut ctl = self.control.lock().await;
            ctl.reset.set_low();
            Timer::after_millis(DISPLAY_RESET_DELAY_MS).await;
            ctl.reset.set_high();
            Timer::after_millis(DISPLAY_RESET_DELAY_MS).await;
        }

        let mut any_ok = false;
        for (i, slot) in self.slots.iter().enumerate() {
            let mut d = slot.lock().await;
            match d.driver.init().await {
                Ok(()) => any_ok = true,
                Err(_) => {
                    let msg = match i {
                        0 => "Display 1 init failed",
                        1 => "Display 2 init failed",
                        _ => "Display 3 init failed",
                    };
                    druzhba_common::log_error!(mod: "Disp", "{}", msg);
                }
            }
        }

        self.set_brightness(50).await;
        DISPLAYS_READY.store(any_ok, Ordering::Release);
        if any_ok {
            druzhba_common::log_info!(mod: "Disp", "init done");
        }
    }

    /// Puts every display to sleep and lowers all control lines. Every step
    /// runs even if one fails, so the lines are never left high; the first
    /// error is returned.
    pub async fn mark_not_ready(&self) -> Result<(), St7789Error> {
        DISPLAYS_READY.store(false, Ordering::Release);
        let mut result = Ok(());
        for slot in self.slots {
            let mut d = slot.lock().await;
            result = result.and(d.driver.sleep().await);
        }
        self.set_brightness(0).await;
        let mut ctl = self.control.lock().await;
        ctl.reset.set_low();
        result
    }

    pub async fn paint_fatal_all(
        &self,
        render: impl Fn(&mut BufferedDisplay) + Copy,
    ) {
        for slot in self.slots {
            let mut d = slot.lock().await;
            render(&mut d.fb);
        }
    }
}
