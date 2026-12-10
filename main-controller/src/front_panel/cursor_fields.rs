use crate::app::types::PreselectorMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorField {
    Band,
    TransmitMode,
    Agc,
    RfGain,
    Preselector,
    Filter,
    RfPower,
    Volume,
    Squelch,
}

impl CursorField {
    pub const COUNT: u8 = 9;

    pub fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Band),
            1 => Some(Self::TransmitMode),
            2 => Some(Self::Agc),
            3 => Some(Self::RfGain),
            4 => Some(Self::Preselector),
            5 => Some(Self::Filter),
            6 => Some(Self::RfPower),
            7 => Some(Self::Volume),
            8 => Some(Self::Squelch),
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
    fn index_map_is_by_field() {
        let want = [
            CursorField::Band,
            CursorField::TransmitMode,
            CursorField::Agc,
            CursorField::RfGain,
            CursorField::Preselector,
            CursorField::Filter,
            CursorField::RfPower,
            CursorField::Volume,
            CursorField::Squelch,
        ];
        assert_eq!(want.len(), CursorField::COUNT as usize);
        for (i, f) in want.into_iter().enumerate() {
            assert_eq!(CursorField::from_index(i as u8), Some(f));
        }
        assert_eq!(CursorField::from_index(CursorField::COUNT), None);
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
