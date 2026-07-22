use std::cell::RefCell;

use embassy_sync::blocking_mutex::Mutex;

use druzhba_main_controller::app::types::Mode;
use druzhba_main_controller::consts::AUDIO_BUFFER_SIZE;
use druzhba_main_controller::cordic_math::{CordicMath, CordicMutex};
use druzhba_main_controller::tone_module::ToneModule;

const SAMPLE_RATE: f32 = 48_000.0;
const TONE_HZ: f32 = 1_000.0;
const TWO_PI: f32 = core::f32::consts::PI * 2.0;

fn make_cordic() -> &'static CordicMutex {
    Box::leak(Box::new(Mutex::new(RefCell::new(CordicMath::new()))))
}

fn to_signed(pcm: &[u16]) -> Vec<i16> {
    pcm.iter().map(|&s| (s as i32 - 32768) as i16).collect()
}

fn collect_blocks(tone: &mut ToneModule, n_blocks: usize) -> Vec<u16> {
    let mut out = Vec::with_capacity(n_blocks * AUDIO_BUFFER_SIZE);
    for _ in 0..n_blocks {
        out.extend_from_slice(&tone.next_buffer());
    }
    out
}

fn mean_i16(s: &[i16]) -> f64 {
    s.iter().map(|&x| x as f64).sum::<f64>() / s.len() as f64
}

fn peak_abs(s: &[i16]) -> i16 {
    s.iter().map(|x| x.unsigned_abs() as i16).max().unwrap_or(0)
}

fn rms(s: &[i16]) -> f64 {
    let sum_sq: f64 = s.iter().map(|&x| (x as f64) * (x as f64)).sum();
    (sum_sq / s.len() as f64).sqrt()
}

fn estimate_freq_hz(s: &[i16], sample_rate: f32) -> f32 {
    let mut best_lag = 0usize;
    let mut best_corr = f64::MIN;
    let min_lag = (sample_rate / 2000.0) as usize;
    let max_lag = (sample_rate / 500.0) as usize;
    let max_lag = max_lag.min(s.len() / 3).max(min_lag + 1);

    for lag in min_lag..max_lag {
        let mut corr = 0.0f64;
        let n = s.len() - lag;
        for i in 0..n {
            corr += s[i] as f64 * s[i + lag] as f64;
        }
        if corr > best_corr {
            best_corr = corr;
            best_lag = lag;
        }
    }
    sample_rate / best_lag as f32
}

fn best_sine_fit_error(s: &[i16], freq_hz: f32, sample_rate: f32) -> (f64, f64) {
    let n = s.len();
    let w = TWO_PI * freq_hz / sample_rate;
    let mut best_err = f64::MAX;
    let mut best_amp = 0.0f64;
    let phases = 360usize;
    for p in 0..phases {
        let phase = TWO_PI * (p as f32) / phases as f32;
        let mut num = 0.0f64;
        let mut den = 0.0f64;
        for (i, &sample) in s.iter().enumerate() {
            let basis = (w * i as f32 + phase).sin() as f64;
            num += sample as f64 * basis;
            den += basis * basis;
        }
        let amp = if den > 0.0 { num / den } else { 0.0 };
        let mut err = 0.0f64;
        for (i, &sample) in s.iter().enumerate() {
            let expected = amp * (w * i as f32 + phase).sin() as f64;
            let d = sample as f64 - expected;
            err += d * d;
        }
        err = (err / n as f64).sqrt();
        if err < best_err {
            best_err = err;
            best_amp = amp.abs();
        }
    }
    (best_err, best_amp)
}

fn thd_approx(s: &[i16], fund_hz: f32, sample_rate: f32) -> f64 {
    let n = s.len().min(4096);
    let s = &s[..n];
    let (_, fund_amp) = best_sine_fit_error(s, fund_hz, sample_rate);
    let mut harm_energy = 0.0f64;
    for h in 2..=5 {
        let (_, amp) = best_sine_fit_error(s, fund_hz * h as f32, sample_rate);
        harm_energy += amp * amp;
    }
    if fund_amp < 1.0 {
        return 1.0;
    }
    harm_energy.sqrt() / fund_amp
}

#[test]
fn tone_silence_when_inactive() {
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_tone_active(false);
    let buf = tone.next_buffer();
    assert!(buf.iter().all(|&s| s == 32768));
}

#[test]
fn tone_1khz_pcm_shape() {
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);

    let pcm = collect_blocks(&mut tone, 20);
    let signed = to_signed(&pcm);

    let dc = mean_i16(&signed);
    assert!(dc.abs() < 50.0, "DC offset too high: {dc}");

    let peak = peak_abs(&signed) as i32;
    assert!(peak > 30_000, "peak too low: {peak}");
    assert!(peak < 32_768, "peak clip: {peak}");

    let r = rms(&signed);
    let expected_rms = peak as f64 / core::f64::consts::SQRT_2;
    let rms_err = (r - expected_rms).abs() / expected_rms;
    assert!(rms_err < 0.08, "RMS not sine-like: rms={r} expected~{expected_rms}");
}

#[test]
fn tone_1khz_frequency() {
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);

    let pcm = collect_blocks(&mut tone, 40);
    let signed = to_signed(&pcm);
    let body = &signed[AUDIO_BUFFER_SIZE..];

    let freq = estimate_freq_hz(body, SAMPLE_RATE);
    assert!(
        (freq - TONE_HZ).abs() < 20.0,
        "freq estimate {freq} Hz, want {TONE_HZ}"
    );
}

#[test]
fn tone_1khz_matches_reference_sine() {
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);

    let pcm = collect_blocks(&mut tone, 16);
    let signed = to_signed(&pcm);
    let body = &signed[AUDIO_BUFFER_SIZE..signed.len() - AUDIO_BUFFER_SIZE];

    let (fit_err, amp) = best_sine_fit_error(body, TONE_HZ, SAMPLE_RATE);
    assert!(amp > 30_000.0, "fit amplitude too low: {amp}");
    assert!(
        fit_err < 800.0,
        "PCM far from pure sine: rms_err={fit_err} amp={amp}"
    );

    let thd = thd_approx(body, TONE_HZ, SAMPLE_RATE);
    assert!(thd < 0.05, "THD too high: {thd}");
}

#[test]
fn tone_phase_continuous_across_buffers() {
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);

    let b0 = tone.next_buffer();
    let b1 = tone.next_buffer();
    let s0 = to_signed(&b0);
    let s1 = to_signed(&b1);

    let step = TWO_PI * TONE_HZ / SAMPLE_RATE;
    let last = s0[s0.len() - 1] as f32 / 32767.0;
    let first = s1[0] as f32 / 32767.0;
    let second = s1[1] as f32 / 32767.0;

    let d0 = (first - last).abs();
    let d1 = (second - first).abs();
    let max_step = (step.sin().abs() * 2.0 + 0.05).max(0.08);
    assert!(
        d0 < max_step * 3.0,
        "phase jump at buffer boundary: last={last} first={first} d={d0}"
    );
    assert!(d1 < max_step * 3.0, "second sample jump: {d1}");
}

#[test]
fn tone_buffer_length() {
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);
    let buf = tone.next_buffer();
    assert_eq!(buf.len(), AUDIO_BUFFER_SIZE);
}
