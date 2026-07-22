use std::cell::RefCell;

use embassy_sync::blocking_mutex::Mutex;

use druzhba_main_controller::app::types::Mode;
use druzhba_main_controller::consts::AUDIO_BUFFER_SIZE;
use druzhba_main_controller::cordic_math::{CordicMath, CordicMutex};
use druzhba_main_controller::tone_module::ToneModule;

fn make_cordic() -> &'static CordicMutex {
    Box::leak(Box::new(Mutex::new(RefCell::new(CordicMath::new()))))
}

fn make_tone() -> ToneModule {
    let mut tone = ToneModule::new(make_cordic());
    tone.set_tone_active(false);
    tone
}

fn estimate_freq_hz(buf: &[u16]) -> Option<f32> {
    let s: Vec<i16> = buf.iter().map(|&x| (x as i32 - 32768) as i16).collect();
    let peak = s.iter().map(|x| x.unsigned_abs()).max().unwrap_or(0);
    if peak < 1000 {
        return None;
    }
    let mut best_lag = 0usize;
    let mut best = f64::MIN;
    for lag in 20..120 {
        let mut c = 0.0f64;
        for i in 0..(s.len() - lag) {
            c += s[i] as f64 * s[i + lag] as f64;
        }
        if c > best {
            best = c;
            best_lag = lag;
        }
    }
    if best_lag == 0 {
        return None;
    }
    Some(48_000.0 / best_lag as f32)
}

#[test]
fn melody_visits_multiple_pitches() {
    let mut tone = make_tone();
    tone.set_mode(Mode::WarmUp);

    let mut freqs = Vec::new();
    for _ in 0..80 {
        let buf = tone.next_buffer();
        if let Some(f) = estimate_freq_hz(&buf) {
            let bucket = (f / 20.0).round() * 20.0;
            if freqs.last().copied() != Some(bucket) {
                freqs.push(bucket);
            }
        } else if freqs.last().copied() != Some(0.0) {
            freqs.push(0.0);
        }
    }

    let unique_nonzero: Vec<f32> = freqs.into_iter().filter(|&f| f > 0.0).collect();
    assert!(
        unique_nonzero.len() >= 5,
        "expected many melody pitches, got {unique_nonzero:?}"
    );
}

#[test]
fn melody_continues_after_rx() {
    let mut tone = make_tone();
    tone.set_mode(Mode::WarmUp);

    for _ in 0..4 {
        let _ = tone.next_buffer();
    }

    tone.set_mode(Mode::Rx);

    let mut still_playing = false;
    for _ in 0..8 {
        let buf = tone.next_buffer();
        if estimate_freq_hz(&buf).is_some() {
            still_playing = true;
            break;
        }
    }
    assert!(still_playing, "melody should continue after WarmUp→Rx");
}

#[test]
fn standby_stops_melody() {
    let mut tone = make_tone();
    tone.set_mode(Mode::WarmUp);
    let _ = tone.next_buffer();
    tone.set_mode(Mode::StandBy);
    let buf = tone.next_buffer();
    assert!(buf.iter().all(|&s| s == 32768));
}

#[test]
fn tone_button_overrides_warmup_for_stable_test_tone() {
    let mut tone = make_tone();
    tone.set_tone_active(true);
    tone.set_mode(Mode::WarmUp);

    for _ in 0..20 {
        let buf = tone.next_buffer();
        let f = estimate_freq_hz(&buf).expect("audible");
        assert!(
            (f - 1000.0).abs() < 50.0,
            "tone_button should force 1kHz, got {f}"
        );
    }
}

#[test]
fn note_duration_matches_buffer_count() {
    let mut tone = make_tone();
    tone.set_mode(Mode::WarmUp);

    let mut first_note_bufs = 0u32;
    let f0 = estimate_freq_hz(&tone.next_buffer()).unwrap();
    first_note_bufs += 1;
    for _ in 0..20 {
        let f = estimate_freq_hz(&tone.next_buffer());
        match f {
            Some(f) if (f - f0).abs() < 40.0 => first_note_bufs += 1,
            _ => break,
        }
    }
    assert_eq!(
        first_note_bufs, 4,
        "first melody note should last 4 buffers, got {first_note_bufs}"
    );
    let _ = AUDIO_BUFFER_SIZE;
}
