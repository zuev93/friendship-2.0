//! Knob layers and encoder-push classification for the adopted control scheme
//! (docs/controls/README.md, section 3.2). Pure state: the encoder task owns a
//! `KnobLayers`, the buttons task owns a `PushClassifier`.

use crate::front_panel::types::{ButtonFunction, EncoderFunction};

/// One threshold for every encoder push.
pub const LONG_PRESS_MS: u64 = 1000;
/// An alternate layer falls back to its primary after this long without a turn.
pub const ALT_IDLE_MS: u64 = 10_000;
pub const VFO_FINE_HZ: i32 = 10;
pub const VFO_COARSE_HZ: i32 = 1_000;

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
}
