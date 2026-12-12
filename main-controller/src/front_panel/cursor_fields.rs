use crate::app::types::PreselectorMode;

use crate::front_panel::types::EncoderFunction;

/// MULTI cursor stops in physical order, left to right across the panel:
/// SPECTRUM legends (SW11 outer, inner), the MAIN strip (row 1, row 2), then
/// the METER legends (SW6 outer, inner; SW12 outer, inner). Outer ring first.
/// The front draws the same indices (`front-panel-controller/src/ui/widgets.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorField {
    Shift,
    Bandwidth,
    Band,
    TransmitMode,
    Agc,
    RfGain,
    Preselector,
    NoiseBlanker,
    Power,
    Clarifier,
    Squelch,
    Volume,
}

impl CursorField {
    pub const ALL: [CursorField; 12] = [
        Self::Shift,
        Self::Bandwidth,
        Self::Band,
        Self::TransmitMode,
        Self::Agc,
        Self::RfGain,
        Self::Preselector,
        Self::NoiseBlanker,
        Self::Power,
        Self::Clarifier,
        Self::Squelch,
        Self::Volume,
    ];
    pub const COUNT: u8 = Self::ALL.len() as u8;
    /// Where a back from browse puts the cursor: the top-centre key on MAIN.
    pub const HOME: u8 = Self::TransmitMode as u8;

    pub fn from_index(index: u8) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    /// Moves the cursor; it stops at both ends instead of wrapping across the panel.
    pub fn step(index: u8, delta: i8) -> u8 {
        (index as i16 + delta as i16).clamp(0, Self::COUNT as i16 - 1) as u8
    }

    /// Fields edited through the same function their knob ring drives (so an
    /// active alternate layer applies), reverted by turning back.
    pub fn ring(self) -> Option<EncoderFunction> {
        match self {
            Self::Shift => Some(EncoderFunction::DspShift),
            Self::Power => Some(EncoderFunction::RfPower),
            Self::Clarifier => Some(EncoderFunction::Clarifier),
            Self::Squelch => Some(EncoderFunction::Squelch),
            Self::NoiseBlanker => Some(EncoderFunction::NbLevel),
            _ => None,
        }
    }
}

pub struct PreselectorControl;

impl PreselectorControl {
    pub fn step(current: PreselectorMode, delta: i8) -> PreselectorMode {
        let next = (current as i16 + delta.signum() as i16).rem_euclid(3) as u8;
        PreselectorMode::from_u8(next).unwrap_or(current)
    }

    pub fn parse(arg: &str) -> Option<PreselectorMode> {
        match arg.trim() {
            "off" | "0" => Some(PreselectorMode::Off),
            "1" => Some(PreselectorMode::Pre1),
            "2" => Some(PreselectorMode::Pre2),
            _ => None,
        }
    }

    pub fn name(mode: PreselectorMode) -> &'static [u8] {
        match mode {
            PreselectorMode::Off => b"presel: off\r\n",
            PreselectorMode::Pre1 => b"presel: 1\r\n",
            PreselectorMode::Pre2 => b"presel: 2\r\n",
        }
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn index_map_is_spatial_and_complete() {
        use CursorField::*;
        let want = [
            Shift, Bandwidth, Band, TransmitMode, Agc, RfGain, Preselector, NoiseBlanker, Power,
            Clarifier, Squelch, Volume,
        ];
        assert_eq!(want.len(), CursorField::COUNT as usize);
        for (i, f) in want.into_iter().enumerate() {
            assert_eq!(CursorField::from_index(i as u8), Some(f));
            assert_eq!(f as u8, i as u8);
        }
        assert_eq!(CursorField::from_index(CursorField::COUNT), None);
        assert_eq!(CursorField::from_index(CursorField::HOME), Some(TransmitMode));
    }

    #[test]
    fn cursor_stops_at_the_panel_edges() {
        assert_eq!(CursorField::step(0, -1), 0);
        assert_eq!(CursorField::step(0, 1), 1);
        assert_eq!(CursorField::step(10, 5), CursorField::COUNT - 1);
        assert_eq!(CursorField::step(CursorField::COUNT - 1, 1), CursorField::COUNT - 1);
        let mut i = 0;
        for _ in 0..CursorField::COUNT {
            i = CursorField::step(i, 1);
        }
        assert_eq!(i, CursorField::COUNT - 1);
    }

    #[test]
    fn encoder_cycles_and_clamps() {
        use PreselectorMode::*;
        assert_eq!(PreselectorControl::step(Pre2, 1), Off);
        assert_eq!(PreselectorControl::step(Pre2, -1), Pre1);
        assert_eq!(PreselectorControl::step(Pre1, -1), Off);
        assert_eq!(PreselectorControl::step(Off, -1), Pre2);
        assert_eq!(PreselectorControl::step(Off, 1), Pre1);
        assert_eq!(PreselectorControl::step(Pre1, 3), Pre2);
    }

    #[test]
    fn cli_parse() {
        use PreselectorMode::*;
        assert_eq!(PreselectorControl::parse("off"), Some(Off));
        assert_eq!(PreselectorControl::parse("1"), Some(Pre1));
        assert_eq!(PreselectorControl::parse(" 2 "), Some(Pre2));
        assert_eq!(PreselectorControl::parse("3"), None);
        assert_eq!(PreselectorControl::parse(""), None);
        assert_eq!(PreselectorControl::parse("pre"), None);
    }
}
