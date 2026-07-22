use crate::app::pcm_i2s::{hold_sample_to_stereo, mono_to_stereo_i2s};
use crate::consts::AUDIO_BUFFER_SIZE;

pub const SPEAKER_FIFO_DEPTH: usize = 4;
pub const STEREO_CHUNK: usize = AUDIO_BUFFER_SIZE * 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsumeResult {
    Data,
    UnderrunHold,
}

pub struct SpeakerConsumer {
    last_sample: u16,
}

impl SpeakerConsumer {
    pub fn new() -> Self {
        Self {
            last_sample: 32768,
        }
    }

    pub fn last_sample(&self) -> u16 {
        self.last_sample
    }

    pub fn pack(
        &mut self,
        mono: Option<&[u16; AUDIO_BUFFER_SIZE]>,
        stereo: &mut [u32],
    ) -> ConsumeResult {
        match mono {
            Some(b) => {
                self.last_sample = b[AUDIO_BUFFER_SIZE - 1];
                mono_to_stereo_i2s(b, stereo);
                ConsumeResult::Data
            }
            None => {
                hold_sample_to_stereo(self.last_sample, stereo);
                ConsumeResult::UnderrunHold
            }
        }
    }
}

impl Default for SpeakerConsumer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::pcm_i2s::pcm_to_slot24_in_32;

    #[test]
    fn underrun_hold_repeats_last_sample_not_midpoint() {
        let mut c = SpeakerConsumer::new();
        let mut mono = [32768u16; AUDIO_BUFFER_SIZE];
        mono[AUDIO_BUFFER_SIZE - 1] = 32768 + 12000;
        let mut stereo = [0u32; STEREO_CHUNK];

        assert_eq!(c.pack(Some(&mono), &mut stereo), ConsumeResult::Data);
        let expect = pcm_to_slot24_in_32(32768 + 12000);

        assert_eq!(c.pack(None, &mut stereo), ConsumeResult::UnderrunHold);
        assert!(stereo.iter().all(|&s| s == expect));
        assert_eq!(c.last_sample(), 32768 + 12000);
    }

    #[test]
    fn data_path_updates_last_sample() {
        let mut c = SpeakerConsumer::new();
        let mut mono = [40000u16; AUDIO_BUFFER_SIZE];
        mono[AUDIO_BUFFER_SIZE - 1] = 41000;
        let mut stereo = [0u32; STEREO_CHUNK];
        c.pack(Some(&mono), &mut stereo);
        assert_eq!(c.last_sample(), 41000);
        assert_eq!(stereo[0], stereo[1]);
        assert_eq!(stereo[0], pcm_to_slot24_in_32(40000));
    }
}
