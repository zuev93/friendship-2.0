use crate::app::events::{TUNED_FREQUENCY, MODE, PRESELECTOR_MODE, RF_GAIN_MODE, TX_DRIVE};
use crate::app::types::{Frequency, Mode, PreselectorMode, RfGainMode, TxDrive, WarmUpPhase};
use crate::i2c_map::I2cAddress;
use crate::peripherals::types::{PeripheralsI2C, PeripheralsI2cMutex};
use common::drivers::tca9555::{Port as TcaPort, TCA9555};
use embassy_time::{Duration, Timer};

#[derive(Clone, Copy)]
struct Bit {
    port1: bool,
    shift: u8,
}

impl Bit {
    const fn new(port1: bool, shift: u8) -> Self {
        Self { port1, shift }
    }

    fn mask(self) -> u8 {
        1 << self.shift
    }

    fn set(self, port0: &mut u8, port1: &mut u8, high: bool) {
        let port = if self.port1 { port1 } else { port0 };
        if high {
            *port |= self.mask();
        } else {
            *port &= !self.mask();
        }
    }
}

struct Mux {
    oe: Option<Bit>,
    s0: Bit,
    s1: Bit,
}

impl Mux {
    fn of(mux: u8) -> Self {
        let hpf_s0 = Bit::new(true, 3);
        let hpf_s1 = Bit::new(true, 4);
        let bpf_s0 = Bit::new(false, 0);
        let bpf_s1 = Bit::new(false, 2);
        match mux {
            1 => Self {
                oe: Some(Bit::new(false, 3)),
                s0: hpf_s0,
                s1: hpf_s1,
            },
            2 => Self {
                oe: Some(Bit::new(false, 7)),
                s0: hpf_s0,
                s1: hpf_s1,
            },
            3 => Self {
                oe: Some(Bit::new(false, 6)),
                s0: hpf_s0,
                s1: hpf_s1,
            },
            4 => Self {
                oe: Some(Bit::new(false, 1)),
                s0: bpf_s0,
                s1: bpf_s1,
            },
            5 => Self {
                oe: Some(Bit::new(true, 2)),
                s0: bpf_s0,
                s1: bpf_s1,
            },
            7 => Self {
                oe: None,
                s0: Bit::new(true, 0),
                s1: Bit::new(true, 1),
            },
            _ => panic!("unknown bpf mux"),
        }
    }

    fn select(&self, pin: u8, port0: &mut u8, port1: &mut u8) {
        let code = pin.saturating_sub(1) & 0x03;
        if let Some(oe) = self.oe {
            oe.set(port0, port1, false);
        }
        self.s0.set(port0, port1, code & 1 != 0);
        self.s1.set(port0, port1, code & 2 != 0);
    }

    fn raise_oe(&self, port0: &mut u8, port1: &mut u8) {
        if let Some(oe) = self.oe {
            oe.set(port0, port1, true);
        }
    }
}

struct Band {
    min: Frequency,
    max: Frequency,
    mux: u8,
    pin: u8,
}

const POWER_UP_DELAY: Duration = Duration::from_millis(50);

const HPF: &[Band] = &[
    Band {
        min: 1_000_000,
        max: 2_449_000,
        mux: 1,
        pin: 1,
    },
    Band {
        min: 2_449_000,
        max: 3_990_000,
        mux: 1,
        pin: 2,
    },
    Band {
        min: 3_990_000,
        max: 7_441_000,
        mux: 1,
        pin: 3,
    },
    Band {
        min: 7_441_000,
        max: 11_070_000,
        mux: 1,
        pin: 4,
    },
    Band {
        min: 11_070_000,
        max: 14_652_000,
        mux: 2,
        pin: 1,
    },
    Band {
        min: 14_652_000,
        max: 19_265_000,
        mux: 2,
        pin: 2,
    },
    Band {
        min: 19_265_000,
        max: 23_498_000,
        mux: 2,
        pin: 3,
    },
    Band {
        min: 23_498_000,
        max: 23_503_000,
        mux: 2,
        pin: 4,
    },
    Band {
        min: 23_503_000,
        max: 50_000_000,
        mux: 3,
        pin: 2,
    },
    Band {
        min: 0,
        max: Frequency::MAX,
        mux: 3,
        pin: 1,
    },
];

const BPF: &[Band] = &[
    Band {
        min: 1_551_000,
        max: 2_443_000,
        mux: 4,
        pin: 1,
    },
    Band {
        min: 3_242_000,
        max: 3_990_000,
        mux: 4,
        pin: 2,
    },
    Band {
        min: 6_518_000,
        max: 7_441_000,
        mux: 4,
        pin: 3,
    },
    Band {
        min: 9_798_000,
        max: 10_428_000,
        mux: 4,
        pin: 4,
    },
    Band {
        min: 13_839_000,
        max: 14_577_000,
        mux: 5,
        pin: 1,
    },
    Band {
        min: 17_756_000,
        max: 18_461_000,
        mux: 5,
        pin: 2,
    },
    Band {
        min: 20_535_000,
        max: 21_855_000,
        mux: 5,
        pin: 4,
    },
    Band {
        min: 0,
        max: Frequency::MAX,
        mux: 5,
        pin: 3,
    },
];

impl Band {
    fn pick<'a>(bands: &'a [Band], frequency: Frequency) -> &'a Band {
        bands
            .iter()
            .find(|band| frequency >= band.min && frequency <= band.max)
            .unwrap()
    }

    fn apply(&self, port0: &mut u8, port1: &mut u8) {
        Mux::of(self.mux).select(self.pin, port0, port1);
    }
}

#[derive(Debug, defmt::Format)]
pub enum BpfError {
    GpioInit(
        &'static str,
        common::drivers::i2c_bus::I2cBusError<crate::peripherals::types::I2cError>,
    ),
    GpioWrite(
        &'static str,
        common::drivers::i2c_bus::I2cBusError<crate::peripherals::types::I2cError>,
    ),
}

#[druzhba_macros::module(error = BpfError)]
pub struct Bpf {
    tca: TCA9555<PeripheralsI2C>,
    last_tca0: u8,
    last_tca1: u8,

    #[dep(MODE)]
    mode: Mode,

    #[dep(TUNED_FREQUENCY)]
    frequency: Frequency,

    #[dep(RF_GAIN_MODE)]
    rf_gain_mode: RfGainMode,

    #[dep(PRESELECTOR_MODE)]
    preselector: PreselectorMode,

    #[dep(TX_DRIVE)]
    drive: TxDrive,
}

impl Bpf {
    fn idle_ports() -> (u8, u8) {
        let mut port0 = 0;
        let mut port1 = 0;
        for mux in 1..=5 {
            Mux::of(mux).raise_oe(&mut port0, &mut port1);
        }
        (port0, port1)
    }

    pub fn front_pin(tx: bool, gain: RfGainMode, urc_on: bool) -> u8 {
        if tx {
            if urc_on {
                3
            } else {
                1
            }
        } else {
            match gain {
                RfGainMode::Normal => 1,
                RfGainMode::Preamp => 2,
                RfGainMode::Attenuator => 4,
            }
        }
    }

    fn gpio_for(&self) -> (u8, u8) {
        let tx = self.mode == Mode::Tx;
        let (mut port0, mut port1) = Self::idle_ports();
        if tx {
            Mux::of(3).select(1, &mut port0, &mut port1);
            Mux::of(5).select(3, &mut port0, &mut port1);
        } else {
            match self.preselector {
                PreselectorMode::Pre2 => {
                    Band::pick(HPF, self.frequency).apply(&mut port0, &mut port1);
                    Band::pick(BPF, self.frequency).apply(&mut port0, &mut port1);
                }
                PreselectorMode::Pre1 => {
                    Band::pick(HPF, self.frequency).apply(&mut port0, &mut port1);
                    Mux::of(5).select(3, &mut port0, &mut port1);
                }
                PreselectorMode::Off => {
                    Mux::of(3).select(1, &mut port0, &mut port1);
                    Mux::of(5).select(3, &mut port0, &mut port1);
                }
            }
        }
        Mux::of(7).select(
            Self::front_pin(tx, self.rf_gain_mode, self.drive.urc_on),
            &mut port0,
            &mut port1,
        );
        (port0, port1)
    }

    pub fn new(i2c: PeripheralsI2cMutex, tca_addr: I2cAddress) -> Self {
        Self {
            tca: TCA9555::new(tca_addr.into(), i2c),
            last_tca0: 0xFF,
            last_tca1: 0xFF,
            mode: Mode::StandBy,
            rf_gain_mode: RfGainMode::Normal,
            preselector: PreselectorMode::default(),
            drive: TxDrive::default(),
            frequency: 0,
        }
    }

    fn is_off(mode: Mode) -> bool {
        matches!(
            mode,
            Mode::Booting
                | Mode::StandBy
                | Mode::CoolDown
                | Mode::WarmUp(WarmUpPhase::PowerSettle)
        )
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        _mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, Self>,
        _spawner: embassy_executor::SendSpawner,
    ) {
    }

    async fn update(&mut self, change: BpfDepChange) -> Result<(), BpfError> {
        if let BpfDepChange::mode { from, to } = change {
            if !Self::is_off(from) && Self::is_off(to) {
                let (port0, port1) = Self::idle_ports();
                self.write_ports(port0, port1).await?;
                return Ok(());
            }
        }

        if Self::is_off(self.mode) {
            return Ok(());
        }

        let (port0, port1) = self.gpio_for();
        self.write_ports(port0, port1).await
    }

    async fn init(&mut self) -> Result<(), BpfError> {
        Timer::after(POWER_UP_DELAY).await;
        self.tca
            .init()
            .await
            .map_err(|e| BpfError::GpioInit("TCA9555 init", e))?;
        self.tca
            .set_port_direction(TcaPort::Port0, 0x00)
            .await
            .map_err(|e| BpfError::GpioWrite("TCA9555 Port0 direction", e))?;
        self.tca
            .set_port_direction(TcaPort::Port1, 0x00)
            .await
            .map_err(|e| BpfError::GpioWrite("TCA9555 Port1 direction", e))?;
        let (port0, port1) = Self::idle_ports();
        self.write_ports(port0, port1).await
    }

    async fn write_ports(&mut self, port0: u8, port1: u8) -> Result<(), BpfError> {
        if port0 == self.last_tca0 && port1 == self.last_tca1 {
            defmt::debug!(
                "BPF: skipping write, ports are the same {=u8:#04X}, {=u8:#04X}",
                port0,
                port1
            );
            return Ok(());
        }
        defmt::debug!("BPF: writing ports {=u8:#04X}, {=u8:#04X}", port0, port1);
        self.tca
            .write_port(TcaPort::Port0, port0)
            .await
            .map_err(|e| BpfError::GpioWrite("TCA9555 Port0 write", e))?;
        self.tca
            .write_port(TcaPort::Port1, port1)
            .await
            .map_err(|e| BpfError::GpioWrite("TCA9555 Port1 write", e))?;
        self.last_tca0 = port0;
        self.last_tca1 = port1;
        Ok(())
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    extern crate std;

    use super::*;

    fn is_low(port0: u8, port1: u8, bit: Bit) -> bool {
        let port = if bit.port1 { port1 } else { port0 };
        port & bit.mask() == 0
    }

    fn is_high(port0: u8, port1: u8, bit: Bit) -> bool {
        !is_low(port0, port1, bit)
    }

    fn pins_match(p0: u8, p1: u8, mux: Mux, pin: u8) -> bool {
        let code = pin.saturating_sub(1) & 0x03;
        (is_high(p0, p1, mux.s0) == (code & 1 != 0))
            && (is_high(p0, p1, mux.s1) == (code & 2 != 0))
            && mux.oe.map(|oe| is_low(p0, p1, oe)).unwrap_or(true)
    }

    #[test]
    fn idle_holds_every_oe_high() {
        let (p0, p1) = Bpf::idle_ports();
        for mux in 1..=5 {
            assert!(is_high(p0, p1, Mux::of(mux).oe.unwrap()));
        }
    }

    #[test]
    fn gpio_image_matches_band_table() {
        let cases: [(u32, RfGainMode, u8, u8, u8, u8); 19] = [
            (500_000, RfGainMode::Normal, 3, 1, 5, 3),
            (1_800_000, RfGainMode::Normal, 1, 1, 4, 1),
            (3_550_000, RfGainMode::Normal, 1, 2, 4, 2),
            (7_100_000, RfGainMode::Normal, 1, 3, 4, 3),
            (10_000_000, RfGainMode::Normal, 1, 4, 4, 4),
            (5_000_000, RfGainMode::Normal, 1, 3, 5, 3),
            (12_500_000, RfGainMode::Normal, 2, 1, 5, 3),
            (14_200_000, RfGainMode::Normal, 2, 1, 5, 1),
            (15_200_000, RfGainMode::Normal, 2, 2, 5, 3),
            (16_500_000, RfGainMode::Normal, 2, 2, 5, 3),
            (18_100_000, RfGainMode::Normal, 2, 2, 5, 2),
            (19_800_000, RfGainMode::Normal, 2, 3, 5, 3),
            (21_200_000, RfGainMode::Normal, 2, 3, 5, 4),
            (22_300_000, RfGainMode::Normal, 2, 3, 5, 3),
            (23_500_000, RfGainMode::Normal, 2, 4, 5, 3),
            (45_000_000, RfGainMode::Normal, 3, 2, 5, 3),
            (14_200_000, RfGainMode::Attenuator, 2, 1, 5, 1),
            (14_200_000, RfGainMode::Preamp, 2, 1, 5, 1),
            (100_000_000, RfGainMode::Normal, 3, 1, 5, 3),
        ];
        assert_eq!(cases.len(), 19);
        let i2c: PeripheralsI2cMutex = std::boxed::Box::leak(std::boxed::Box::new(
            embassy_sync::mutex::Mutex::new(crate::MockI2C),
        ));
        let mut bpf = Bpf::new(i2c, I2cAddress::new(0x23));
        bpf.mode = Mode::Rx;
        for (i, (hz, gain, hpf, hpf_pin, bpf_mux, bpf_pin)) in cases.into_iter().enumerate() {
            bpf.frequency = hz;
            bpf.rf_gain_mode = gain;
            let (p0, p1) = bpf.gpio_for();
            assert!(
                pins_match(p0, p1, Mux::of(hpf), hpf_pin),
                "case {} {} Hz HPF U{} B{}",
                i + 1,
                hz,
                hpf,
                hpf_pin
            );
            assert!(
                pins_match(p0, p1, Mux::of(bpf_mux), bpf_pin),
                "case {} {} Hz BPF U{} B{}",
                i + 1,
                hz,
                bpf_mux,
                bpf_pin
            );
            for mux in 1..=3 {
                if mux != hpf {
                    assert!(
                        is_high(p0, p1, Mux::of(mux).oe.unwrap()),
                        "case {} HPF U{} OE",
                        i + 1,
                        mux
                    );
                }
            }
            for mux in 4..=5 {
                if mux != bpf_mux {
                    assert!(
                        is_high(p0, p1, Mux::of(mux).oe.unwrap()),
                        "case {} BPF U{} OE",
                        i + 1,
                        mux
                    );
                }
            }
            let front = match gain {
                RfGainMode::Normal => 1,
                RfGainMode::Preamp => 2,
                RfGainMode::Attenuator => 4,
            };
            assert!(
                pins_match(p0, p1, Mux::of(7), front),
                "case {} front B{}",
                i + 1,
                front
            );
        }
        bpf.rf_gain_mode = RfGainMode::Normal;
        bpf.frequency = 1_800_000;
        let base = bpf.gpio_for();
        bpf.frequency = 2_443_000;
        assert_eq!(bpf.gpio_for(), base);
        bpf.frequency = 3_000_000;
        assert_ne!(bpf.gpio_for(), base);
        assert_eq!(Bpf::front_pin(true, RfGainMode::Attenuator, true), 3);
        assert_eq!(Bpf::front_pin(true, RfGainMode::Preamp, false), 1);
        assert_eq!(Bpf::front_pin(false, RfGainMode::Attenuator, true), 4);
    }

    #[test]
    fn tx_bypasses_hpf_and_bpf() {
        let i2c: PeripheralsI2cMutex = std::boxed::Box::leak(std::boxed::Box::new(
            embassy_sync::mutex::Mutex::new(crate::MockI2C),
        ));
        let mut bpf = Bpf::new(i2c, I2cAddress::new(0x23));
        for hz in [14_200_000, 1_800_000, 45_000_000] {
            bpf.frequency = hz;
            bpf.mode = Mode::Tx;
            let (p0, p1) = bpf.gpio_for();
            assert!(pins_match(p0, p1, Mux::of(3), 1), "{} Hz HPF", hz);
            assert!(pins_match(p0, p1, Mux::of(5), 3), "{} Hz BPF", hz);
            for mux in [1, 2, 4] {
                assert!(
                    is_high(p0, p1, Mux::of(mux).oe.unwrap()),
                    "{} Hz U{} OE",
                    hz,
                    mux
                );
            }
            assert!(pins_match(p0, p1, Mux::of(7), 1), "{} Hz front", hz);
            bpf.mode = Mode::Rx;
            assert_ne!(bpf.gpio_for(), (p0, p1), "{} Hz RX differs", hz);
        }
    }

    fn bpf_with(mode: Mode, hz: u32, presel: PreselectorMode) -> Bpf {
        let i2c: PeripheralsI2cMutex = std::boxed::Box::leak(std::boxed::Box::new(
            embassy_sync::mutex::Mutex::new(crate::MockI2C),
        ));
        let mut bpf = Bpf::new(i2c, I2cAddress::new(0x23));
        bpf.mode = mode;
        bpf.frequency = hz;
        bpf.preselector = presel;
        bpf
    }

    #[test]
    fn preselector_defaults_to_pre2() {
        let i2c: PeripheralsI2cMutex = std::boxed::Box::leak(std::boxed::Box::new(
            embassy_sync::mutex::Mutex::new(crate::MockI2C),
        ));
        let bpf = Bpf::new(i2c, I2cAddress::new(0x23));
        assert_eq!(bpf.preselector, PreselectorMode::Pre2);
    }

    #[test]
    fn rx_routing_per_preselector_mode() {
        for (hz, hpf, hpf_pin, bpf_mux, bpf_pin) in [
            (1_800_000u32, 1u8, 1u8, 4u8, 1u8),
            (7_100_000, 1, 3, 4, 3),
            (14_200_000, 2, 1, 5, 1),
            (21_200_000, 2, 3, 5, 4),
            (45_000_000, 3, 2, 5, 3),
            (100_000_000, 3, 1, 5, 3),
        ] {
            let (p0, p1) = bpf_with(Mode::Rx, hz, PreselectorMode::Pre2).gpio_for();
            assert!(pins_match(p0, p1, Mux::of(hpf), hpf_pin), "{hz} pre2 hpf");
            assert!(pins_match(p0, p1, Mux::of(bpf_mux), bpf_pin), "{hz} pre2 bpf");

            let (p0, p1) = bpf_with(Mode::Rx, hz, PreselectorMode::Pre1).gpio_for();
            assert!(pins_match(p0, p1, Mux::of(hpf), hpf_pin), "{hz} pre1 hpf");
            assert!(pins_match(p0, p1, Mux::of(5), 3), "{hz} pre1 bpf bypass");
            for mux in [4] {
                assert!(is_high(p0, p1, Mux::of(mux).oe.unwrap()), "{hz} pre1 U{mux}");
            }

            let (p0, p1) = bpf_with(Mode::Rx, hz, PreselectorMode::Off).gpio_for();
            assert!(pins_match(p0, p1, Mux::of(3), 1), "{hz} off hpf bypass");
            assert!(pins_match(p0, p1, Mux::of(5), 3), "{hz} off bpf bypass");
            for mux in [1, 2, 4] {
                assert!(is_high(p0, p1, Mux::of(mux).oe.unwrap()), "{hz} off U{mux}");
            }
        }
    }

    #[test]
    fn tx_bypass_holds_in_every_preselector_mode() {
        let reference = bpf_with(Mode::Tx, 14_200_000, PreselectorMode::Pre2).gpio_for();
        for presel in [PreselectorMode::Off, PreselectorMode::Pre1, PreselectorMode::Pre2] {
            for hz in [1_800_000, 14_200_000, 45_000_000] {
                let (p0, p1) = bpf_with(Mode::Tx, hz, presel).gpio_for();
                assert!(pins_match(p0, p1, Mux::of(3), 1), "{presel:?} {hz} HPF");
                assert!(pins_match(p0, p1, Mux::of(5), 3), "{presel:?} {hz} BPF");
                assert_eq!((p0, p1), reference, "{presel:?} {hz}");
            }
        }
    }

    #[test]
    fn preselector_change_during_tx_keeps_tx_and_applies_on_rx() {
        futures::executor::block_on(async {
            let mut bpf = bpf_with(Mode::Tx, 14_200_000, PreselectorMode::Pre2);
            bpf.update(BpfDepChange::frequency { from: 0, to: 14_200_000 })
                .await
                .unwrap();
            let tx_image = (bpf.last_tca0, bpf.last_tca1);
            for presel in [PreselectorMode::Off, PreselectorMode::Pre1, PreselectorMode::Pre2] {
                let from = bpf.preselector;
                bpf.preselector = presel;
                bpf.update(BpfDepChange::preselector { from, to: presel })
                    .await
                    .unwrap();
                assert_eq!((bpf.last_tca0, bpf.last_tca1), tx_image, "{presel:?}");
            }
            bpf.preselector = PreselectorMode::Off;
            bpf.update(BpfDepChange::preselector {
                from: PreselectorMode::Pre2,
                to: PreselectorMode::Off,
            })
            .await
            .unwrap();
            let from = bpf.mode;
            bpf.mode = Mode::Rx;
            bpf.update(BpfDepChange::mode { from, to: Mode::Rx }).await.unwrap();
            let (p0, p1) = (bpf.last_tca0, bpf.last_tca1);
            assert!(pins_match(p0, p1, Mux::of(3), 1));
            assert!(pins_match(p0, p1, Mux::of(5), 3));
            assert!(pins_match(p0, p1, Mux::of(7), 1));
        });
    }

    #[test]
    fn band_change_keeps_preselector_mode() {
        futures::executor::block_on(async {
            let mut bpf = bpf_with(Mode::Rx, 1_800_000, PreselectorMode::Pre1);
            for hz in [14_200_000, 45_000_000, 3_550_000] {
                let from = bpf.frequency;
                bpf.frequency = hz;
                bpf.update(BpfDepChange::frequency { from, to: hz }).await.unwrap();
                assert_eq!(bpf.preselector, PreselectorMode::Pre1);
                assert_eq!((bpf.last_tca0, bpf.last_tca1), bpf.gpio_for());
                let (p0, p1) = (bpf.last_tca0, bpf.last_tca1);
                assert!(pins_match(p0, p1, Mux::of(5), 3), "{hz} bpf bypass");
            }
        });
    }

    #[test]
    fn update_writes_tca_and_does_not_stick() {
        futures::executor::block_on(async {
            let i2c: PeripheralsI2cMutex = std::boxed::Box::leak(std::boxed::Box::new(
                embassy_sync::mutex::Mutex::new(crate::MockI2C),
            ));
            let mut bpf = Bpf::new(i2c, I2cAddress::new(0x23));
            bpf.mode = Mode::Rx;
            bpf.rf_gain_mode = RfGainMode::Normal;
            bpf.frequency = 0;
            bpf.update(BpfDepChange::frequency {
                from: 1_800_000,
                to: 0,
            })
            .await
            .unwrap();
            let zero = bpf.gpio_for();
            assert_eq!((bpf.last_tca0, bpf.last_tca1), zero);
            crate::MockI2C::clear_writes();

            let mut prev = zero;
            for hz in [1_800_000, 2_000_000, 3_550_000, 14_200_000] {
                let from = bpf.frequency;
                bpf.frequency = hz;
                bpf.update(BpfDepChange::frequency { from, to: hz })
                    .await
                    .unwrap();
                let want = bpf.gpio_for();
                assert_eq!((bpf.last_tca0, bpf.last_tca1), want, "{hz}");
                let wrote = crate::MockI2C::writes();
                if want == prev {
                    assert!(wrote.is_empty(), "{hz} same band must not rewrite");
                } else {
                    assert_eq!(
                        wrote.as_slice(),
                        &[(0x23, 0x02, want.0), (0x23, 0x03, want.1)],
                        "{hz}"
                    );
                }
                crate::MockI2C::clear_writes();
                prev = want;
            }

            bpf.frequency = 14_200_000;
            bpf.update(BpfDepChange::frequency {
                from: 45_000_000,
                to: 14_200_000,
            })
            .await
            .unwrap();
            crate::MockI2C::clear_writes();

            for gain in [
                RfGainMode::Attenuator,
                RfGainMode::Preamp,
                RfGainMode::Normal,
            ] {
                let from = bpf.rf_gain_mode;
                bpf.rf_gain_mode = gain;
                bpf.update(BpfDepChange::rf_gain_mode { from, to: gain })
                    .await
                    .unwrap();
                let want = bpf.gpio_for();
                assert_eq!((bpf.last_tca0, bpf.last_tca1), want);
                assert_eq!(
                    crate::MockI2C::writes().as_slice(),
                    &[(0x23, 0x02, want.0), (0x23, 0x03, want.1)]
                );
                crate::MockI2C::clear_writes();
            }
        });
    }
}
