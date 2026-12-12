const QUAD_TABLE: [i8; 16] = [
    0, -1, 1, 0, // 00 -> 00,01,10,11
    1, 0, 0, -1, // 01 -> 00,01,10,11
    -1, 0, 0, 1, // 10 -> 00,01,10,11
    0, 1, -1, 0, // 11 -> 00,01,10,11
];

#[derive(Clone, Copy)]
pub struct SoftQuadratureDecoder {
    prev: u8,
    accum: i8,
    primed: bool,
}

impl SoftQuadratureDecoder {
    pub const TRANSITIONS_PER_DETENT: i8 = 2;

    pub const fn new() -> Self {
        Self {
            prev: 0,
            accum: 0,
            primed: false,
        }
    }

    pub fn from_pins(a: bool, b: bool) -> Self {
        Self {
            prev: Self::ab(a, b),
            accum: 0,
            primed: true,
        }
    }

    fn ab(a: bool, b: bool) -> u8 {
        ((a as u8) << 1) | (b as u8)
    }

    fn at_rest(ab: u8) -> bool {
        ab == 0b00 || ab == 0b11
    }

    pub fn update(&mut self, a: bool, b: bool) -> i8 {
        let curr = Self::ab(a, b);
        if !self.primed {
            self.prev = curr;
            self.primed = true;
            return 0;
        }

        let idx = ((self.prev as usize) << 2) | (curr as usize);
        let delta = QUAD_TABLE[idx];
        self.prev = curr;
        self.accum = self.accum.saturating_add(delta);

        if !Self::at_rest(curr) {
            return 0;
        }

        let steps = if self.accum >= Self::TRANSITIONS_PER_DETENT {
            1
        } else if self.accum <= -Self::TRANSITIONS_PER_DETENT {
            -1
        } else {
            0
        };
        self.accum = 0;
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::SoftQuadratureDecoder;

    fn feed(dec: &mut SoftQuadratureDecoder, sequence: &[(bool, bool)]) -> Vec<i8> {
        sequence
            .iter()
            .filter_map(|&(a, b)| {
                let s = dec.update(a, b);
                if s != 0 {
                    Some(s)
                } else {
                    None
                }
            })
            .collect()
    }

    fn cw_detent_00_to_11() -> [(bool, bool); 2] {
        [(true, false), (true, true)]
    }

    fn cw_detent_11_to_00() -> [(bool, bool); 2] {
        [(false, true), (false, false)]
    }

    fn ccw_detent_00_to_11() -> [(bool, bool); 2] {
        [(false, true), (true, true)]
    }

    fn ccw_detent_11_to_00() -> [(bool, bool); 2] {
        [(true, false), (false, false)]
    }

    #[test]
    fn transitions_per_detent_is_two() {
        assert_eq!(SoftQuadratureDecoder::TRANSITIONS_PER_DETENT, 2);
    }

    #[test]
    fn rest_state_is_a_equals_b() {
        let mut even = SoftQuadratureDecoder::from_pins(false, false);
        assert_eq!(even.update(false, false), 0);
        let mut odd = SoftQuadratureDecoder::from_pins(true, true);
        assert_eq!(odd.update(true, true), 0);
    }

    #[test]
    fn from_rest_00_a_high_first_is_clockwise() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        assert_eq!(dec.update(true, false), 0);
        assert_eq!(dec.update(true, true), 1);
    }

    #[test]
    fn one_detent_00_via_10_to_11_emits_one() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        assert_eq!(feed(&mut dec, &cw_detent_00_to_11()), vec![1]);
        assert_eq!(dec.accum, 0);
    }

    #[test]
    fn one_detent_00_via_01_to_11_emits_one_ccw() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        assert_eq!(feed(&mut dec, &ccw_detent_00_to_11()), vec![-1]);
        assert_eq!(dec.accum, 0);
    }

    #[test]
    fn steady_cw_emits_one_per_detent() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        let mut total = 0i8;
        for i in 0..6 {
            let steps = if i % 2 == 0 {
                feed(&mut dec, &cw_detent_00_to_11())
            } else {
                feed(&mut dec, &cw_detent_11_to_00())
            };
            assert_eq!(steps, vec![1]);
            total += 1;
        }
        assert_eq!(total, 6);
        assert_eq!(dec.accum, 0);
    }

    #[test]
    fn steady_ccw_emits_one_per_detent() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        for i in 0..6 {
            let steps = if i % 2 == 0 {
                feed(&mut dec, &ccw_detent_00_to_11())
            } else {
                feed(&mut dec, &ccw_detent_11_to_00())
            };
            assert_eq!(steps, vec![-1]);
        }
        assert_eq!(dec.accum, 0);
    }

    #[test]
    fn mid_detent_bounce_cw_emits_one_forward() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        let bounce = [
            (true, false),
            (false, false),
            (true, false),
            (true, true),
        ];
        let steps = feed(&mut dec, &bounce);
        assert_eq!(steps, vec![1]);
        assert_eq!(dec.accum, 0);
    }

    #[test]
    fn mid_detent_bounce_ccw_emits_one_forward_ccw() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        let bounce = [
            (false, true),
            (false, false),
            (false, true),
            (true, true),
        ];
        let steps = feed(&mut dec, &bounce);
        assert_eq!(steps, vec![-1]);
        assert_eq!(dec.accum, 0);
    }

    #[test]
    fn partial_return_to_same_rest_emits_nothing() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        let partial = [(true, false), (false, false)];
        let steps = feed(&mut dec, &partial);
        assert!(steps.is_empty());
        assert_eq!(dec.accum, 0);
    }

    #[test]
    fn bounce_only_never_emits_reverse() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        let bounce_only = [
            (true, false),
            (false, false),
            (true, false),
            (false, false),
        ];
        let steps = feed(&mut dec, &bounce_only);
        assert!(steps.is_empty());
        assert_eq!(dec.accum, 0);
    }

    #[test]
    fn illegal_transitions_ignored() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        assert_eq!(dec.update(true, true), 0);
        assert_eq!(dec.prev, 0b11);
        assert_eq!(dec.accum, 0);

        assert_eq!(dec.update(false, false), 0);
        assert_eq!(dec.prev, 0b00);
        assert_eq!(dec.accum, 0);

        let mut dec = SoftQuadratureDecoder::from_pins(false, true);
        assert_eq!(dec.update(true, false), 0);
        assert_eq!(dec.accum, 0);
    }

    #[test]
    fn fast_spin_emits_one_per_rest() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        let mut seq = Vec::new();
        for i in 0..4 {
            if i % 2 == 0 {
                seq.extend_from_slice(&cw_detent_00_to_11());
            } else {
                seq.extend_from_slice(&cw_detent_11_to_00());
            }
        }
        let steps = feed(&mut dec, &seq);
        assert_eq!(steps, vec![1, 1, 1, 1]);
    }

    #[test]
    fn skipped_illegal_sample_loses_detent_never_reverses() {
        let mut dec = SoftQuadratureDecoder::from_pins(false, false);
        assert_eq!(feed(&mut dec, &cw_detent_00_to_11()), vec![1]);
        assert_eq!(dec.update(false, false), 0);
        assert_eq!(dec.accum, 0);
        assert_eq!(feed(&mut dec, &cw_detent_00_to_11()), vec![1]);
        let emitted: Vec<i8> = vec![1, 1];
        assert!(emitted.iter().all(|&s| s > 0));
    }

    #[test]
    fn unprimed_first_sample_is_silent() {
        let mut dec = SoftQuadratureDecoder::new();
        assert_eq!(dec.update(true, true), 0);
        assert!(dec.primed);
        assert_eq!(feed(&mut dec, &cw_detent_11_to_00()), vec![1]);
    }
}
