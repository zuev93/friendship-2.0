use std::cell::RefCell;

use embassy_sync::blocking_mutex::Mutex;

use druzhba_main_controller::app::sample_player::{self, SoundId};
use druzhba_main_controller::app::types::{Mode, WarmUpPhase};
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
fn operating_modes_stay_silent_without_tone_button() {
    let mut tone = make_tone();
    for mode in [
        Mode::WarmUp(WarmUpPhase::PowerSettle),
        Mode::WarmUp(WarmUpPhase::Init),
        Mode::Rx,
        Mode::Tx,
        Mode::CoolDown,
    ] {
        tone.set_mode(mode);
        for _ in 0..40 {
            let buf = tone.next_buffer();
            assert!(
                buf.iter().all(|&s| s == 32768),
                "{mode:?} must not inject a test tone"
            );
        }
    }
}

#[test]
fn standby_stops_melody() {
    let mut tone = make_tone();
    tone.set_mode(Mode::WarmUp(WarmUpPhase::Init));
    let _ = tone.next_buffer();
    tone.set_mode(Mode::StandBy);
    let buf = tone.next_buffer();
    assert!(buf.iter().all(|&s| s == 32768));
}

#[test]
fn tone_button_overrides_warmup_for_stable_test_tone() {
    let mut tone = make_tone();
    tone.set_tone_active(true);
    tone.set_mode(Mode::WarmUp(WarmUpPhase::Init));

    for _ in 0..20 {
        let buf = tone.next_buffer();
        let f = estimate_freq_hz(&buf).expect("audible");
        assert!(
            (f - 1000.0).abs() < 50.0,
            "tone_button should force 1kHz, got {f}"
        );
    }
}

fn buffer_has_audible(buf: &[u16; AUDIO_BUFFER_SIZE]) -> bool {
    buf.iter().any(|&s| s != 32768)
}

#[test]
fn startup_stays_silent_until_sink_live_then_plays() {
    sample_player::cancel();
    sample_player::set_sink_live(false);

    sample_player::request(SoundId::Startup);
    assert!(
        sample_player::stream_keepalive(),
        "Startup request must arm keepalive so I2S can start"
    );

    let mut out = [32768u16; AUDIO_BUFFER_SIZE];
    for _ in 0..8 {
        out.fill(0);
        let active = sample_player::drive(&mut out);
        assert!(
            !active,
            "Startup must not claim an active audible clip while sink_live is false"
        );
        assert!(
            !sample_player::is_active(),
            "clip must not start before sink_live"
        );
        assert!(
            out.iter().all(|&s| s == 0),
            "drive must not write Startup PCM while sink_live is false"
        );
    }

    sample_player::set_sink_live(true);

    let mut heard = false;
    for _ in 0..32 {
        out.fill(32768);
        let active = sample_player::drive(&mut out);
        assert!(active, "Startup must drive after sink_live");
        assert!(sample_player::is_active() || buffer_has_audible(&out));
        if buffer_has_audible(&out) {
            heard = true;
            break;
        }
    }
    assert!(
        heard,
        "Startup must produce audible samples once sink_live is true"
    );

    sample_player::cancel();
    sample_player::set_sink_live(false);
}

#[test]
fn cancel_clears_pending_startup_before_sink_live() {
    sample_player::cancel();
    sample_player::set_sink_live(false);
    sample_player::request(SoundId::Startup);
    assert!(sample_player::stream_keepalive());

    sample_player::cancel();
    assert!(
        !sample_player::stream_keepalive(),
        "cancel must drop Startup keepalive while sink is still false"
    );
    assert!(!sample_player::is_active());

    let mut out = [0u16; AUDIO_BUFFER_SIZE];
    sample_player::set_sink_live(true);
    assert!(!sample_player::drive(&mut out));
    assert!(
        out.iter().all(|&s| s == 0),
        "cancelled Startup must not write PCM after sink becomes live"
    );

    sample_player::set_sink_live(false);
}


