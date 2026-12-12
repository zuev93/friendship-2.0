use druzhba_macros::instrumented;
use crate::runtime_stats::TaskId;
use embassy_futures::select::{select3, Either3};
use common::PlatformMutex;
use embassy_sync::signal::Signal;

use crate::app::{
    events::{BAND, FREQUENCY, RSSI_FAST_MODE, SWEEP_REQUEST, TUNED_FREQUENCY},
    tasks::arbiters::Swept,
    types::{Band, Frequency, SweepRequest},
};

const MIN_FREQ: Frequency = 0;
const MAX_FREQ: Frequency = 50_000_000;

pub enum BandCommand {
    Up,
    Down,
    Set(Band),
}

pub enum FrequencyCommand {
    Delta(i32),
    SetAbsolute(Frequency),
}

pub static FREQUENCY_CMD: Signal<PlatformMutex, FrequencyCommand> = Signal::new();
pub static BAND_CMD: Signal<PlatformMutex, BandCommand> = Signal::new();

#[instrumented(TaskId::FrequencyArbiter)]
#[embassy_executor::task]
pub async fn frequency_arbiter_task() {
    let mut band = Band::Band20m;
    let mut freq = Swept::new(14_200_000 as Frequency);
    let mut sweep_request_rcv = SWEEP_REQUEST.receiver().unwrap();

    // Publish the boot values: the panel and the hardware start from these,
    // not from their own defaults (the panel showed 7.1 MHz until the first
    // VFO detent jumped it to 14.2 MHz).
    BAND.sender().send(band);
    FREQUENCY.sender().send(freq.shown());
    TUNED_FREQUENCY.sender().send(freq.active());

    loop {
        match select3(
            FREQUENCY_CMD.wait(),
            BAND_CMD.wait(),
            sweep_request_rcv.changed(),
        )
        .await
        {
            Either3::First(cmd) => {
                let next = match cmd {
                    FrequencyCommand::Delta(delta) => freq.shown().saturating_add_signed(delta),
                    FrequencyCommand::SetAbsolute(f) => f,
                };
                freq.set(next.clamp(MIN_FREQ, MAX_FREQ));
                if let Some(b) = find_band_for_frequency(freq.shown()) {
                    if b != band {
                        band = b;
                        BAND.sender().send(band);
                    }
                }
                FREQUENCY.sender().send(freq.shown());
                if !freq.sweeping() {
                    TUNED_FREQUENCY.sender().send(freq.active());
                }
            }
            Either3::Second(cmd) => {
                let next = match cmd {
                    BandCommand::Up => {
                        band = band.next();
                        band.lower_frequency()
                    }
                    BandCommand::Down => {
                        band = band.prev();
                        band.upper_frequency()
                    }
                    BandCommand::Set(b) => {
                        band = b;
                        band.lower_frequency()
                    }
                };
                freq.set(next);
                BAND.sender().send(band);
                FREQUENCY.sender().send(freq.shown());
                if !freq.sweeping() {
                    TUNED_FREQUENCY.sender().send(freq.active());
                }
            }
            Either3::Third(req) => {
                match req {
                    SweepRequest::SetFrequency(f) => {
                        if !freq.sweeping() {
                            RSSI_FAST_MODE.sender().send(true);
                        }
                        freq.sweep(Some(f));
                    }
                    SweepRequest::Done => {
                        freq.sweep(None);
                        RSSI_FAST_MODE.sender().send(false);
                    }
                }
                TUNED_FREQUENCY.sender().send(freq.active());
            }
        }
    }
}

const ALL_BANDS: [Band; 9] = [
    Band::Band160m,
    Band::Band80m,
    Band::Band40m,
    Band::Band30m,
    Band::Band20m,
    Band::Band17m,
    Band::Band15m,
    Band::Band12m,
    Band::Band10m,
];

fn find_band_for_frequency(freq: Frequency) -> Option<Band> {
    for band in ALL_BANDS {
        if freq >= band.lower_frequency() && freq <= band.upper_frequency() {
            return Some(band);
        }
    }
    None
}
