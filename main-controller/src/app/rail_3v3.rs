use embassy_time::{Duration, Instant};

use crate::app::events::MODE;
use crate::app::types::Mode;
use crate::control_board::events::{PowerTelemetry, POWER_TELEMETRY, RAIL_3V3_ENABLED};

const ENABLE_MV: u32 = 2700;
const DISABLE_MV: u32 = 2500;
const UVLO_HITS: u8 = 4;
const UVLO_BLANK: Duration = Duration::from_millis(200);
const RETRY: Duration = Duration::from_millis(500);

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
        match change {
            Rail3v3DepChange::mode { to: Mode::StandBy, .. } => {
                self.good = false;
                self.uvlo_hits = 0;
            }
            Rail3v3DepChange::mode { .. } => {}
            Rail3v3DepChange::telem { .. } => self.check_voltage(Instant::now()),
        }
        let enabled = self.good && !matches!(self.mode, Mode::Booting | Mode::StandBy);
        if enabled != self.enabled {
            self.enabled = enabled;
            RAIL_3V3_ENABLED.sender().send(enabled);
        }
        Ok(())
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
