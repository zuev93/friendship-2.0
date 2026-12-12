/// An operator setting a waterfall sweep can override on the hardware for a
/// moment. `shown` is what the operator set (panel, CAT, scan); `active` is
/// what the hardware runs: the sweep's value while one runs, else `shown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swept<T> {
    shown: T,
    sweep: Option<T>,
}

impl<T: Copy> Swept<T> {
    pub const fn new(value: T) -> Self {
        Self { shown: value, sweep: None }
    }

    pub fn shown(&self) -> T {
        self.shown
    }

    pub fn active(&self) -> T {
        self.sweep.unwrap_or(self.shown)
    }

    pub fn sweeping(&self) -> bool {
        self.sweep.is_some()
    }

    /// The operator changed it. The hardware follows at once, or when the
    /// sweep ends.
    pub fn set(&mut self, value: T) {
        self.shown = value;
    }

    /// A sweep starts or moves (`Some`) or ends (`None`).
    pub fn sweep(&mut self, value: Option<T>) {
        self.sweep = value;
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn a_sweep_moves_only_the_hardware_and_ends_on_the_latest_setting() {
        let mut f = Swept::new(14_200_000u32);
        f.sweep(Some(14_150_000));
        assert_eq!((f.shown(), f.active()), (14_200_000, 14_150_000));
        f.sweep(Some(14_160_000));
        assert_eq!(f.shown(), 14_200_000, "sweep bins never reach the panel");
        // The operator turns the VFO mid-sweep: shown follows at once, the
        // hardware stays on the sweep until it ends.
        f.set(14_200_010);
        assert_eq!((f.shown(), f.active()), (14_200_010, 14_160_000));
        f.sweep(None);
        assert_eq!((f.shown(), f.active()), (14_200_010, 14_200_010));
        assert!(!f.sweeping());
    }
}
