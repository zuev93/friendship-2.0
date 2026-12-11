use std::cell::RefCell;

use embassy_sync::blocking_mutex::Mutex;

use druzhba_main_controller::app::pcm_i2s::{mono_to_stereo_i2s, pcm_offset_to_i2s};
use druzhba_main_controller::app::tasks::arbiters::volume::VolumeCmd;
use druzhba_main_controller::app::types::{Mode, WarmUpPhase};
use druzhba_main_controller::consts::AUDIO_BUFFER_SIZE;
use druzhba_main_controller::cordic_math::{CordicMath, CordicMutex};
use druzhba_main_controller::mixer_module::MixerModule;
use druzhba_main_controller::tone_module::ToneModule;

fn make_cordic() -> &'static CordicMutex {
    Box::leak(Box::new(Mutex::new(RefCell::new(CordicMath::new()))))
}

fn peak_signed(buf: &[u16]) -> u32 {
    buf.iter()
        .map(|&s| (s as i32 - 32768).unsigned_abs())
        .max()
        .unwrap_or(0)
}

fn estimate_freq(buf: &[u16]) -> f32 {
    let s: Vec<i16> = buf.iter().map(|&x| (x as i32 - 32768) as i16).collect();
    let mut best_lag = 48usize;
    let mut best = f64::MIN;
    for lag in 30..80 {
        let mut c = 0.0f64;
        for i in 0..(s.len() - lag) {
            c += s[i] as f64 * s[i + lag] as f64;
        }
        if c > best {
            best = c;
            best_lag = lag;
        }
    }
    48_000.0 / best_lag as f32
}

#[test]
fn volume_field_drives_mix_output_not_stale_gain() {
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);
    let gen = tone.next_buffer();

    let mut mixer = MixerModule::new(cordic);
    mixer.set_headphones_connected(false);
    mixer.set_buffer_generator(&gen);

    VolumeCmd::set(0);
    mixer.mix();
    assert_eq!(peak_signed(mixer.get_buffer_speakers()), 0);

    VolumeCmd::set(1000);
    mixer.set_buffer_generator(&gen);
    mixer.mix();
    let full = peak_signed(mixer.get_buffer_speakers());
    assert!(full > 20_000, "full vol peak={full}");

    VolumeCmd::set(250);
    mixer.set_buffer_generator(&gen);
    mixer.mix();
    let low = peak_signed(mixer.get_buffer_speakers());
    assert!(low > 0, "low vol silent");
    assert!(
        low < full / 2,
        "vol 250 should be much quieter than 1000: low={low} full={full}"
    );
}

#[test]
fn tone_button_holds_stable_1khz_not_melody() {
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_tone_active(true);
    tone.set_mode(Mode::WarmUp(WarmUpPhase::Init));

    let mut freqs = Vec::new();
    for _ in 0..40 {
        let buf = tone.next_buffer();
        freqs.push(estimate_freq(&buf));
    }

    for f in &freqs {
        assert!(
            (*f - 1000.0).abs() < 40.0,
            "tone_button must stay ~1kHz during WarmUp, got {f} from {freqs:?}"
        );
    }
}

#[test]
fn chain_tone_mixer_i2s_stable_frequency() {
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);

    let mut mixer = MixerModule::new(cordic);
    mixer.set_headphones_connected(false);
    VolumeCmd::set(800);

    let mut pcm = Vec::new();
    for _ in 0..30 {
        let gen = tone.next_buffer();
        mixer.set_buffer_generator(&gen);
        mixer.mix();
        let spk = mixer.get_buffer_speakers();
        let mut stereo = [0u32; AUDIO_BUFFER_SIZE * 2];
        mono_to_stereo_i2s(&spk, &mut stereo);
        for frame in stereo.chunks_exact(2) {
            let s = ((frame[0] >> 8) as i32) as i16;
            pcm.push((s as i32 + 32768) as u16);
        }
    }

    assert!(
        peak_signed(&pcm) > 10_000,
        "chain output silent after tone+mixer+i2s"
    );
    let f = estimate_freq(&pcm[AUDIO_BUFFER_SIZE..]);
    assert!(
        (f - 1000.0).abs() < 40.0,
        "full chain freq={f}, want 1000"
    );

    assert_eq!(pcm_offset_to_i2s(32768), 0);
}

#[test]
fn volume_zero_then_up_changes_peak() {
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);
    let gen = tone.next_buffer();

    let mut m = MixerModule::new(cordic);
    m.set_headphones_connected(false);
    m.set_buffer_generator(&gen);

    VolumeCmd::set(0);
    m.mix();
    let p0 = peak_signed(m.get_buffer_speakers());

    VolumeCmd::set(100);
    m.set_buffer_generator(&gen);
    m.mix();
    let p1 = peak_signed(m.get_buffer_speakers());

    VolumeCmd::set(900);
    m.set_buffer_generator(&gen);
    m.mix();
    let p2 = peak_signed(m.get_buffer_speakers());

    assert_eq!(p0, 0);
    assert!(p1 > 0);
    assert!(p2 > p1 * 2, "p0={p0} p1={p1} p2={p2}");
}
