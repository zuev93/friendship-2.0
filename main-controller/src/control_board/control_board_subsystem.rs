use common::PlatformMutex;
use embassy_executor::{SendSpawner, Spawner};
use embassy_stm32::gpio::Pin;
use embassy_stm32::i2c::{
    self, mode as i2c_mode, ErrorInterruptHandler, EventInterruptHandler, I2c, RxDma as I2cRxDma,
    SclPin, SdaPin, TxDma as I2cTxDma,
};
use embassy_stm32::i2s::{self, Mode as I2sMode};
use embassy_stm32::mode;
use embassy_stm32::peripherals::{
    self as stm_peripherals, GPDMA1_CH6, GPDMA1_CH7, IWDG, PB13, PB14, RTC as RTC_PERI, TIM4, UCPD1,
};
use embassy_stm32::rtc::{Rtc, RtcConfig, RtcTimeProvider};
use embassy_stm32::spi::{
    self, CkPin as I2sCkPin, I2sSdPin, MckPin as I2sMckPin, TxDma, WsPin as I2sWsPin,
};
use embassy_stm32::timer::{Ch1, TimerPin};
use embassy_stm32::usb;
use embassy_stm32::{interrupt, Peri};

use embassy_sync::mutex::Mutex;
use static_cell::StaticCell;

use crate::control_board::events::PD_CONTRACT;
use crate::control_board::modules::audio::Audio;
use crate::control_board::modules::cw_paddle::CwPaddle;
use crate::control_board::modules::fan::Fan;
use crate::control_board::modules::ptt_button::PttButton;
use crate::control_board::modules::ucpd_hardware::UcpdHardware;
use crate::control_board::modules::usb::Usb;
use crate::control_board::modules::watchdog::Watchdog;
use crate::control_board::tasks::{
    audio_tasks, cw_keyer_task, fan_task, ptt_task, status_led, usb_tasks, watchdog_task,
};
use crate::control_board::{modules::power_control::PowerControl, tasks::power_tasks};
use crate::hardware::Irqs;
use crate::i2c_map::ControlBoardI2cMap;

pub struct ControlBoardSybstem {}

impl ControlBoardSybstem {
    pub async fn init_subsystem<
        T1: i2c::Instance,
        T2: spi::Instance,
        D1: TxDma<T2>,
        D2: I2cTxDma<T1>,
        D3: I2cRxDma<T1>,
    >(
        spawner: SendSpawner,
        i2c_map: ControlBoardI2cMap,
        pin_50v_enabled: Peri<'static, impl Pin>,
        pin_3v3_enabled: Peri<'static, impl Pin>,
        i2c_periph: Peri<'static, T1>,
        sda: Peri<'static, impl SdaPin<T1>>,
        scl: Peri<'static, impl SclPin<T1>>,
        dma_tx: Peri<'static, D2>,
        dma_rx: Peri<'static, D3>,
        irqs: impl interrupt::typelevel::Binding<T1::EventInterrupt, EventInterruptHandler<T1>>
            + interrupt::typelevel::Binding<T1::ErrorInterrupt, ErrorInterruptHandler<T1>>
            + interrupt::typelevel::Binding<D1::Interrupt, embassy_stm32::dma::InterruptHandler<D1>>
            + interrupt::typelevel::Binding<D2::Interrupt, embassy_stm32::dma::InterruptHandler<D2>>
            + interrupt::typelevel::Binding<D3::Interrupt, embassy_stm32::dma::InterruptHandler<D3>>
            + 'static,

        spi_peri: Peri<'static, T2>,
        spi_txsd: Peri<'static, impl I2sSdPin<T2>>,
        spi_ws: Peri<'static, impl I2sWsPin<T2>>,
        spi_ck: Peri<'static, impl I2sCkPin<T2>>,
        spi_mck: Peri<'static, impl I2sMckPin<T2>>,
        spi_txdma: Peri<'static, D1>,

        ucpd_peri: Peri<'static, UCPD1>,
        ucpd_cc1: Peri<'static, PB13>,
        ucpd_cc2: Peri<'static, PB14>,
        ucpd_rx_dma: Peri<'static, GPDMA1_CH6>,
        ucpd_tx_dma: Peri<'static, GPDMA1_CH7>,

        status_led_pin: Peri<'static, impl Pin>,

        fan_tim: Peri<'static, TIM4>,
        fan_pin: Peri<'static, impl TimerPin<TIM4, Ch1>>,

        rtc_peri: Peri<'static, RTC_PERI>,

        iwdg_peri: Peri<'static, IWDG>,
        dit_pin: Peri<'static, impl Pin>,
        dah_pin: Peri<'static, impl Pin>,
        ptt_pin: Peri<'static, impl Pin>,

        usb_peri: Peri<'static, stm_peripherals::USB>,
        usb_dp: Peri<'static, stm_peripherals::PA12>,
        usb_dm: Peri<'static, stm_peripherals::PA11>,

        usb_irqs: impl interrupt::typelevel::Binding<
                <stm_peripherals::USB as usb::Instance>::Interrupt,
                usb::InterruptHandler<stm_peripherals::USB>,
            > + 'static,
    ) {
        status_led::create_task(spawner, status_led_pin);

        static RTC_INSTANCE: StaticCell<Mutex<PlatformMutex, Rtc>> = StaticCell::new();
        static RTC_PROVIDER: StaticCell<RtcTimeProvider> = StaticCell::new();

        let (rtc, rtc_provider) = Rtc::new(rtc_peri, RtcConfig::default());
        let _rtc_mutex = RTC_INSTANCE.init(Mutex::new(rtc));
        let _provider = RTC_PROVIDER.init(rtc_provider);

        static I2C_BUS: StaticCell<
            Mutex<PlatformMutex, I2c<'static, mode::Async, i2c_mode::Master>>,
        > = StaticCell::new();

        let mut i2c_config = i2c::Config::default();
        i2c_config.sda_pullup = true;
        i2c_config.scl_pullup = true;

        let i2c = I2c::new(i2c_periph, scl, sda, dma_tx, dma_rx, irqs, i2c_config);
        let i2c_mutex = I2C_BUS.init(Mutex::new(i2c));

        let power_control = PowerControl::new(
            pin_50v_enabled,
            pin_3v3_enabled,
            i2c_mutex,
            i2c_map.ina228_vbus,
            i2c_map.ina228_pa,
            i2c_map.ina228_3v3,
        );
        let audio = Audio::new(spi_peri, spi_txsd, spi_ws, spi_ck, spi_mck, spi_txdma, irqs);

        let fan = Fan::new(fan_tim, fan_pin);

        power_tasks::create_tasks(spawner, power_control);
        audio_tasks::create_tasks(spawner, audio).await;

        defmt::debug!("Start usb init");
        let mut ucpd_hw =
            UcpdHardware::new(ucpd_peri, ucpd_cc1, ucpd_cc2, ucpd_rx_dma, ucpd_tx_dma);
        defmt::debug!("Start negotiate_power");
        let pd_contract = ucpd_hw.negotiate_power().await;
        defmt::debug!(
            "USB PD Contract {} {}",
            pd_contract.voltage_mv,
            pd_contract.current_ma
        );
        PD_CONTRACT.sender().send(pd_contract);

        fan_task::create_task(spawner, fan);

        let watchdog = Watchdog::new(iwdg_peri, 4_000_000);
        // watchdog_task::create_task(spawner, watchdog);

        let paddle = CwPaddle::new(dit_pin, dah_pin);
        // cw_keyer_task::create_task(spawner, paddle);

        let ptt = PttButton::new(ptt_pin);
        // ptt_task::create_task(spawner, ptt);

        // let usb = Usb::new(usb_peri, usb_dp, usb_dm, usb_irqs);
        // usb_tasks::create_tasks(spawner, usb);
    }
}
