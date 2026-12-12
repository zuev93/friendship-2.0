use crate::cordic_math::{with_cordic, CordicMutex};

pub const MAX_FIR_TAPS: usize = 255;

/// The last `taps` samples, newest first, as one contiguous slice. Each sample
/// is stored twice (`idx` and `idx + taps`), so a FIR is a plain dot product
/// with no wrap test per tap.
struct DelayLine {
    buf: [f32; 2 * MAX_FIR_TAPS],
    taps: usize,
    idx: usize,
}

impl DelayLine {
    const fn new() -> Self {
        Self {
            buf: [0.0; 2 * MAX_FIR_TAPS],
            taps: 0,
            idx: 0,
        }
    }

    fn resize(&mut self, taps: usize) {
        self.taps = taps;
        self.reset();
    }

    fn reset(&mut self) {
        self.buf = [0.0; 2 * MAX_FIR_TAPS];
        self.idx = 0;
    }

    /// Stores `x` and returns the window: `[k]` is the sample `k` steps ago.
    #[inline(always)]
    fn push(&mut self, x: f32) -> &[f32] {
        let n = self.taps;
        self.idx = if self.idx == 0 { n - 1 } else { self.idx - 1 };
        self.buf[self.idx] = x;
        self.buf[self.idx + n] = x;
        &self.buf[self.idx..self.idx + n]
    }
}

#[inline(always)]
fn dot(c: &[f32], d: &[f32]) -> f32 {
    let mut acc = 0.0f32;
    for (c, d) in c.iter().zip(d) {
        acc += c * d;
    }
    acc
}

pub struct SoftwareFir {
    coeffs: [f32; MAX_FIR_TAPS],
    delay: DelayLine,
}

impl SoftwareFir {
    pub const fn new() -> Self {
        Self {
            coeffs: [0.0; MAX_FIR_TAPS],
            delay: DelayLine::new(),
        }
    }

    pub fn load_coefficients(&mut self, coeffs: &[f32], num_taps: usize) {
        let n = num_taps.min(MAX_FIR_TAPS);
        self.coeffs[..n].copy_from_slice(&coeffs[..n]);
        self.delay.resize(n);
    }

    pub fn process_sample(&mut self, input: f32) -> f32 {
        let n = self.delay.taps;
        if n == 0 {
            return input;
        }
        let window = self.delay.push(input);
        dot(&self.coeffs[..n], window)
    }

    pub fn reset(&mut self) {
        self.delay.reset();
    }

    pub fn compute_bandpass_coeffs(
        bw_hz: f32,
        shift_hz: f32,
        sample_rate: f32,
        num_taps: usize,
        cordic: &'static CordicMutex,
        out: &mut [f32],
    ) {
        let n = num_taps.min(MAX_FIR_TAPS);
        let half = (n / 2) as f32;
        let f_low = (shift_hz - bw_hz / 2.0) / sample_rate;
        let f_high = (shift_hz + bw_hz / 2.0) / sample_rate;
        let pi = core::f32::consts::PI;
        let m0 = 0.5 - half;

        let f_center = (f_low + f_high) / 2.0;
        let mut high = Rotor::along_taps(2.0 * pi * f_high, m0, cordic);
        let mut low = Rotor::along_taps(2.0 * pi * f_low, m0, cordic);
        let mut window = BlackmanHarris::new(n, cordic);
        for i in 0..n {
            let m = i as f32 - half + 0.5;
            let (sin_high, _) = high.next();
            let (sin_low, _) = low.next();
            let sinc_high = if m == 0.0 { 2.0 * f_high } else { sin_high / (pi * m) };
            let sinc_low = if m == 0.0 { 2.0 * f_low } else { sin_low / (pi * m) };
            out[i] = (sinc_high - sinc_low) * window.next();
        }

        let mut gain_at_center = 0.0f32;
        let mut center = Rotor::along_taps(2.0 * pi * f_center, m0, cordic);
        for c in out[..n].iter() {
            gain_at_center += c * center.next().1;
        }

        if gain_at_center.abs() > 1e-6 {
            for c in out[..n].iter_mut() {
                *c /= gain_at_center;
            }
        }
    }

    pub fn compute_lowpass_coeffs(
        cutoff_hz: f32,
        sample_rate: f32,
        num_taps: usize,
        cordic: &'static CordicMutex,
        out: &mut [f32],
    ) {
        let n = num_taps.min(MAX_FIR_TAPS);
        let half = (n / 2) as f32;
        let fc = cutoff_hz / sample_rate;
        let pi = core::f32::consts::PI;

        let mut sinc_phase = Rotor::along_taps(2.0 * pi * fc, 0.5 - half, cordic);
        let mut window = BlackmanHarris::new(n, cordic);
        let mut sum = 0.0f32;
        for i in 0..n {
            let m = i as f32 - half + 0.5;
            let (s, _) = sinc_phase.next();
            let sinc = if m == 0.0 { 2.0 * fc } else { s / (pi * m) };
            out[i] = sinc * window.next();
            sum += out[i];
        }

        if sum.abs() > 1e-6 {
            for c in out[..n].iter_mut() {
                *c /= sum;
            }
        }
    }

    pub fn compute_complex_bandpass_coeffs(
        bw_hz: f32,
        shift_hz: f32,
        sample_rate: f32,
        num_taps: usize,
        cordic: &'static CordicMutex,
        re_out: &mut [f32],
        im_out: &mut [f32],
    ) {
        let n = num_taps.min(MAX_FIR_TAPS);
        Self::compute_lowpass_coeffs(bw_hz / 2.0, sample_rate, n, cordic, re_out);
        let half = (n / 2) as f32;
        let pi = core::f32::consts::PI;
        let w = 2.0 * pi * shift_hz / sample_rate;
        let mut shift = Rotor::along_taps(w, 0.5 - half, cordic);
        for i in 0..n {
            let (s, c) = shift.next();
            let lp = re_out[i];
            re_out[i] = lp * c;
            im_out[i] = lp * s;
        }
        let mut gr = 0.0f32;
        let mut gi = 0.0f32;
        let mut back = Rotor::along_taps(-w, 0.5 - half, cordic);
        for i in 0..n {
            let (s, c) = back.next();
            gr += re_out[i] * c - im_out[i] * s;
            gi += re_out[i] * s + im_out[i] * c;
        }
        let mag_sq = gr * gr + gi * gi;
        if mag_sq > 1e-12 {
            let inv = 1.0 / with_cordic(cordic, |cord| cord.sqrtf(mag_sq));
            for i in 0..n {
                re_out[i] *= inv;
                im_out[i] *= inv;
            }
        }
    }
}

/// `(sin, cos)` of `step * m` for `m = m0, m0 + 1, ...`, by rotating a unit
/// phasor: two CORDIC calls per sequence instead of one per tap. Each CORDIC
/// call goes through soft f64 on the single-precision M33 FPU, and a 255-tap
/// redesign used to make about 1,500 of them in one executor poll (several ms),
/// long enough to time out I2C transfers and overrun the speaker I2S ring on
/// the same executor. The phasor is renormalised every step, so over 255 taps
/// the error stays near f32 rounding (checked against libm in the tests below).
struct Rotor {
    s: f32,
    c: f32,
    ds: f32,
    dc: f32,
}

impl Rotor {
    fn along_taps(step: f32, m0: f32, cordic: &'static CordicMutex) -> Self {
        let (s, c) = with_cordic(cordic, |k| k.sin_cos(step * m0));
        let (ds, dc) = with_cordic(cordic, |k| k.sin_cos(step));
        Self { s, c, ds, dc }
    }

    /// The current `(sin, cos)`, then one step on.
    fn next(&mut self) -> (f32, f32) {
        let now = (self.s, self.c);
        let s = self.s * self.dc + self.c * self.ds;
        let c = self.c * self.dc - self.s * self.ds;
        let g = 1.5 - 0.5 * (s * s + c * c);
        self.s = s * g;
        self.c = c * g;
        now
    }
}

/// 4-term Blackman-Harris over `n` taps (`x = i / (n - 1)`). Only `cos(2πx)`
/// is rotated; `cos 2θ` and `cos 3θ` follow from it exactly.
struct BlackmanHarris(Rotor);

impl BlackmanHarris {
    fn new(n: usize, cordic: &'static CordicMutex) -> Self {
        let step = if n > 1 { 2.0 * core::f32::consts::PI / (n as f32 - 1.0) } else { 0.0 };
        Self(Rotor::along_taps(step, 0.0, cordic))
    }

    fn next(&mut self) -> f32 {
        let (_, c1) = self.0.next();
        let c2 = 2.0 * c1 * c1 - 1.0;
        let c3 = c1 * (2.0 * c2 - 1.0);
        0.35875 - 0.48829 * c1 + 0.14128 * c2 - 0.01168 * c3
    }
}

pub struct IqDcServo {
    i: f32,
    q: f32,
}

impl IqDcServo {
    pub const fn new() -> Self {
        Self { i: 0.0, q: 0.0 }
    }

    pub fn process(&mut self, i: f32, q: f32) -> (f32, f32) {
        const A: f32 = 0.995;
        self.i = A * self.i + (1.0 - A) * i;
        self.q = A * self.q + (1.0 - A) * q;
        (i - self.i, q - self.q)
    }
}

/// Complex FIR `y = h * x` with `h = re + j·im`, `x = i + j·q`. The I and Q
/// delay lines are shared by both coefficient sets, and a real filter
/// (`im` all zero, no DSP shift) skips the imaginary half. At 255 taps and a
/// 512-sample block this is the largest per-block cost of the RX chain, and it
/// runs in one executor poll: the old four independent wrap-testing FIRs took
/// about one block period, starving the speaker I2S ring and the I2C buses.
pub struct ComplexFir {
    re: [f32; MAX_FIR_TAPS],
    im: [f32; MAX_FIR_TAPS],
    di: DelayLine,
    dq: DelayLine,
    real_only: bool,
}

impl ComplexFir {
    pub const fn new() -> Self {
        Self {
            re: [0.0; MAX_FIR_TAPS],
            im: [0.0; MAX_FIR_TAPS],
            di: DelayLine::new(),
            dq: DelayLine::new(),
            real_only: true,
        }
    }

    pub fn load(&mut self, re: &[f32], im: &[f32], num_taps: usize) {
        let n = num_taps.min(MAX_FIR_TAPS);
        self.re[..n].copy_from_slice(&re[..n]);
        self.im[..n].copy_from_slice(&im[..n]);
        self.real_only = im[..n].iter().all(|c| *c == 0.0);
        self.di.resize(n);
        self.dq.resize(n);
    }

    pub fn process(&mut self, i: f32, q: f32) -> (f32, f32) {
        let n = self.di.taps;
        if n == 0 {
            return (i, q);
        }
        let wi = self.di.push(i);
        let wq = self.dq.push(q);
        let (re, im) = (&self.re[..n], &self.im[..n]);
        if self.real_only {
            return (dot(re, wi), dot(re, wq));
        }
        let (mut ii, mut iq, mut qi, mut qq) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for k in 0..n {
            let (xi, xq) = (wi[k], wq[k]);
            ii += re[k] * xi;
            iq += im[k] * xq;
            qi += im[k] * xi;
            qq += re[k] * xq;
        }
        (ii - iq, qi + qq)
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;
    use crate::cordic_math::CordicMath;
    use core::cell::RefCell;
    use core::f64::consts::PI;
    use embassy_sync::blocking_mutex::Mutex;
    use libm::{cos, sin};
    extern crate std;
    use std::boxed::Box;
    use std::vec::Vec;

    fn cordic() -> &'static CordicMutex {
        Box::leak(Box::new(Mutex::new(RefCell::new(CordicMath::new()))))
    }

    /// The textbook windowed-sinc design in f64, one transcendental per term.
    fn lowpass_ref(fc: f64, n: usize) -> Vec<f64> {
        let half = (n / 2) as f64;
        let mut out: Vec<f64> = (0..n)
            .map(|i| {
                let m = i as f64 - half + 0.5;
                let x = i as f64 / (n as f64 - 1.0);
                let w = 0.35875 - 0.48829 * cos(2.0 * PI * x) + 0.14128 * cos(4.0 * PI * x)
                    - 0.01168 * cos(6.0 * PI * x);
                sin(2.0 * PI * fc * m) / (PI * m) * w
            })
            .collect();
        let sum: f64 = out.iter().sum();
        out.iter_mut().for_each(|c| *c /= sum);
        out
    }

    fn max_err(got: &[f32], want: &[f64]) -> f64 {
        let peak = want.iter().fold(0.0f64, |a, b| a.max(b.abs()));
        got.iter().zip(want).map(|(g, w)| (*g as f64 - w).abs()).fold(0.0, f64::max) / peak
    }

    /// The old circular-buffer FIR, kept as the reference.
    fn naive(coeffs: &[f32], history: &[f32]) -> f32 {
        let mut acc = 0.0f32;
        for (k, c) in coeffs.iter().enumerate() {
            let x = if k < history.len() { history[history.len() - 1 - k] } else { 0.0 };
            acc += c * x;
        }
        acc
    }

    fn noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (*seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
    }

    #[test]
    fn delay_line_firs_match_the_naive_sum_bit_for_bit() {
        let k = cordic();
        let mut seed = 7u32;
        for taps in [1usize, 2, 63, 255] {
            let mut lp = [0.0f32; MAX_FIR_TAPS];
            SoftwareFir::compute_lowpass_coeffs(3000.0, 48_000.0, taps, k, &mut lp);
            let (mut re, mut im) = ([0.0f32; MAX_FIR_TAPS], [0.0f32; MAX_FIR_TAPS]);
            SoftwareFir::compute_complex_bandpass_coeffs(2400.0, 1500.0, 48_000.0, taps, k, &mut re, &mut im);
            let zero = [0.0f32; MAX_FIR_TAPS];

            let mut fir = SoftwareFir::new();
            fir.load_coefficients(&lp, taps);
            let mut cx = ComplexFir::new();
            cx.load(&re, &im, taps);
            let mut real = ComplexFir::new();
            real.load(&lp, &zero, taps);

            let (mut hi, mut hq) = (Vec::new(), Vec::new());
            for _ in 0..3 * taps + 17 {
                let (i, q) = (noise(&mut seed), noise(&mut seed));
                hi.push(i);
                hq.push(q);
                assert_eq!(fir.process_sample(i).to_bits(), naive(&lp[..taps], &hi).to_bits());

                let want = (
                    naive(&re[..taps], &hi) - naive(&im[..taps], &hq),
                    naive(&im[..taps], &hi) + naive(&re[..taps], &hq),
                );
                let got = cx.process(i, q);
                assert_eq!((got.0.to_bits(), got.1.to_bits()), (want.0.to_bits(), want.1.to_bits()));

                let got = real.process(i, q);
                assert_eq!(got, (naive(&lp[..taps], &hi), naive(&lp[..taps], &hq)));
            }
        }
    }

    #[test]
    fn rotated_coefficients_match_direct_evaluation() {
        let k = cordic();
        for (n, cutoff) in [(255usize, 1200.0f32), (127, 3000.0), (63, 100.0)] {
            let mut lp = [0.0f32; MAX_FIR_TAPS];
            SoftwareFir::compute_lowpass_coeffs(cutoff, 48_000.0, n, k, &mut lp);
            let err = max_err(&lp[..n], &lowpass_ref(cutoff as f64 / 48_000.0, n));
            assert!(err < 2e-5, "lowpass n={n}: relative error {err:e}");
        }

        // Complex band-pass: the low-pass rotated to +shift, unit gain there.
        let (n, bw, shift) = (255usize, 2400.0f32, 1500.0f32);
        let (mut re, mut im) = ([0.0f32; MAX_FIR_TAPS], [0.0f32; MAX_FIR_TAPS]);
        SoftwareFir::compute_complex_bandpass_coeffs(bw, shift, 48_000.0, n, k, &mut re, &mut im);
        let lp = lowpass_ref(bw as f64 / 2.0 / 48_000.0, n);
        let half = (n / 2) as f64;
        let w = 2.0 * PI * shift as f64 / 48_000.0;
        let gain: f64 = lp.iter().sum();
        let want_re: Vec<f64> = (0..n).map(|i| lp[i] * cos(w * (i as f64 - half + 0.5)) / gain).collect();
        let want_im: Vec<f64> = (0..n).map(|i| lp[i] * sin(w * (i as f64 - half + 0.5)) / gain).collect();
        assert!(max_err(&re[..n], &want_re) < 2e-5, "complex re {:e}", max_err(&re[..n], &want_re));
        assert!(max_err(&im[..n], &want_im) < 2e-5, "complex im {:e}", max_err(&im[..n], &want_im));

        // Real band-pass: unit gain at the centre frequency.
        let mut bp = [0.0f32; MAX_FIR_TAPS];
        SoftwareFir::compute_bandpass_coeffs(200.0, 700.0, 48_000.0, 63, k, &mut bp);
        let g: f64 = (0..63)
            .map(|i| bp[i] as f64 * cos(2.0 * PI * 700.0 / 48_000.0 * (i as f64 - 31.0 + 0.5)))
            .sum();
        assert!((g - 1.0).abs() < 1e-4, "band-pass centre gain {g}");
    }
}
