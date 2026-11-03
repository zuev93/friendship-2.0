/*
 * LPF (Low Pass Filter) Module
 * Controls low-pass filters (TCA9555) and reads coupler power/VSWR (ADS1015) on the same board.
 * TCA9555 pins are routed through ULN2002 Darlington drivers to relay coils.
 * Pin mapping is non-linear due to PCB routing through two ULN2002 chips (U4, U6).
 * ADS1015: AIN0 = forward voltage (AD8310 log detector), AIN1 = reflected voltage (AD8310 log detector)
 */

use crate::app::events::{FREQUENCY, MODE};
use crate::app::types::Frequency;
use crate::i2c_map::I2cAddress;
use crate::peripherals::types::{PeripheralsI2C, PeripheralsI2cMutex};
#[cfg(target_os = "none")]
use crate::runtime_stats::TaskId;
use common::drivers::ads1015::ADS1015;
use common::drivers::tca9555::{Pin as TcaPin, Port as TcaPort, TCA9555};
#[cfg(target_os = "none")]
use embassy_time::{Duration, Timer};

const ADC_V_PER_COUNT: f32 = 4.096 / 2048.0;

const AD8310_SLOPE_V_PER_DB: f32 = 0.025;
const AD8310_INTERCEPT_DBM: f32 = -84.0;
const COUPLER_DB: f32 = 20.0;
#[cfg(target_os = "none")]
const COUPLER_SAMPLE_PERIOD: Duration = Duration::from_millis(200);

const FORWARD_OFFSET_RAW: i16 = 496;
const REFLECTED_OFFSET_RAW: i16 = 489;
const RELAY_POWER_PORT1: u8 = 1 << 0;

#[derive(Clone, Copy)]
pub struct LpfFilter {
    pub freq_max: Frequency,
    pub port: TcaPort,
    pub pin: TcaPin,
}

#[derive(Clone, Copy)]
pub struct LpfConfig {
    filters: [LpfFilter; 9],
}

impl LpfConfig {
    pub fn default() -> Self {
        Self {
            filters: [
                LpfFilter {
                    freq_max: 3_150_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin7,
                },
                LpfFilter {
                    freq_max: 6_700_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin4,
                },
                LpfFilter {
                    freq_max: 9_850_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin1,
                },
                LpfFilter {
                    freq_max: 14_490_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin6,
                },
                LpfFilter {
                    freq_max: 19_230_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin3,
                },
                LpfFilter {
                    freq_max: 21_130_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin0,
                },
                LpfFilter {
                    freq_max: 24_720_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin5,
                },
                LpfFilter {
                    freq_max: 31_530_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin2,
                },
                LpfFilter {
                    freq_max: 41_950_000,
                    port: TcaPort::Port1,
                    pin: TcaPin::Pin7,
                },
            ],
        }
    }

    pub fn find_filter(&self, frequency: Frequency) -> (TcaPort, TcaPin) {
        self.filters
            .iter()
            .find(|f| frequency <= f.freq_max)
            .unwrap_or_else(|| self.filters.last().expect("filters non-empty"))
            .as_port_pin()
    }
}

impl LpfFilter {
    pub fn as_port_pin(&self) -> (TcaPort, TcaPin) {
        (self.port, self.pin)
    }
}

#[derive(Debug, defmt::Format)]
pub enum LpfError {
    GpioInit(crate::peripherals::types::I2cError),
    GpioWrite(crate::peripherals::types::I2cError),
    AdcRead(crate::peripherals::types::I2cError),
}

#[druzhba_macros::module(error = LpfError)]
pub struct Lpf {
    config: LpfConfig,
    gpio: TCA9555<PeripheralsI2C>,
    adc: ADS1015<PeripheralsI2C>,
    last_port0: u8,
    last_port1: u8,
    cordic: &'static crate::app::cordic_math::CordicMutex,

    #[dep(MODE)]
    mode: crate::app::types::Mode,

    #[dep(FREQUENCY)]
    frequency: Frequency,
}

impl Lpf {
    pub fn new(
        i2c: PeripheralsI2cMutex,
        gpio_addr: I2cAddress,
        ads1015_addr: I2cAddress,
        cordic: &'static crate::app::cordic_math::CordicMutex,
    ) -> Self {
        Self {
            config: LpfConfig::default(),
            gpio: TCA9555::new(gpio_addr.into(), i2c),
            adc: ADS1015::new(ads1015_addr.into(), i2c),
            last_port0: 0,
            last_port1: 0,
            mode: crate::app::types::Mode::StandBy,
            frequency: 0,
            cordic,
        }
    }

    fn is_off(mode: crate::app::types::Mode) -> bool {
        matches!(
            mode,
            crate::app::types::Mode::Booting
                | crate::app::types::Mode::StandBy
                | crate::app::types::Mode::CoolDown
        )
    }

    async fn update(&mut self, _change: LpfDepChange) -> Result<(), LpfError> {
        if Self::is_off(self.mode) || self.frequency == 0 {
            return Ok(());
        }

        let (filter_port, filter_pin) = self.config.find_filter(self.frequency);
        let (port0, port1) = self
            .gpio
            .calc_pin_value(0, RELAY_POWER_PORT1, filter_port, filter_pin, true);

        if port0 != self.last_port0 || port1 != self.last_port1 {
            self.write_ports(port0, port1).await?;
            self.last_port0 = port0;
            self.last_port1 = port1;
        }
        Ok(())
    }

    pub async fn read_raw(&mut self) -> Result<crate::app::types::CouplerRaw, LpfError> {
        let forward = self.adc.read_ain0().await.map_err(LpfError::AdcRead)?;
        let reflected = self.adc.read_ain1().await.map_err(LpfError::AdcRead)?;
        Ok(crate::app::types::CouplerRaw { forward, reflected })
    }

    pub async fn read_coupler_metrics(
        &mut self,
    ) -> Result<crate::app::types::CouplerMetrics, LpfError> {
        let raw = self.read_raw().await?;
        Ok(self.metrics_from_raw(raw))
    }

    fn metrics_from_raw(&self, raw: crate::app::types::CouplerRaw) -> crate::app::types::CouplerMetrics {
        let forward_raw = raw.forward;
        let reflected_raw = raw.reflected;

        let forward_raw_corrected = (forward_raw - FORWARD_OFFSET_RAW).max(0);
        let reflected_raw_corrected = (reflected_raw - REFLECTED_OFFSET_RAW).max(0);

        let forward_v = forward_raw_corrected as f32 * ADC_V_PER_COUNT;
        let reflected_v = reflected_raw_corrected as f32 * ADC_V_PER_COUNT;

        let forward_dbm = Self::ad8310_voltage_to_dbm(forward_v) + COUPLER_DB;
        let reflected_dbm = Self::ad8310_voltage_to_dbm(reflected_v) + COUPLER_DB;

        let forward_w = self.dbm_to_watts(forward_dbm);
        let reflected_w = self.dbm_to_watts(reflected_dbm);

        let vswr = if forward_raw_corrected == 0 || reflected_raw_corrected == 0 {
            1.0
        } else {
            let return_loss_db = (forward_dbm - reflected_dbm).max(0.1);
            let gamma = crate::app::cordic_math::with_cordic(self.cordic, |c| {
                c.pow10f(-return_loss_db / 20.0)
            })
            .min(0.999);
            if gamma >= 0.999 {
                f32::INFINITY
            } else {
                (1.0 + gamma) / (1.0 - gamma)
            }
        };

        crate::app::types::CouplerMetrics {
            forward_w,
            reflected_w,
            vswr,
        }
    }

    async fn init(&mut self) -> Result<(), LpfError> {
        embassy_time::Timer::after_millis(15).await;
        self.gpio.init().await.map_err(LpfError::GpioInit)?;
        self.adc.init().await.map_err(LpfError::AdcRead)?;

        self.gpio
            .set_port_direction(TcaPort::Port0, 0x00)
            .await
            .map_err(LpfError::GpioWrite)?;
        self.gpio
            .set_port_direction(TcaPort::Port1, 0x00)
            .await
            .map_err(LpfError::GpioWrite)?;

        self.gpio
            .write_port(TcaPort::Port0, 0x00)
            .await
            .map_err(LpfError::GpioWrite)?;
        self.gpio
            .write_port(TcaPort::Port1, 0x00)
            .await
            .map_err(LpfError::GpioWrite)?;

        self.gpio
            .write_port(TcaPort::Port1, RELAY_POWER_PORT1)
            .await
            .map_err(LpfError::GpioWrite)?;

        self.last_port0 = 0x00;
        self.last_port1 = RELAY_POWER_PORT1;
        Ok(())
    }

    async fn write_ports(&mut self, port0: u8, port1: u8) -> Result<(), LpfError> {
        let port1 = port1 | RELAY_POWER_PORT1;
        self.gpio
            .write_port(TcaPort::Port0, port0)
            .await
            .map_err(LpfError::GpioWrite)?;
        self.gpio
            .write_port(TcaPort::Port1, port1)
            .await
            .map_err(LpfError::GpioWrite)
    }

    fn dbm_to_watts(&self, dbm: f32) -> f32 {
        crate::app::cordic_math::with_cordic(self.cordic, |c| c.pow10f((dbm - 30.0) / 10.0))
    }

    fn ad8310_voltage_to_dbm(v: f32) -> f32 {
        v / AD8310_SLOPE_V_PER_DB + AD8310_INTERCEPT_DBM
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn test_lpf_filter_selection_low_freq() {
        let config = LpfConfig::default();
        let (port, pin) = config.find_filter(1_800_000);
        assert_eq!(port, TcaPort::Port0);
        assert_eq!(pin, TcaPin::Pin7);
    }

    #[test]
    fn test_lpf_filter_selection_mid_freq() {
        let config = LpfConfig::default();
        let (port, pin) = config.find_filter(5_000_000);
        assert_eq!(port, TcaPort::Port0);
        assert_eq!(pin, TcaPin::Pin4);
    }

    #[test]
    fn test_lpf_filter_selection_high_freq() {
        let config = LpfConfig::default();
        let (port, pin) = config.find_filter(28_000_000);
        assert_eq!(port, TcaPort::Port0);
        assert_eq!(pin, TcaPin::Pin2);
    }

    #[test]
    fn test_lpf_filter_selection_above_max() {
        let config = LpfConfig::default();
        let (port, pin) = config.find_filter(50_000_000);
        assert_eq!(port, TcaPort::Port1);
        assert_eq!(pin, TcaPin::Pin7);
    }

    #[test]
    fn test_lpf_filter_selection_boundary() {
        let config = LpfConfig::default();
        let (port, pin) = config.find_filter(3_150_000);
        assert_eq!(port, TcaPort::Port0);
        assert_eq!(pin, TcaPin::Pin7);
    }

    #[test]
    fn test_ad8310_voltage_to_dbm() {
        assert_eq!(Lpf::ad8310_voltage_to_dbm(0.0), -84.0);

        let dbm = Lpf::ad8310_voltage_to_dbm(1.0);
        assert!((dbm - (-44.0)).abs() < 0.01);

        let dbm = Lpf::ad8310_voltage_to_dbm(2.0);
        assert!((dbm - (-4.0)).abs() < 0.01);
    }

    #[test]
    fn test_dbm_to_watts_math() {
        let watts = 10.0_f32.powf((30.0 - 30.0) / 10.0);
        assert!((watts - 1.0).abs() < 0.01);

        let watts = 10.0_f32.powf((40.0 - 30.0) / 10.0);
        assert!((watts - 10.0).abs() < 0.01);

        let watts = 10.0_f32.powf((0.0 - 30.0) / 10.0);
        assert!((watts - 0.001).abs() < 0.0001);
    }
}

#[cfg(target_os = "none")]
mod firmware {
    use super::*;
    use crate::app::events::COUPLER_METRICS;
    use common::PlatformMutex;
    use embassy_executor::SendSpawner;
    use embassy_sync::mutex::Mutex;

    impl Lpf {
        pub(super) fn spawn_workers(
            mutex: &'static Mutex<PlatformMutex, Lpf>,
            spawner: SendSpawner,
        ) {
            spawner.spawn(lpf_data_task(mutex).unwrap());
        }
    }

    #[druzhba_macros::instrumented(TaskId::LpfData)]
    #[embassy_executor::task]
    async fn lpf_data_task(mutex: &'static Mutex<PlatformMutex, Lpf>) {
        loop {
            Timer::after(COUPLER_SAMPLE_PERIOD).await;
            {
                let lpf = mutex.lock().await;
                if lpf.mode != crate::app::types::Mode::Tx {
                    continue;
                }
            }
            match mutex.lock().await.read_coupler_metrics().await {
                Ok(metrics) => {
                    COUPLER_METRICS.sender().send(metrics);
                }
                Err(_e) => common::log_error!(mod: "Lpf", "coupler read error"),
            }
        }
    }
}
