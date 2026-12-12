//! Knob layers and encoder-push classification for the adopted control scheme
//! (docs/controls/README.md, section 3.2). Pure state: the encoder task owns a
//! `KnobLayers`, the buttons task owns a `PushClassifier`.

use crate::front_panel::types::{ButtonFunction, EncoderFunction};
use common::PlatformMutex;
use embassy_sync::signal::Signal;

/// One threshold for every encoder push.
pub const LONG_PRESS_MS: u64 = 1000;
/// An alternate layer falls back to its primary after this long without a turn.
pub const ALT_IDLE_MS: u64 = 10_000;
pub const VFO_FINE_HZ: i32 = 10;
pub const VFO_COARSE_HZ: i32 = 1_000;

/// Raw units one detent moves, so each detent changes the shown value by one
/// step. The percent legends (SQL, IF, MIC, NR, NB, PWR) show
/// `raw * 100 / 1000`; at the old 4 per detent they moved only every second or
/// third detent. Shift is in Hz (Icom PBT steps 50 Hz; 4 Hz took 250 detents to
/// ±1 kHz). RIT/XIT: 4 raw = 40 Hz, a 0.04 kHz step on screen. Volume scales in
/// its own arbiter (whole percents, accelerated).
pub fn detent_units(f: EncoderFunction) -> i16 {
    use EncoderFunction::*;
    match f {
        Squelch | IfGain | Microphone | RfPower | NrLevel | NbLevel => PERCENT_STEP,
        DspShift => SHIFT_STEP_HZ,
        Clarifier => CLARIFIER_STEP,
        FilterWidth | Band | Vfo | Menu | Volume => 1,
        _ => LEGACY_STEP,
    }
}

pub const PERCENT_STEP: i16 = 10;
pub const SHIFT_STEP_HZ: i16 = 50;
pub const CLARIFIER_STEP: i16 = 4;
const LEGACY_STEP: i16 = 4;

/// Adds `delta` to a delta command its arbiter has not taken yet. A plain
/// `signal` overwrites, and the encoder task can drain several queued detents
/// before the arbiter runs, so fast turns lost steps. A pending command of
/// another kind (a toggle, a set) is replaced, as before.
pub fn accumulate<T>(
    cmd: &Signal<PlatformMutex, T>,
    delta: i16,
    as_delta: impl Fn(&T) -> Option<i16>,
    make: impl Fn(i16) -> T,
) {
    let pending = cmd.try_take().as_ref().and_then(as_delta).unwrap_or(0);
    cmd.signal(make(pending.saturating_add(delta)));
}

/// A value knob whose outer ring has an alternate function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Knob {
    /// SW6 outer: RF power, alternate MIC gain.
    Power,
    /// SW12 outer: squelch, alternate IF gain.
    Squelch,
    /// SW11 outer: DSP shift, alternate NR level.
    Shift,
}

impl Knob {
    fn slot(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KnobSnapshot {
    pub power_alt: bool,
    pub squelch_alt: bool,
    pub shift_alt: bool,
    pub vfo_lock: bool,
    pub vfo_coarse: bool,
    pub muted: bool,
}

pub struct KnobLayers {
    alt_until: [Option<u64>; 3],
    pub vfo_lock: bool,
    pub vfo_coarse: bool,
    pub muted: bool,
}

impl KnobLayers {
    pub const fn new() -> Self {
        Self {
            alt_until: [None; 3],
            vfo_lock: false,
            vfo_coarse: false,
            muted: false,
        }
    }

    pub fn is_alt(&self, k: Knob) -> bool {
        self.alt_until[k.slot()].is_some()
    }

    pub fn toggle_alt(&mut self, k: Knob, now_ms: u64) {
        let slot = &mut self.alt_until[k.slot()];
        *slot = match slot {
            Some(_) => None,
            None => Some(now_ms + ALT_IDLE_MS),
        };
    }

    /// The function a ring drives right now. A turn on an alternate keeps it
    /// alive; a locked VFO resolves to nothing.
    pub fn resolve(&mut self, f: EncoderFunction, now_ms: u64) -> Option<EncoderFunction> {
        use EncoderFunction::*;
        let (knob, alt) = match f {
            Vfo if self.vfo_lock => return None,
            RfPower => (Knob::Power, Microphone),
            Squelch => (Knob::Squelch, IfGain),
            DspShift => (Knob::Shift, NrLevel),
            other => return Some(other),
        };
        match &mut self.alt_until[knob.slot()] {
            Some(until) => {
                *until = now_ms + ALT_IDLE_MS;
                Some(alt)
            }
            None => Some(f),
        }
    }

    /// Drops alternates idle past their deadline. Returns true when one changed.
    pub fn expire(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        for slot in self.alt_until.iter_mut() {
            if matches!(slot, Some(until) if *until <= now_ms) {
                *slot = None;
                changed = true;
            }
        }
        changed
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.alt_until.iter().flatten().copied().min()
    }

    pub fn vfo_step_hz(&self) -> i32 {
        if self.vfo_coarse {
            VFO_COARSE_HZ
        } else {
            VFO_FINE_HZ
        }
    }

    pub fn snapshot(&self) -> KnobSnapshot {
        KnobSnapshot {
            power_alt: self.is_alt(Knob::Power),
            squelch_alt: self.is_alt(Knob::Squelch),
            shift_alt: self.is_alt(Knob::Shift),
            vfo_lock: self.vfo_lock,
            vfo_coarse: self.vfo_coarse,
            muted: self.muted,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Push {
    Short(ButtonFunction),
    Long(ButtonFunction),
}

#[derive(Clone, Copy)]
struct Held {
    function: ButtonFunction,
    since_ms: u64,
    long_fired: bool,
}

/// Short fires on release under `LONG_PRESS_MS`; long fires once, as soon as
/// the push has been held that long.
pub struct PushClassifier {
    held: [Option<Held>; 5],
}

impl PushClassifier {
    pub const fn new() -> Self {
        Self { held: [None; 5] }
    }

    pub fn is_knob_push(f: ButtonFunction) -> bool {
        matches!(
            f,
            ButtonFunction::MultiPush
                | ButtonFunction::VfoPush
                | ButtonFunction::DspPush
                | ButtonFunction::ClarifierPush
                | ButtonFunction::AfPush
        )
    }

    pub fn press(&mut self, function: ButtonFunction, now_ms: u64) {
        self.release_slot(function);
        if let Some(slot) = self.held.iter_mut().find(|h| h.is_none()) {
            *slot = Some(Held {
                function,
                since_ms: now_ms,
                long_fired: false,
            });
        }
    }

    pub fn release(&mut self, function: ButtonFunction, now_ms: u64) -> Option<Push> {
        let h = self.release_slot(function)?;
        if h.long_fired {
            None
        } else if now_ms.saturating_sub(h.since_ms) >= LONG_PRESS_MS {
            Some(Push::Long(function))
        } else {
            Some(Push::Short(function))
        }
    }

    pub fn poll(&mut self, now_ms: u64) -> Option<Push> {
        for h in self.held.iter_mut().flatten() {
            if !h.long_fired && now_ms.saturating_sub(h.since_ms) >= LONG_PRESS_MS {
                h.long_fired = true;
                return Some(Push::Long(h.function));
            }
        }
        None
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.held
            .iter()
            .flatten()
            .filter(|h| !h.long_fired)
            .map(|h| h.since_ms + LONG_PRESS_MS)
            .min()
    }

    fn release_slot(&mut self, function: ButtonFunction) -> Option<Held> {
        self.held
            .iter_mut()
            .find(|h| matches!(h, Some(x) if x.function == function))
            .and_then(|slot| slot.take())
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    extern crate std;
    use super::*;
    use crate::front_panel::config::{default_button_mapping, default_encoder_mapping};
    use EncoderFunction as E;

    #[test]
    fn rings_and_pushes_follow_the_adopted_scheme() {
        let enc = default_encoder_mapping();
        let want = [
            (0, E::Vfo),
            (1, E::Squelch),
            (2, E::Volume),
            (3, E::RfPower),
            (4, E::FilterWidth),
            (5, E::Band),
            (6, E::Menu),
            (7, E::Clarifier),
            (8, E::DspShift),
        ];
        for (id, f) in want {
            assert_eq!(enc.get(id), Some(f), "ring id {id}");
        }
        let btn = default_button_mapping();
        let want = [
            (4, ButtonFunction::NoiseReduction),
            (7, ButtonFunction::DspPush),
            (8, ButtonFunction::MultiPush),
            (9, ButtonFunction::ClarifierPush),
            (10, ButtonFunction::AfPush),
            (11, ButtonFunction::VfoPush),
        ];
        for (id, f) in want {
            assert_eq!(btn.get(id), Some(f), "push id {id}");
            assert_eq!(PushClassifier::is_knob_push(f), id >= 7);
        }
    }

    #[test]
    fn alternates_resolve_and_revert_when_idle() {
        let mut k = KnobLayers::new();
        assert_eq!(k.resolve(E::RfPower, 0), Some(E::RfPower));
        k.toggle_alt(Knob::Power, 0);
        assert_eq!(k.resolve(E::RfPower, 5_000), Some(E::Microphone));
        assert!(!k.expire(ALT_IDLE_MS + 4_999));
        assert!(k.expire(ALT_IDLE_MS + 5_000));
        assert_eq!(k.resolve(E::RfPower, 20_000), Some(E::RfPower));

        k.toggle_alt(Knob::Squelch, 0);
        k.toggle_alt(Knob::Shift, 100);
        assert_eq!(k.resolve(E::Squelch, 1), Some(E::IfGain));
        assert_eq!(k.resolve(E::DspShift, 1), Some(E::NrLevel));
        assert_eq!(k.next_deadline(), Some(1 + ALT_IDLE_MS));
        k.toggle_alt(Knob::Squelch, 2);
        assert_eq!(k.resolve(E::Squelch, 3), Some(E::Squelch));
        assert_eq!(k.resolve(E::Volume, 3), Some(E::Volume));
    }

    #[test]
    fn locked_vfo_ignores_turns_and_step_toggles() {
        let mut k = KnobLayers::new();
        assert_eq!(k.vfo_step_hz(), VFO_FINE_HZ);
        k.vfo_coarse = true;
        assert_eq!(k.vfo_step_hz(), VFO_COARSE_HZ);
        k.vfo_lock = true;
        assert_eq!(k.resolve(E::Vfo, 0), None);
        assert_eq!(k.resolve(E::Band, 0), Some(E::Band));
        assert!(k.snapshot().vfo_lock && k.snapshot().vfo_coarse);
    }

    #[test]
    fn short_and_long_pushes() {
        let mut c = PushClassifier::new();
        let m = ButtonFunction::MultiPush;
        c.press(m, 0);
        assert_eq!(c.next_deadline(), Some(LONG_PRESS_MS));
        assert_eq!(c.poll(LONG_PRESS_MS - 1), None);
        assert_eq!(c.release(m, 300), Some(Push::Short(m)));
        assert_eq!(c.next_deadline(), None);

        c.press(m, 1_000);
        assert_eq!(c.poll(1_000 + LONG_PRESS_MS), Some(Push::Long(m)));
        assert_eq!(c.poll(5_000), None);
        assert_eq!(c.release(m, 5_000), None);

        let v = ButtonFunction::VfoPush;
        c.press(v, 0);
        assert_eq!(c.release(v, LONG_PRESS_MS + 10), Some(Push::Long(v)));
        assert_eq!(c.release(v, 0), None);
    }

    /// The legends show percent as `raw * 100 / 1000`.
    fn shown_pct(raw: i16) -> i16 {
        raw * 100 / 1000
    }

    #[test]
    fn every_value_ring_moves_one_shown_step_per_detent() {
        // Every function on a physical ring or its alternate.
        let map = default_encoder_mapping();
        let rings: std::vec::Vec<E> = (0..=8u8)
            .filter_map(|id| map.get(id))
            .chain([E::IfGain, E::Microphone, E::NrLevel])
            .collect();
        for f in rings {
            let u = detent_units(f);
            match f {
                E::Squelch | E::IfGain | E::Microphone | E::NrLevel => {
                    assert_eq!(shown_pct(u), 1, "{f:?}")
                }
                // PWR shows centipercent / 100 = raw * 10000 / 1000 / 100.
                E::RfPower => assert_eq!(u as i32 * 10_000 / 1000 / 100, 1),
                // SFT shows Hz; RIT/XIT shows 10 Hz digits, 10 Hz per raw unit.
                E::DspShift => assert_eq!(u, SHIFT_STEP_HZ),
                E::Clarifier => assert_eq!(u, CLARIFIER_STEP),
                E::FilterWidth | E::Band | E::Vfo | E::Menu | E::Volume => assert_eq!(u, 1, "{f:?}"),
                other => panic!("ring {other:?} has no detent rule"),
            }
        }
    }

    #[test]
    fn queued_detents_accumulate_instead_of_overwriting() {
        static CMD: Signal<PlatformMutex, i16> = Signal::new();
        for d in [10, 10, -30, 40] {
            accumulate(&CMD, d, |v| Some(*v), |d| d);
        }
        assert_eq!(CMD.try_take(), Some(30));

        #[derive(Debug, PartialEq)]
        enum Cmd {
            Delta(i16),
            Toggle,
        }
        static ENUM: Signal<PlatformMutex, Cmd> = Signal::new();
        let delta = |c: &Cmd| match c {
            Cmd::Delta(d) => Some(*d),
            Cmd::Toggle => None,
        };
        ENUM.signal(Cmd::Toggle);
        accumulate(&ENUM, 10, delta, Cmd::Delta);
        accumulate(&ENUM, 10, delta, Cmd::Delta);
        assert_eq!(ENUM.try_take(), Some(Cmd::Delta(20)));
    }

    /// One MULTI detent must reach exactly one consumer: the cursor task routes
    /// it (browse, edit or menu). The menu sender used to subscribe as well,
    /// so the open menu scrolled two rows per detent.
    #[test]
    fn multi_detents_have_one_consumer() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut consumers = std::vec::Vec::new();
        let mut stack = std::vec![root];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let src = std::fs::read_to_string(&path).unwrap();
                    if src.contains(concat!("MENU_ENCODER_EVENTS", ".receive")) {
                        consumers.push(path);
                    }
                }
            }
        }
        assert_eq!(consumers.len(), 1, "MULTI detent consumers: {consumers:?}");
        assert!(consumers[0].ends_with("cursor.rs"), "{consumers:?}");
    }
}
