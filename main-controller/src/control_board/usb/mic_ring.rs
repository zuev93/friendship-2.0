use crate::consts::AUDIO_BUFFER_SIZE;
use crate::control_board::usb::uac_mic::SAMPLES_PER_PACKET;

pub const PACKET_BYTES: usize = SAMPLES_PER_PACKET * 2;
const RING_LEN: usize = AUDIO_BUFFER_SIZE * 4;
const PREFILL: usize = AUDIO_BUFFER_SIZE * 2;
const NOMINAL_TROUGH: usize = PREFILL - AUDIO_BUFFER_SIZE;
const DEAD_BAND: usize = 128;
const TROUGH_SHIFT: u32 = 8;
const AVG_SHIFT: u32 = 6;
const CORRECTION_COOLDOWN_PACKETS: u32 = 128;
const SILENCE: u16 = 32768;

pub struct MicRing {
    buf: [u16; RING_LEN],
    head: usize,
    tail: usize,
    count: usize,
    primed: bool,
    last: u16,
    trough_avg: i32,
    pending: i32,
    cooldown: u32,
}

impl MicRing {
    pub fn new() -> Self {
        Self {
            buf: [SILENCE; RING_LEN],
            head: 0,
            tail: 0,
            count: 0,
            primed: false,
            last: SILENCE,
            trough_avg: 0,
            pending: 0,
            cooldown: 0,
        }
    }

    pub fn push_buffer(&mut self, samples: &[u16; AUDIO_BUFFER_SIZE]) {
        if self.primed {
            self.track_trough();
        }
        for &s in samples.iter() {
            if self.count == RING_LEN {
                self.tail = (self.tail + 1) % RING_LEN;
                self.count -= 1;
            }
            self.buf[self.head] = s;
            self.head = (self.head + 1) % RING_LEN;
            self.count += 1;
        }
        if !self.primed && self.count >= PREFILL {
            self.primed = true;
            self.trough_avg = (NOMINAL_TROUGH << TROUGH_SHIFT) as i32;
            self.pending = 0;
            self.cooldown = CORRECTION_COOLDOWN_PACKETS;
        }
    }

    fn track_trough(&mut self) {
        let trough = (self.count << TROUGH_SHIFT) as i32;
        self.trough_avg += (trough - self.trough_avg) >> AVG_SHIFT;
        let nominal = (NOMINAL_TROUGH << TROUGH_SHIFT) as i32;
        let dead = (DEAD_BAND << TROUGH_SHIFT) as i32;
        let err = self.trough_avg - nominal;
        if err > dead {
            self.pending = 1;
        } else if err < -dead {
            self.pending = -1;
        } else {
            self.pending = 0;
        }
    }

    #[cfg(test)]
    pub fn is_primed(&self) -> bool {
        self.primed
    }

    #[cfg(test)]
    pub fn available(&self) -> usize {
        self.count
    }

    fn pop_sample(&mut self) -> u16 {
        let s = self.buf[self.tail];
        self.tail = (self.tail + 1) % RING_LEN;
        self.count -= 1;
        s
    }

    pub fn pop_packet(&mut self, out: &mut [u8; PACKET_BYTES], muted: bool) {
        if self.primed && self.count < SAMPLES_PER_PACKET {
            self.primed = false;
        }

        let mut drop_one = false;
        let mut repeat_one = false;
        if self.primed {
            if self.cooldown > 0 {
                self.cooldown -= 1;
            } else if self.pending > 0 && self.count > SAMPLES_PER_PACKET {
                drop_one = true;
            } else if self.pending < 0 {
                repeat_one = true;
            }
            if drop_one || repeat_one {
                self.trough_avg -= self.pending << TROUGH_SHIFT;
                self.pending = 0;
                self.cooldown = CORRECTION_COOLDOWN_PACKETS;
            }
        }

        if drop_one {
            self.pop_sample();
        }

        for i in 0..SAMPLES_PER_PACKET {
            let sample = if !self.primed {
                SILENCE
            } else if repeat_one && i == SAMPLES_PER_PACKET - 1 {
                self.last
            } else {
                self.pop_sample()
            };
            self.last = sample;
            let signed = if muted {
                0i16
            } else {
                (sample as i32 - 32768) as i16
            };
            out[i * 2] = signed as u8;
            out[i * 2 + 1] = (signed >> 8) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(start: u16) -> [u16; AUDIO_BUFFER_SIZE] {
        let mut b = [0u16; AUDIO_BUFFER_SIZE];
        for (i, v) in b.iter_mut().enumerate() {
            *v = 32768u16.wrapping_add(start.wrapping_add(i as u16));
        }
        b
    }

    fn decode(p: &[u8; PACKET_BYTES]) -> [i16; SAMPLES_PER_PACKET] {
        let mut o = [0i16; SAMPLES_PER_PACKET];
        for i in 0..SAMPLES_PER_PACKET {
            o[i] = i16::from_le_bytes([p[i * 2], p[i * 2 + 1]]);
        }
        o
    }

    #[test]
    fn silence_until_prefilled() {
        let mut r = MicRing::new();
        let mut p = [0u8; PACKET_BYTES];
        r.push_buffer(&block(0));
        assert!(!r.is_primed());
        r.pop_packet(&mut p, false);
        assert!(decode(&p).iter().all(|&s| s == 0));
        assert_eq!(r.available(), AUDIO_BUFFER_SIZE);
        r.push_buffer(&block(512));
        assert!(r.is_primed());
    }

    #[test]
    fn matched_rate_stream_is_gapless() {
        let mut r = MicRing::new();
        let mut p = [0u8; PACKET_BYTES];
        let mut next_block = 0u32;
        let mut expect = 0i32;
        let mut started = false;
        let mut consumed = 0usize;
        for ms in 0..20_000usize {
            while (ms + 1) * SAMPLES_PER_PACKET >= (next_block as usize + 1) * AUDIO_BUFFER_SIZE {
                r.push_buffer(&block((next_block * AUDIO_BUFFER_SIZE as u32) as u16));
                next_block += 1;
            }
            r.pop_packet(&mut p, false);
            consumed += SAMPLES_PER_PACKET;
            let s = decode(&p);
            if !started {
                if r.is_primed() {
                    started = true;
                    expect = s[0] as i32;
                } else {
                    continue;
                }
            }
            for &v in s.iter() {
                assert_eq!(v as i32, expect, "seam at ms {}", ms);
                expect = (expect + 1) as i16 as i32;
            }
        }
        assert!(consumed > 0);
    }

    struct Run {
        corrections: usize,
        min_level: usize,
        max_level: usize,
    }

    fn run_cadence(ms_total: usize, produce_num: usize, produce_den: usize) -> Run {
        let mut r = MicRing::new();
        let mut p = [0u8; PACKET_BYTES];
        let mut next_block = 0u32;
        let mut prev: Option<i16> = None;
        let mut corrections = 0usize;
        let mut min_level = usize::MAX;
        let mut max_level = 0usize;
        let mut was_primed = false;
        for ms in 0..ms_total {
            while (ms + 1) * SAMPLES_PER_PACKET * produce_num
                >= (next_block as usize + 1) * AUDIO_BUFFER_SIZE * produce_den
            {
                r.push_buffer(&block((next_block * AUDIO_BUFFER_SIZE as u32) as u16));
                next_block += 1;
            }
            r.pop_packet(&mut p, false);
            if !r.is_primed() {
                prev = None;
                continue;
            }
            if was_primed {
                min_level = min_level.min(r.available());
                max_level = max_level.max(r.available());
            }
            was_primed = true;
            for v in decode(&p) {
                if let Some(pv) = prev {
                    let d = v.wrapping_sub(pv);
                    if d != 1 {
                        corrections += 1;
                        assert!(d == 0 || d == 2, "step {} at ms {}", d, ms);
                    }
                }
                prev = Some(v);
            }
        }
        Run { corrections, min_level, max_level }
    }

    #[test]
    fn matched_rate_has_zero_corrections() {
        let run = run_cadence(20_000, 1, 1);
        assert_eq!(run.corrections, 0);
        assert!(run.min_level >= 400 && run.max_level <= 1100);
    }

    #[test]
    fn fast_producer_100ppm_bounded_single_sample_drops() {
        let run = run_cadence(20_000, 1_000_100, 1_000_000);
        assert!(run.corrections <= 20 * 8, "{}", run.corrections);
        assert!(run.max_level <= 1300);
    }

    #[test]
    fn slow_producer_100ppm_bounded_single_sample_repeats() {
        let run = run_cadence(20_000, 999_900, 1_000_000);
        assert!(run.corrections <= 20 * 8, "{}", run.corrections);
        assert!(run.min_level >= 300);
    }

    #[test]
    fn fast_producer_1000ppm_still_tracks() {
        let run = run_cadence(20_000, 1_001_000, 1_000_000);
        assert!(run.corrections <= 20 * 8, "{}", run.corrections);
    }

    #[test]
    fn true_underrun_sends_silence_then_reprimes() {
        let mut r = MicRing::new();
        let mut p = [0u8; PACKET_BYTES];
        r.push_buffer(&block(0));
        r.push_buffer(&block(512));
        for _ in 0..40 {
            r.pop_packet(&mut p, false);
        }
        r.pop_packet(&mut p, false);
        assert!(!r.is_primed());
        assert!(decode(&p).iter().all(|&s| s == 0));
        r.push_buffer(&block(0));
        assert!(!r.is_primed());
    }

    #[test]
    fn muted_outputs_zero() {
        let mut r = MicRing::new();
        let mut p = [1u8; PACKET_BYTES];
        r.push_buffer(&block(5));
        r.push_buffer(&block(5));
        r.pop_packet(&mut p, true);
        assert!(p.iter().all(|&b| b == 0));
    }
}
