use std::cell::RefCell;

use embassy_sync::blocking_mutex::Mutex;

use druzhba_main_controller::app::tasks::arbiters::volume::VolumeCmd;
use druzhba_main_controller::app::types::Mode;
use druzhba_main_controller::consts::AUDIO_BUFFER_SIZE;
use druzhba_main_controller::cordic_math::{CordicMath, CordicMutex};
use druzhba_main_controller::mixer_module::MixerModule;
use druzhba_main_controller::tone_module::ToneModule;

const SAMPLE_RATE: f32 = 48_000.0;
const TONE_HZ: f32 = 1_000.0;
const MID: u16 = 32768;

fn make_cordic() -> &'static CordicMutex {
    Box::leak(Box::new(Mutex::new(RefCell::new(CordicMath::new()))))
}

fn silence() -> [u16; AUDIO_BUFFER_SIZE] {
    [MID; AUDIO_BUFFER_SIZE]
}

fn to_signed(pcm: &[u16]) -> Vec<i16> {
    pcm.iter().map(|&s| (s as i32 - 32768) as i16).collect()
}

fn corr(a: &[i16], b: &[i16]) -> f64 {
    assert_eq!(a.len(), b.len());
    let mut num = 0.0f64;
    let mut da = 0.0f64;
    let mut db = 0.0f64;
    for i in 0..a.len() {
        let x = a[i] as f64;
        let y = b[i] as f64;
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da == 0.0 || db == 0.0 {
        return 0.0;
    }
    num / (da.sqrt() * db.sqrt())
}

fn max_abs_diff(a: &[u16], b: &[u16]) -> u16 {
    a.iter()
        .zip(b.iter())
        .map(|(&x, &y)| x.abs_diff(y))
        .max()
        .unwrap_or(0)
}

fn rms_err(a: &[u16], b: &[u16]) -> f64 {
    let n = a.len() as f64;
    let sum: f64 = a
        .iter()
        .zip(b.iter())
        .map(|(&x, &y)| {
            let d = x as f64 - y as f64;
            d * d
        })
        .sum();
    (sum / n).sqrt()
}

fn make_mixer(cordic: &'static CordicMutex) -> MixerModule {
    let mut m = MixerModule::new(cordic);
    m.set_headphones_connected(false);
    m.set_nr_enabled(false);
    m.set_anf_enabled(false);
    m.set_rx_eq_enabled(false);
    m.set_tx_eq_enabled(false);
    m.set_compression(druzhba_main_controller::app::types::Compression::new(0));
    m.set_buffer_rx(&silence());
    m.set_buffer_mic(&silence());
    m
}

fn make_tone(cordic: &'static CordicMutex) -> ToneModule {
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);
    tone
}

#[test]
fn mixer_gen_passthrough_speakers_full_volume() {
    let _lock = VolumeCmd::test_lock();
    VolumeCmd::set(1000);
    let cordic = make_cordic();
    let mut tone = make_tone(cordic);
    let mut mixer = make_mixer(cordic);

    let gen = tone.next_buffer();
    mixer.set_buffer_generator(&gen);
    mixer.mix();
    let spk = mixer.get_buffer_speakers();

    let max_d = max_abs_diff(&gen, spk);
    let err = rms_err(&gen, spk);
    assert!(
        max_d <= 2,
        "speakers != gen at full volume: max_diff={max_d} rms_err={err}"
    );
    assert!(err < 1.0, "rms error too high: {err}");
}

#[test]
fn mixer_gen_shape_preserved_across_blocks() {
    let _lock = VolumeCmd::test_lock();
    VolumeCmd::set(1000);
    let cordic = make_cordic();
    let mut tone = make_tone(cordic);
    let mut mixer = make_mixer(cordic);

    let mut gen_pcm = Vec::new();
    let mut spk_pcm = Vec::new();
    for _ in 0..16 {
        let gen = tone.next_buffer();
        mixer.set_buffer_rx(&silence());
        mixer.set_buffer_mic(&silence());
        mixer.set_buffer_generator(&gen);
        mixer.mix();
        gen_pcm.extend_from_slice(&gen);
        spk_pcm.extend_from_slice(mixer.get_buffer_speakers());
    }

    let g = to_signed(&gen_pcm);
    let s = to_signed(&spk_pcm);
    let c = corr(&g, &s);
    assert!(c > 0.999, "correlation gen vs speakers too low: {c}");

    let max_d = max_abs_diff(&gen_pcm, &spk_pcm);
    assert!(max_d <= 2, "shape drift max_diff={max_d}");
}

#[test]
fn mixer_volume_scales_gen_linear() {
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let mut tone = make_tone(cordic);
    let gen = tone.next_buffer();

    let mut m_full = make_mixer(cordic);
    VolumeCmd::set(1000);
    m_full.set_buffer_generator(&gen);
    m_full.mix();
    let full = *m_full.get_buffer_speakers();

    let mut m_half = make_mixer(cordic);
    VolumeCmd::set(500);
    m_half.set_buffer_generator(&gen);
    m_half.mix();
    let half = *m_half.get_buffer_speakers();

    let gain_u8 = (500u32 * 255 / 1000) as i32;
    let mut expected = [MID; AUDIO_BUFFER_SIZE];
    for i in 0..AUDIO_BUFFER_SIZE {
        let c = gen[i] as i32 - 32768;
        expected[i] = ((c * gain_u8 / 255) + 32768).clamp(0, 65535) as u16;
    }

    let err = rms_err(&half, &expected);
    assert!(err < 2.0, "half volume not linear: rms_err={err}");

    let full_s = to_signed(&full);
    let half_s = to_signed(&half);
    let peak_full = full_s.iter().map(|x| x.unsigned_abs()).max().unwrap() as f64;
    let peak_half = half_s.iter().map(|x| x.unsigned_abs()).max().unwrap() as f64;
    let ratio = peak_half / peak_full;
    assert!(
        (ratio - 0.5).abs() < 0.05,
        "peak ratio half/full={ratio}, want ~0.5"
    );
}

#[test]
fn mixer_zero_volume_is_silence() {
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let mut tone = make_tone(cordic);
    let mut mixer = make_mixer(cordic);
    VolumeCmd::set(0);
    mixer.set_buffer_generator(&tone.next_buffer());
    mixer.mix();
    let spk = mixer.get_buffer_speakers();
    assert!(spk.iter().all(|&s| s == MID));
}

#[test]
fn mixer_headphones_routes_listen_to_fp_only() {
    let _lock = VolumeCmd::test_lock();
    VolumeCmd::set(1000);
    let cordic = make_cordic();
    let mut tone = make_tone(cordic);
    let mut mixer = make_mixer(cordic);
    mixer.set_headphones_connected(true);
    let gen = tone.next_buffer();
    mixer.set_buffer_generator(&gen);
    mixer.mix();

    let spk = mixer.get_buffer_speakers();
    let hp = mixer.get_buffer_front_panel();
    assert!(spk.iter().all(|&s| s == MID));
    assert!(corr(&to_signed(&gen), &to_signed(hp)) > 0.999);
}

#[test]
fn mixer_speakers_routes_listen_when_no_hp() {
    let _lock = VolumeCmd::test_lock();
    VolumeCmd::set(1000);
    let cordic = make_cordic();
    let mut tone = make_tone(cordic);
    let mut mixer = make_mixer(cordic);
    mixer.set_headphones_connected(false);
    let gen = tone.next_buffer();
    mixer.set_buffer_generator(&gen);
    mixer.mix();

    let spk = mixer.get_buffer_speakers();
    let hp = mixer.get_buffer_front_panel();
    assert!(hp.iter().all(|&s| s == MID));
    assert!(corr(&to_signed(&gen), &to_signed(spk)) > 0.999);
}

#[test]
fn mixer_gen_freq_unchanged() {
    let _lock = VolumeCmd::test_lock();
    VolumeCmd::set(1000);
    let cordic = make_cordic();
    let mut tone = make_tone(cordic);
    let mut mixer = make_mixer(cordic);

    let mut spk_pcm = Vec::new();
    for _ in 0..32 {
        let gen = tone.next_buffer();
        mixer.set_buffer_rx(&silence());
        mixer.set_buffer_mic(&silence());
        mixer.set_buffer_generator(&gen);
        mixer.mix();
        spk_pcm.extend_from_slice(mixer.get_buffer_speakers());
    }

    let s = to_signed(&spk_pcm[AUDIO_BUFFER_SIZE..]);
    let mut best_lag = 0usize;
    let mut best = f64::MIN;
    let min_lag = 20usize;
    let max_lag = 80usize;
    for lag in min_lag..max_lag {
        let mut c = 0.0f64;
        for i in 0..(s.len() - lag) {
            c += s[i] as f64 * s[i + lag] as f64;
        }
        if c > best {
            best = c;
            best_lag = lag;
        }
    }
    let freq = SAMPLE_RATE / best_lag as f32;
    assert!(
        (freq - TONE_HZ).abs() < 25.0,
        "mixer output freq={freq}, want {TONE_HZ}"
    );
}
