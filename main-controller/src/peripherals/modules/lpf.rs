/*
 * LPF (Low Pass Filter) Module
 * Controls low-pass filters (TCA9555) and reads coupler power/VSWR (ADS1015) on the same board.
 * TCA9555 pins are routed through ULN2002 Darlington drivers to relay coils.
 * Pin mapping is non-linear due to PCB routing through two ULN2002 chips (U4, U6).
 * ADS1015: AIN0 = forward voltage (AD8307 log detector), AIN1 = reflected voltage (AD8307 log detector)
 */

use crate::app::cordic_math::{with_cordic, CordicMutex};
use crate::app::events::{FREQUENCY, MODE};
use crate::app::types::{CouplerMetrics, Frequency, Mode};
use crate::i2c_map::I2cAddress;
use crate::peripherals::types::{PeripheralsI2C, PeripheralsI2cMutex};
use crate::runtime_stats::TaskId;
use common::drivers::ads1015::ADS1015;
use common::drivers::tca9555::{Pin as TcaPin, Port as TcaPort, TCA9555};

const ADC_V_PER_COUNT: f32 = 4.096 / 2048.0;

const AD8307_SLOPE_V_PER_DB: f32 = 0.025;
const AD8307_INTERCEPT_DBM: f32 = -84.0;
const COUPLER_DB: f32 = 20.0;

#[derive(Clone, Copy)]
struct LpfFilter {
    freq_min: Frequency,
    freq_max: Frequency,
    port: TcaPort,
    pin: TcaPin,
}

#[derive(Clone, Copy)]
struct LpfConfig {
    filters: [LpfFilter; 9],
    tx_pin: LpfFilter,
}

impl LpfConfig {
    fn default() -> Self {
        Self {
            filters: [
                LpfFilter {
                    freq_min: 1_800_000,
                    freq_max: 2_000_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin0,
                },
                LpfFilter {
                    freq_min: 3_500_000,
                    freq_max: 4_000_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin7,
                },
                LpfFilter {
                    freq_min: 5_000_000,
                    freq_max: 7_500_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin1,
                },
                LpfFilter {
                    freq_min: 10_000_000,
                    freq_max: 10_150_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin2,
                },
                LpfFilter {
                    freq_min: 14_000_000,
                    freq_max: 14_350_000,
                    port: TcaPort::Port1,
                    pin: TcaPin::Pin1,
                },
                LpfFilter {
                    freq_min: 18_000_000,
                    freq_max: 18_168_000,
                    port: TcaPort::Port1,
                    pin: TcaPin::Pin0,
                },
                LpfFilter {
                    freq_min: 21_000_000,
                    freq_max: 21_450_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin3,
                },
                LpfFilter {
                    freq_min: 24_000_000,
                    freq_max: 30_000_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin5,
                },
                LpfFilter {
                    freq_min: 50_000_000,
                    freq_max: 54_000_000,
                    port: TcaPort::Port0,
                    pin: TcaPin::Pin6,
                },
            ],
            tx_pin: LpfFilter {
                freq_min: 0,
                freq_max: 0,
                port: TcaPort::Port0,
                pin: TcaPin::Pin4,
            },
        }
    }

    fn find_filter(&self, frequency: Frequency) -> (TcaPort, TcaPin) {
        self.filters
            .iter()
            .find(|f| frequency >= f.freq_min && frequency <= f.freq_max)
            .unwrap_or_else(|| self.filters.last().expect("filters non-empty"))
            .as_port_pin()
    }
}

impl LpfFilter {
    fn as_port_pin(&self) -> (TcaPort, TcaPin) {
        (self.port, self.pin)
    }
}

#[derive(Debug, defmt::Format)]
pub enum LpfError {
    GpioInit,
    GpioWrite,
    AdcRead,
}

impl From<&'static str> for LpfError {
    fn from(_: &'static str) -> Self {
        LpfError::GpioWrite
    }
}

#[druzhba_macros::module(task_id = TaskId::LpfControl, error = LpfError, skip_spawnable)]
pub struct Lpf {
    config: LpfConfig,
    gpio: TCA9555<PeripheralsI2C>,
    adc: ADS1015<PeripheralsI2C>,
    coupler_initialized: bool,
    cordic: &'static CordicMutex,
    
    #[dep(MODE)]
    mode: Mode,
    
    #[dep(FREQUENCY)]
    frequency: Frequency,
}

impl Lpf {
    pub fn new(
        i2c: PeripheralsI2cMutex,
        gpio_addr: I2cAddress,
        ads1015_addr: I2cAddress,
        cordic: &'static CordicMutex,
    ) -> Self {
        Self {
            config: LpfConfig::default(),
            gpio: TCA9555::new(gpio_addr.into(), i2c),
            adc: ADS1015::new(ads1015_addr.into(), i2c),
            coupler_initialized: false,
            mode: Mode::StandBy,
            frequency: 0,
            cordic,
        }
    }

    async fn update(&mut self) -> Result<(), LpfError> {
        self.update_state().await
    }

    pub async fn read_coupler_metrics(&mut self) -> Result<CouplerMetrics, LpfError> {
        if !self.coupler_initialized {
            self.adc
                .init()
                .await
                .map_err(|_| LpfError::AdcRead)?;
            self.coupler_initialized = true;
        }

        let forward_raw = self
            .adc
            .read_ain0()
            .await
            .map_err(|_| LpfError::AdcRead)?;
        let reflected_raw = self
            .adc
            .read_ain1()
            .await
            .map_err(|_| LpfError::AdcRead)?;

        let forward_v = forward_raw as f32 * ADC_V_PER_COUNT;
        let reflected_v = reflected_raw as f32 * ADC_V_PER_COUNT;

        let forward_dbm = ad8307_voltage_to_dbm(forward_v) + COUPLER_DB;
        let reflected_dbm = ad8307_voltage_to_dbm(reflected_v) + COUPLER_DB;

        let forward_w = self.dbm_to_watts(forward_dbm);
        let reflected_w = self.dbm_to_watts(reflected_dbm);

        let return_loss_db = forward_dbm - reflected_dbm;
        let gamma = with_cordic(self.cordic, |c| c.pow10f(-return_loss_db / 20.0)).min(0.999);

        let vswr = if gamma >= 0.999 {
            f32::INFINITY
        } else {
            (1.0 + gamma) / (1.0 - gamma)
        };

        Ok(CouplerMetrics {
            forward_w,
            reflected_w,
            vswr,
        })
    }

    async fn initialize(&mut self) -> Result<(), LpfError> {
        self.gpio
            .init()
            .await
            .map_err(|_| LpfError::GpioInit)?;

        self.gpio
            .set_port_direction(TcaPort::Port0, 0x00)
            .await
            .map_err(|_| LpfError::GpioWrite)?;
        self.gpio
            .set_port_direction(TcaPort::Port1, 0x00)
            .await
            .map_err(|_| LpfError::GpioWrite)?;

        self.gpio
            .write_port(TcaPort::Port0, 0x00)
            .await
            .map_err(|_| LpfError::GpioWrite)?;
        self.gpio
            .write_port(TcaPort::Port1, 0x00)
            .await
            .map_err(|_| LpfError::GpioWrite)?;
        Ok(())
    }

    async fn update_state(&mut self) -> Result<(), LpfError> {
        if self.mode == Mode::StandBy {
            return Ok(());
        }
        if self.mode == Mode::WarmUp {
            self.initialize().await?;
        }

        let mut port0 = 0u8;
        let mut port1 = 0u8;

        let (filter_port, filter_pin) = self.config.find_filter(self.frequency);
        (port0, port1) = self
            .gpio
            .set_pin_value(port0, port1, filter_port, filter_pin, true);

        if self.mode == Mode::Tx {
            (port0, port1) = self.gpio.set_pin_value(
                port0,
                port1,
                self.config.tx_pin.port,
                self.config.tx_pin.pin,
                true,
            );
        }

        self.write_ports(port0, port1).await
    }

    async fn write_ports(&mut self, port0: u8, port1: u8) -> Result<(), LpfError> {
        self.gpio
            .write_port(TcaPort::Port0, port0)
            .await
            .map_err(|_| LpfError::GpioWrite)?;
        self.gpio
            .write_port(TcaPort::Port1, port1)
            .await
            .map_err(|_| LpfError::GpioWrite)
    }

    fn dbm_to_watts(&self, dbm: f32) -> f32 {
        with_cordic(self.cordic, |c| c.pow10f((dbm - 30.0) / 10.0))
    }
}

fn ad8307_voltage_to_dbm(v: f32) -> f32 {
    v / AD8307_SLOPE_V_PER_DB + AD8307_INTERCEPT_DBM
}

use common::module::Spawnable;
use common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Timer};
use static_cell::StaticCell;
use crate::app::events::COUPLER_METRICS;
use common::error::error;

const COUPLER_SAMPLE_PERIOD: Duration = Duration::from_millis(200);

impl Spawnable for Lpf {
    fn spawn_tasks(self, spawner: SendSpawner) {
        static LPF: StaticCell<Mutex<PlatformMutex, Lpf>> = StaticCell::new();
        let mutex = LPF.init(Mutex::new(self));
        Self::spawn_primary_task(mutex, spawner);
        spawner.spawn(lpf_data_task(mutex).unwrap());
    }
}

#[druzhba_macros::instrumented(TaskId::LpfData)]
#[embassy_executor::task]
async fn lpf_data_task(mutex: &'static Mutex<PlatformMutex, Lpf>) {
    loop {
        Timer::after(COUPLER_SAMPLE_PERIOD).await;
        match mutex.lock().await.read_coupler_metrics().await {
            Ok(metrics) => COUPLER_METRICS.sender().send(metrics),
            Err(e) => defmt::error!("LPF coupler read error: {}", e),
        }
    }
}
