use core::sync::atomic::{AtomicU32, Ordering};
use druzhba_common::protocol_types::ScreenTimingStats;

struct ScreenAccum {
    render_sum_us: AtomicU32,
    render_max_us: AtomicU32,
    render_count: AtomicU32,
    present_sum_us: AtomicU32,
    present_max_us: AtomicU32,
    present_count: AtomicU32,
    spi_wait_sum_us: AtomicU32,
    spi_wait_max_us: AtomicU32,
}

impl ScreenAccum {
    const fn new() -> Self {
        Self {
            render_sum_us: AtomicU32::new(0),
            render_max_us: AtomicU32::new(0),
            render_count: AtomicU32::new(0),
            present_sum_us: AtomicU32::new(0),
            present_max_us: AtomicU32::new(0),
            present_count: AtomicU32::new(0),
            spi_wait_sum_us: AtomicU32::new(0),
            spi_wait_max_us: AtomicU32::new(0),
        }
    }
}

static SCREENS: [ScreenAccum; 3] = [
    ScreenAccum::new(),
    ScreenAccum::new(),
    ScreenAccum::new(),
];

pub struct FrameTiming;

impl FrameTiming {
    pub fn record_render(index: usize, us: u32) {
        let Some(acc) = SCREENS.get(index) else {
            return;
        };
        acc.render_sum_us.fetch_add(us, Ordering::Relaxed);
        AccMax::fetch_max(&acc.render_max_us, us);
        acc.render_count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_present(index: usize, present_us: u32, spi_wait_us: u32) {
        let Some(acc) = SCREENS.get(index) else {
            return;
        };
        acc.present_sum_us.fetch_add(present_us, Ordering::Relaxed);
        AccMax::fetch_max(&acc.present_max_us, present_us);
        acc.present_count.fetch_add(1, Ordering::Relaxed);
        acc.spi_wait_sum_us
            .fetch_add(spi_wait_us, Ordering::Relaxed);
        AccMax::fetch_max(&acc.spi_wait_max_us, spi_wait_us);
    }

    pub fn take_window() -> [ScreenTimingStats; 3] {
        [
            Self::take_one(0),
            Self::take_one(1),
            Self::take_one(2),
        ]
    }

    fn take_one(index: usize) -> ScreenTimingStats {
        let acc = &SCREENS[index];
        let render_count = acc.render_count.swap(0, Ordering::Relaxed);
        let present_count = acc.present_count.swap(0, Ordering::Relaxed);
        let render_sum = acc.render_sum_us.swap(0, Ordering::Relaxed);
        let present_sum = acc.present_sum_us.swap(0, Ordering::Relaxed);
        let spi_wait_sum = acc.spi_wait_sum_us.swap(0, Ordering::Relaxed);
        let render_max = acc.render_max_us.swap(0, Ordering::Relaxed);
        let present_max = acc.present_max_us.swap(0, Ordering::Relaxed);
        let spi_wait_max = acc.spi_wait_max_us.swap(0, Ordering::Relaxed);

        ScreenTimingStats {
            render_avg_us: AvgUs::from_sum(render_sum, render_count),
            render_max_us: AvgUs::clamp_u16(render_max),
            present_avg_us: AvgUs::from_sum(present_sum, present_count),
            present_max_us: AvgUs::clamp_u16(present_max),
            spi_wait_avg_us: AvgUs::from_sum(spi_wait_sum, present_count),
            spi_wait_max_us: AvgUs::clamp_u16(spi_wait_max),
        }
    }
}

struct AccMax;

impl AccMax {
    fn fetch_max(slot: &AtomicU32, value: u32) {
        let mut cur = slot.load(Ordering::Relaxed);
        while value > cur {
            match slot.compare_exchange_weak(cur, value, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break,
                Err(observed) => cur = observed,
            }
        }
    }
}

struct AvgUs;

impl AvgUs {
    fn from_sum(sum: u32, count: u32) -> u16 {
        if count == 0 {
            0
        } else {
            Self::clamp_u16(sum / count)
        }
    }

    fn clamp_u16(us: u32) -> u16 {
        us.min(u16::MAX as u32) as u16
    }
}
