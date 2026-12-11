use embassy_time::{Duration, Instant};

use crate::app::events::{MODE, RAIL_SETTLED};
use crate::app::types::{Mode, WarmUpPhase};
use crate::control_board::events::{
    PowerTelemetry, POWER_TELEMETRY, RAIL_3V3_ENABLED, RAIL_3V3_MAX_MA,
};

const ENABLE_MV: u32 = 2700;
const DISABLE_MV: u32 = 2500;
const UVLO_HITS: u8 = 4;
const UVLO_BLANK: Duration = Duration::from_millis(200);
const RETRY: Duration = Duration::from_millis(500);

/// Wait between the switched +3V3 enable and the first I2C access to the
/// main-board chips (Si5351A, PCA9536, ADS1015, MCP4725, MCP4728).
///
/// Rail: control_schem U7 TMI6240 (EN = V3.3_EN from PD15, SS = 10 nF C20).
/// TMI6240 V1.0 Table 1 (soft-start 10%..90%, VIN = 3.3 V, CSS = 10 nF): 994 us.
/// The datasheet gives no EN-to-output turn-on delay; none is assumed.
///
/// Chips (time from stable VDD to I2C ready):
/// - Si5351A-B: Si5351-B datasheet, Power-up Time TRDY (VDD min to valid
///   output clock): 2 ms typ, 10 ms max. No separate I2C-ready time is given,
///   so TRDY max is used. This dominates.
/// - ADS1015: SBAS473 section 9.3.1: wait about 50 us after VDD is stable.
/// - MCP4725: DS22039 power-up time TPU 2.5 us typ (VDD = 5 V; no 3.3 V figure).
/// - PCA9536: NXP datasheet section 6.2: POR releases at VPOR (2.2 V max);
///   no time figure is given. NOT FOUND.
/// - MCP4728: DS22187 section 4.1: POR at VPOR (2.2 V typ); no power-up time
///   figure is given. NOT FOUND.
///
/// 1 ms soft-start + 10 ms Si5351A TRDY = 11 ms, doubled for the
/// enable-signal latency and the missing figures above: 22 ms.
const MAIN_BOARD_POWER_UP_DELAY: Duration = Duration::from_millis(22);

#[derive(Debug, defmt::Format)]
pub enum Rail3v3Error {}

/// Switched 3V3 decision (`RAIL_3V3_ENABLED`): on outside Booting/StandBy while
/// the rail is good, with a UVLO trip (blanked for inrush) and a retry delay.
#[druzhba_macros::module(error = Rail3v3Error)]
pub struct Rail3v3 {
    good: bool,
    uvlo_hits: u8,
    blank_until: Instant,
    retry_after: Instant,
    enabled: bool,
    enabled_at: Instant,
    settled_sent: bool,

    #[dep(MODE)]
    mode: Mode,

    #[dep(POWER_TELEMETRY)]
    telem: PowerTelemetry,
}

impl Rail3v3 {
    pub fn new() -> Self {
        Self {
            good: false,
            uvlo_hits: 0,
            blank_until: Instant::from_ticks(0),
            retry_after: Instant::from_ticks(0),
            enabled: false,
            enabled_at: Instant::from_ticks(0),
            settled_sent: false,
            mode: Mode::Booting,
            telem: PowerTelemetry::default(),
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        _mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, Self>,
        _spawner: embassy_executor::SendSpawner,
    ) {
    }

    async fn update(&mut self, change: Rail3v3DepChange) -> Result<(), Rail3v3Error> {
        let mut fresh_sample = false;
        match change {
            Rail3v3DepChange::mode { to: Mode::StandBy, .. } => {
                self.good = false;
                self.uvlo_hits = 0;
            }
            Rail3v3DepChange::mode { .. } => {}
            Rail3v3DepChange::telem { .. } => {
                self.check_voltage(Instant::now());
                fresh_sample = true;
            }
        }
        let enabled = self.good && !matches!(self.mode, Mode::Booting | Mode::StandBy);
        if enabled != self.enabled {
            self.enabled = enabled;
            self.enabled_at = Instant::now();
            self.settled_sent = false;
            RAIL_3V3_ENABLED.sender().send(enabled);
        }
        if fresh_sample {
            self.signal_settled();
        }
        Ok(())
    }

    /// Settled: in PowerSettle, a telemetry sample taken at least
    /// `MAIN_BOARD_POWER_UP_DELAY` after the enable shows the rail still good
    /// (>= ENABLE_MV, no UVLO trip). The sample period (50 ms) alone does not
    /// guarantee the delay, so it is checked explicitly.
    fn signal_settled(&mut self) {
        if self.settled_sent
            || !self.enabled
            || self.telem.rail_3v3_current_ma > RAIL_3V3_MAX_MA
            || self.mode != Mode::WarmUp(WarmUpPhase::PowerSettle)
            || Instant::now() < self.enabled_at + MAIN_BOARD_POWER_UP_DELAY
        {
            return;
        }
        self.settled_sent = true;
        RAIL_SETTLED.signal(());
    }

    fn check_voltage(&mut self, now: Instant) {
        let voltage_mv = self.telem.rail_3v3_voltage_mv;
        if !self.good {
            if voltage_mv >= ENABLE_MV && now >= self.retry_after {
                self.good = true;
                self.uvlo_hits = 0;
                self.blank_until = now + UVLO_BLANK;
            }
            return;
        }
        if now < self.blank_until || voltage_mv >= DISABLE_MV {
            self.uvlo_hits = 0;
            return;
        }
        self.uvlo_hits = self.uvlo_hits.saturating_add(1);
        if self.uvlo_hits >= UVLO_HITS {
            common::log_warn!(mod: "Power", "3V3 UVLO trip: {} mV (inrush/load)", voltage_mv);
            self.good = false;
            self.uvlo_hits = 0;
            self.retry_after = now + RETRY;
        }
    }
}
