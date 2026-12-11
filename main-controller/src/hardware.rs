use embassy_executor::SendSpawner;
use embassy_stm32::exti;
use embassy_stm32::{
    bind_interrupts, dma, i2c,
    interrupt::{self, typelevel as irq_types, InterruptExt, Priority},
    peripherals as stm_peripherals, ucpd, usb, Config as StmConfig,
};

use embassy_stm32::rcc::{
    mux, AHBPrescaler, APBPrescaler, Hse, HseMode, Hsi48Config, LsConfig, Pll, PllDiv, PllMul,
    PllPreDiv, PllSource, Sysclk, VoltageScale,
};
use embassy_stm32::time::Hertz;

use crate::{
    app::{cordic_math, AppSubsystem},
    control_board::ControlBoard,
    front_panel::FrontPanel,
    i2c_map::I2cMap,
    main_board::MainBoard,
    peripherals::Peripherals,
};

#[cfg(target_os = "none")]
pub static EXECUTOR_HIGH: embassy_executor::InterruptExecutor =
    embassy_executor::InterruptExecutor::new();

pub const CPU_MHZ: u32 = 250;

#[cortex_m_rt::interrupt]
unsafe fn EXTI14() {
    #[cfg(target_os = "none")]
    EXECUTOR_HIGH.on_interrupt();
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
    pub app: AppSubsystem,
    #[submodule]
    pub control_board: ControlBoard,
    #[submodule]
    pub main_board: MainBoard,
    #[submodule]
    pub front_panel: FrontPanel,
    #[submodule]
    pub peripherals: Peripherals,
}

impl Hardware {
    #[cfg(target_os = "none")]
    fn spawn_workers(_spawner: SendSpawner) {}

    pub async fn new(spawner: SendSpawner, usb_spawner: embassy_executor::Spawner) -> Self {
        crate::app::audio_frames::AudioFrames::init();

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
            prediv: PllPreDiv::Div5,
            mul: PllMul::Mul96,
            divp: Some(PllDiv::Div5),
            divq: None,
            divr: None,
        });
        config.rcc.mux.spi1sel = mux::Spi1sel::Pll2P;
        config.rcc.mux.spi2sel = mux::Spi2sel::Pll2P;
        config.rcc.mux.sai1sel = mux::Saisel::Pll2P;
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

        let mut ls = LsConfig::default_lsi();
        ls.enable_backup_sram = true;
        config.rcc.ls = ls;

        let p = embassy_stm32::init(config);

        crate::crash_info::init(p.BKPSRAM);
        if let Some(l) = crate::crash_info::take_link_failure() {
            common::log_warn!(
                mod: "FrontLnk",
                "last pre-reset: {} #{} @{}s",
                crate::front_panel::modules::control_bus::site_name(l.site),
                l.count,
                l.uptime
            );
            let n = l.holder_file.iter().position(|&b| b == 0).unwrap_or(24);
            let hf = core::str::from_utf8(&l.holder_file[..n]).unwrap_or("?");
            common::log_warn!(mod: "FrontLnk", "holder {}:{} since {}s", hf, l.holder_line, l.holder_since);
        }
        if let Some(c) = crate::crash_info::check_and_take() {
            let file_len = c
                .panic_file
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(c.panic_file.len());
            let file = core::str::from_utf8(&c.panic_file[..file_len]).unwrap_or("?");
            defmt::error!(
                "LAST_CRASH reason={} pc={=u32:08x} lr={=u32:08x} cfsr={=u32:08x} hfsr={=u32:08x} {}:{} uptime={}",
                c.reset_reason,
                c.pc,
                c.lr,
                c.cfsr,
                c.hfsr,
                file,
                c.panic_line,
                c.uptime_secs
            );
        }
        crate::fw_update::init_flash(p.FLASH);

        let cordic = cordic_math::init_global(p.CORDIC);
        let fmac = p.FMAC;

        let _swo_pin = p.PB3;

        let irqs = Irqs;
        let i2c_map = I2cMap::new();

        let control_board = ControlBoard::new(
            usb_spawner,
            i2c_map.control_board,
            p.PD14,
            p.PD15,
            p.I2C3,
            embassy_stm32::pac::I2C3,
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

        let main_board = MainBoard::new(
            i2c_map.main,
            irqs,
            p.I2C4,
            embassy_stm32::pac::I2C4,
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

        let front_panel = FrontPanel::new(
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

        let peripherals_i2c_mutex = {
            use common::PlatformMutex;
            use crate::recovering_i2c::{RecoveringI2c, I2C_TIMEOUT};
            use embassy_stm32::i2c::{self, I2c};
            use embassy_sync::mutex::Mutex;
            use static_cell::StaticCell;

            static I2C2_BUS: StaticCell<Mutex<PlatformMutex, RecoveringI2c>> = StaticCell::new();

            let mut i2c_config = i2c::Config::default();
            i2c_config.timeout = I2C_TIMEOUT;
            let i2c2 = I2c::new(
                p.I2C2,
                p.PB10,
                p.PB12,
                p.GPDMA2_CH4,
                p.GPDMA2_CH5,
                irqs,
                i2c_config,
            );
            I2C2_BUS.init(Mutex::new(RecoveringI2c::new(i2c2, embassy_stm32::pac::I2C2)))
        };

        let peripherals: Peripherals =
            Peripherals::new(peripherals_i2c_mutex, i2c_map.peripherals, cordic);

        let app = AppSubsystem::new(cordic, fmac);

        Hardware {
            app,
            control_board,
            main_board,
            front_panel,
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
