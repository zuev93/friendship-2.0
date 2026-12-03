pub const IMAGE_META_MAGIC: u32 = 0x4657_4832;
pub const IMAGE_META_LEN: usize = 16;
pub const TRIAL_BOOTS: u32 = 3;

const IMAGE_STAGING_MAGIC: u32 = 0x4657_5347;
const TRIAL_TAG: u32 = 0xB007_0000;
const TRIAL_TAG_MASK: u32 = 0xFFFF_0000;
const TRIAL_BANK_BIT: u32 = 0x100;
const TRIAL_COUNT_MASK: u32 = 0xFF;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MetaState {
    Valid(ImageMeta),
    Blank,
    Staging,
    Invalid,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ImageMeta {
    pub size: u32,
    pub crc: u32,
}

impl ImageMeta {
    pub fn encode(&self) -> [u8; IMAGE_META_LEN] {
        let mut out = [0xFFu8; IMAGE_META_LEN];
        out[0..4].copy_from_slice(&IMAGE_META_MAGIC.to_le_bytes());
        out[4..8].copy_from_slice(&self.size.to_le_bytes());
        out[8..12].copy_from_slice(&self.crc.to_le_bytes());
        out[12..16].copy_from_slice(&(!self.size ^ self.crc).to_le_bytes());
        out
    }

    pub fn staging_marker() -> [u8; IMAGE_META_LEN] {
        let mut out = [0xFFu8; IMAGE_META_LEN];
        out[0..4].copy_from_slice(&IMAGE_STAGING_MAGIC.to_le_bytes());
        out
    }

    pub fn classify(raw: &[u8; IMAGE_META_LEN]) -> MetaState {
        if raw.iter().all(|&b| b == 0xFF) {
            return MetaState::Blank;
        }
        if let Some(meta) = Self::decode(raw) {
            return MetaState::Valid(meta);
        }
        if *raw == Self::staging_marker() {
            return MetaState::Staging;
        }
        MetaState::Invalid
    }

    pub fn decode(raw: &[u8; IMAGE_META_LEN]) -> Option<Self> {
        let word = |i: usize| u32::from_le_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]);
        let size = word(4);
        let crc = word(8);
        if word(0) != IMAGE_META_MAGIC || size == 0 || word(12) != (!size ^ crc) {
            return None;
        }
        Some(Self { size, crc })
    }
}

pub struct Crc32 {
    state: u32,
}

impl Crc32 {
    pub const fn new() -> Self {
        Self { state: 0xFFFF_FFFF }
    }

    pub fn update(&mut self, data: &[u8]) {
        for &b in data {
            self.state ^= u32::from(b);
            for _ in 0..8 {
                let mask = (self.state & 1).wrapping_neg();
                self.state = (self.state >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
    }

    pub fn finish(&self) -> u32 {
        !self.state
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrialStep {
    NoTrial,
    Stale,
    Continue(u32),
    Rollback,
}

pub struct BootTrial;

impl BootTrial {
    pub const fn armed(swap_after: bool) -> u32 {
        let bank = if swap_after { TRIAL_BANK_BIT } else { 0 };
        TRIAL_TAG | bank | TRIAL_BOOTS
    }

    pub const fn cleared() -> u32 {
        0
    }

    pub const fn is_armed(reg: u32) -> bool {
        reg & TRIAL_TAG_MASK == TRIAL_TAG
    }

    pub fn on_boot(reg: u32, swap_now: bool) -> TrialStep {
        if !Self::is_armed(reg) {
            return TrialStep::NoTrial;
        }
        if (reg & TRIAL_BANK_BIT != 0) != swap_now {
            return TrialStep::Stale;
        }
        let remaining = reg & TRIAL_COUNT_MASK;
        if remaining == 0 || remaining > TRIAL_BOOTS || reg & !(TRIAL_TAG_MASK | TRIAL_BANK_BIT | TRIAL_COUNT_MASK) != 0 {
            TrialStep::Rollback
        } else {
            TrialStep::Continue(reg - 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_round_trip() {
        let m = ImageMeta { size: 0x1234, crc: 0xDEAD_BEEF };
        assert_eq!(ImageMeta::decode(&m.encode()), Some(m));
    }

    #[test]
    fn meta_rejects_erased_and_corrupt() {
        assert_eq!(ImageMeta::decode(&[0xFF; IMAGE_META_LEN]), None);
        assert_eq!(ImageMeta::decode(&[0x00; IMAGE_META_LEN]), None);
        let mut raw = ImageMeta { size: 100, crc: 5 }.encode();
        raw[9] ^= 1;
        assert_eq!(ImageMeta::decode(&raw), None);
        let zero = ImageMeta { size: 0, crc: 0 }.encode();
        assert_eq!(ImageMeta::decode(&zero), None);
    }

    #[test]
    fn crc_matches_known_vector() {
        let mut c = Crc32::new();
        c.update(b"1234");
        c.update(b"56789");
        assert_eq!(c.finish(), 0xCBF4_3926);
    }

    #[test]
    fn classify_meta_states() {
        let m = ImageMeta { size: 64, crc: 7 };
        assert_eq!(ImageMeta::classify(&m.encode()), MetaState::Valid(m));
        assert_eq!(ImageMeta::classify(&[0xFF; IMAGE_META_LEN]), MetaState::Blank);
        assert_eq!(ImageMeta::classify(&ImageMeta::staging_marker()), MetaState::Staging);
        let mut bad = m.encode();
        bad[5] ^= 0x10;
        assert_eq!(ImageMeta::classify(&bad), MetaState::Invalid);
        assert_eq!(ImageMeta::classify(&[0u8; IMAGE_META_LEN]), MetaState::Invalid);
    }

    #[test]
    fn unarmed_register_is_no_trial() {
        for swap in [false, true] {
            assert_eq!(BootTrial::on_boot(BootTrial::cleared(), swap), TrialStep::NoTrial);
            assert_eq!(BootTrial::on_boot(0xFFFF_FFFF, swap), TrialStep::NoTrial);
        }
    }

    #[test]
    fn unconfirmed_image_rolls_back_after_n_boots() {
        for swap in [false, true] {
            let mut reg = BootTrial::armed(swap);
            for _ in 0..TRIAL_BOOTS {
                match BootTrial::on_boot(reg, swap) {
                    TrialStep::Continue(next) => reg = next,
                    other => panic!("unexpected {:?}", other),
                }
            }
            assert_eq!(BootTrial::on_boot(reg, swap), TrialStep::Rollback);
        }
    }

    #[test]
    fn swap_that_never_happened_is_stale() {
        assert_eq!(BootTrial::on_boot(BootTrial::armed(true), false), TrialStep::Stale);
        assert_eq!(BootTrial::on_boot(BootTrial::armed(false), true), TrialStep::Stale);
    }

    #[test]
    fn confirmed_image_stays() {
        assert_eq!(BootTrial::on_boot(BootTrial::cleared(), true), TrialStep::NoTrial);
    }

    #[test]
    fn garbage_remaining_rolls_back() {
        assert_eq!(BootTrial::on_boot(TRIAL_TAG | 0xFF, false), TrialStep::Rollback);
    }
}
