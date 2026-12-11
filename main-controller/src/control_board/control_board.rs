use embassy_executor::Spawner;
use embassy_stm32::gpio::Pin;
use embassy_stm32::i2c::{
    self, ErrorInterruptHandler, EventInterruptHandler, I2c, RxDma as I2cRxDma,
    SclPin, SdaPin, TxDma as I2cTxDma,
};
use embassy_stm32::peripherals::{
    self as stm_peripherals, GPDMA1_CH6, GPDMA1_CH7, IWDG, PB13, PB14, RTC as RTC_PERI, TIM4, UCPD1,
};
use embassy_stm32::rtc::{Rtc, RtcConfig, RtcTimeProvider};
use embassy_stm32::spi::{self, CkPin, I2sSdPin, MckPin, TxDma, WsPin};
use embassy_stm32::timer::{Ch1, TimerPin};
use embassy_stm32::{dma, usb};
use embassy_stm32::{interrupt, Peri};

use common::PlatformMutex;
use embassy_sync::mutex::Mutex;
use static_cell::StaticCell;

use crate::control_board::modules::audio::ControlBoardAudio;
use crate::control_board::modules::back_panel::BackPanel;
use crate::control_board::modules::fan::Fan;
use crate::control_board::modules::power_control::PowerControl;
use crate::control_board::modules::status_led::StatusLed;
use crate::control_board::modules::ucpd::Ucpd;
use crate::control_board::modules::usb::Usb;
use crate::control_board::modules::watchdog::Watchdog;
use crate::i2c_map::ControlBoardI2cMap;
use crate::recovering_i2c::{RecoveringI2c, I2C_TIMEOUT};

#[derive(Debug, defmt::Format)]
pub enum ControlBoardError {}

#[druzhba_macros::module(error = ControlBoardError)]
pub struct ControlBoard {
    #[submodule]
    pub power: PowerControl,
    #[submodule]
    pub ucpd: Ucpd,
    #[submodule]
    pub status_led: StatusLed,
    #[submodule]
    pub audio: ControlBoardAudio,
    #[submodule]
    pub fan: Fan,
    #[submodule]
    pub back_panel: BackPanel,
    #[submodule]
    pub watchdog: Watchdog,
}

impl ControlBoard {
    #[cfg(target_os = "none")]
    fn spawn_workers(_spawner: embassy_executor::SendSpawner) {}

    pub async fn new<
        T1: i2c::Instance,
        D2: I2cTxDma<T1>,
        D3: I2cRxDma<T1>,
        SpkT: spi::Instance + Send,
        SpkSd: I2sSdPin<SpkT> + Send,
        SpkWs: WsPin<SpkT> + Send,
        SpkCk: CkPin<SpkT> + Send,
        SpkMck: MckPin<SpkT> + Send,
        SpkD: TxDma<SpkT> + Send,
    >(
        usb_spawner: Spawner,
        i2c_map: ControlBoardI2cMap,
        pin_13v8_enabled: Peri<'static, impl Pin>,
        pin_3v3_enabled: Peri<'static, impl Pin>,
        i2c_periph: Peri<'static, T1>,
        i2c_regs: embassy_stm32::pac::i2c::I2c,
        sda:Peri<'static, impl SdaPin<T1>>,
        scl: Peri<'static, impl SclPin<T1>>,
        dma_tx: Peri<'static, D2>,
        dma_rx: Peri<'static, D3>,
        irqs: impl interrupt::typelevel::Binding<T1::EventInterrupt, EventInterruptHandler<T1>>
            + interrupt::typelevel::Binding<T1::ErrorInterrupt, ErrorInterruptHandler<T1>>
            + interrupt::typelevel::Binding<D2::Interrupt, dma::InterruptHandler<D2>>
            + interrupt::typelevel::Binding<D3::Interrupt, dma::InterruptHandler<D3>>
            + interrupt::typelevel::Binding<SpkD::Interrupt, dma::InterruptHandler<SpkD>>
            + Send
            + 'static,
        speaker_spi: Peri<'static, SpkT>,
        speaker_sd: Peri<'static, SpkSd>,
        speaker_ws: Peri<'static, SpkWs>,
        speaker_ck: Peri<'static, SpkCk>,
        speaker_mck: Peri<'static, SpkMck>,
        speaker_dma: Peri<'static, SpkD>,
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
    ) -> Self {
        static RTC_INSTANCE: StaticCell<Mutex<PlatformMutex, Rtc>> = StaticCell::new();
        static RTC_PROVIDER: StaticCell<RtcTimeProvider> = StaticCell::new();

        let (rtc, rtc_provider) = Rtc::new(rtc_peri, RtcConfig::default());
        let _rtc_mutex = RTC_INSTANCE.init(Mutex::new(rtc));
        let _provider = RTC_PROVIDER.init(rtc_provider);

        static I2C_BUS: StaticCell<
            Mutex<PlatformMutex, RecoveringI2c>,
        > = StaticCell::new();

        let mut i2c_config = i2c::Config::default();
        i2c_config.timeout = I2C_TIMEOUT;
        let i2c = I2c::new(i2c_periph, scl, sda, dma_tx, dma_rx, irqs, i2c_config);
        let i2c_mutex = I2C_BUS.init(Mutex::new(RecoveringI2c::new(i2c, i2c_regs)));

        let power = PowerControl::new(
            pin_13v8_enabled,
            pin_3v3_enabled,
            i2c_mutex,
            i2c_map.ina228_vbus,
            i2c_map.ina228_pa,
            i2c_map.ina228_3v3,
        );

        let ucpd = Ucpd::new(ucpd_peri, ucpd_cc1, ucpd_cc2, ucpd_rx_dma, ucpd_tx_dma);
        let status_led = StatusLed::new(status_led_pin);

        let usb = Usb::new(usb_peri, usb_dp, usb_dm, usb_irqs);
        usb.spawn_tasks(usb_spawner);

        let audio = ControlBoardAudio::new(
            speaker_spi,
            speaker_sd,
            speaker_ws,
            speaker_ck,
            speaker_mck,
            speaker_dma,
            irqs,
        );
        let fan = Fan::new(fan_tim, fan_pin);
        let back_panel = BackPanel::new(dit_pin, dah_pin, ptt_pin);
        let watchdog = Watchdog::new(iwdg_peri);

        Self {
            power,
            ucpd,
            status_led,
            audio,
            fan,
            back_panel,
            watchdog,
        }
    }
}
