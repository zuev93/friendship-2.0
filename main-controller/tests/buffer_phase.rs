use std::cell::RefCell;

use embassy_sync::blocking_mutex::Mutex;

use druzhba_main_controller::app::tasks::arbiters::volume::VolumeCmd;
use druzhba_main_controller::app::types::Mode;
use druzhba_main_controller::consts::AUDIO_BUFFER_SIZE;
use druzhba_main_controller::cordic_math::{CordicMath, CordicMutex};
use druzhba_main_controller::tone_module::ToneModule;

fn make_cordic() -> &'static CordicMutex {
    Box::leak(Box::new(Mutex::new(RefCell::new(CordicMath::new()))))
}

fn to_signed(pcm: &[u16]) -> Vec<i16> {
    pcm.iter().map(|&s| (s as i32 - 32768) as i16).collect()
}

#[test]
fn one_khz_buffer_is_not_integer_periods() {
    let periods = 1000.0 * AUDIO_BUFFER_SIZE as f64 / 48_000.0;
    let frac = periods.fract();
    assert!(
        frac > 0.01 && frac < 0.99,
        "test assumes non-integer periods in buffer, got {periods}"
    );
}

#[test]
fn repeating_same_buffer_causes_boundary_discontinuity() {
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);
    let buf = tone.next_buffer();
    let s = to_signed(&buf);
    let last = s[s.len() - 1] as f64 / 32768.0;
    let first = s[0] as f64 / 32768.0;
    let jump = (first - last).abs();
    assert!(
        jump > 0.15,
        "expected big jump when looping non-integer-period buffer, jump={jump}"
    );
}

#[test]
fn continuous_buffers_have_small_boundary_jump() {
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);
    let b0 = tone.next_buffer();
    let b1 = tone.next_buffer();
    let s0 = to_signed(&b0);
    let s1 = to_signed(&b1);
    let last = s0[s0.len() - 1] as f64 / 32768.0;
    let first = s1[0] as f64 / 32768.0;
    let jump = (first - last).abs();
    assert!(
        jump < 0.12,
        "continuous tone buffers should join smoothly, jump={jump}"
    );
}

#[test]
fn multi_buffer_peak_stable_when_continuous() {
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);
    let mut peaks = Vec::new();
    for _ in 0..32 {
        let b = tone.next_buffer();
        let p = b
            .iter()
            .map(|&s| (s as i32 - 32768).unsigned_abs())
            .max()
            .unwrap();
        peaks.push(p);
    }
    let min = *peaks.iter().min().unwrap();
    let max = *peaks.iter().max().unwrap();
    let ratio = max as f64 / min.max(1) as f64;
    assert!(
        ratio < 1.05,
        "continuous tone peak must be stable, min={min} max={max} ratio={ratio}"
    );
}


