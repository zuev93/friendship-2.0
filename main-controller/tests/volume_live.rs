use std::cell::RefCell;

use embassy_sync::blocking_mutex::Mutex;

use druzhba_main_controller::app::tasks::arbiters::volume::{VolumeCmd, DEFAULT_VOLUME_RAW};
use druzhba_main_controller::app::types::Mode;
use druzhba_main_controller::consts::AUDIO_BUFFER_SIZE;
use druzhba_main_controller::cordic_math::{CordicMath, CordicMutex};
use druzhba_main_controller::mixer_module::MixerModule;
use druzhba_main_controller::tone_module::ToneModule;

fn make_cordic() -> &'static CordicMutex {
    Box::leak(Box::new(Mutex::new(RefCell::new(CordicMath::new()))))
}

fn peak(buf: &[u16]) -> u32 {
    buf.iter()
        .map(|&s| (s as i32 - 32768).unsigned_abs())
        .max()
        .unwrap_or(0)
}

fn tone_gen(cordic: &'static CordicMutex) -> [u16; AUDIO_BUFFER_SIZE] {
    let mut tone = ToneModule::new(cordic);
    tone.set_mode(Mode::Rx);
    tone.set_tone_active(true);
    tone.next_buffer()
}

#[test]
fn volume_cmd_set_changes_current_raw_immediately() {
    let _lock = VolumeCmd::test_lock();
    VolumeCmd::set(0);
    assert_eq!(VolumeCmd::current_raw(), 0);
    assert_eq!(VolumeCmd::gain_u8(), 0);

    VolumeCmd::set(1000);
    assert_eq!(VolumeCmd::current_raw(), 1000);
    assert_eq!(VolumeCmd::gain_u8(), 255);

    VolumeCmd::set(500);
    assert_eq!(VolumeCmd::current_raw(), 500);
    assert_eq!(VolumeCmd::gain_u8(), 127);

    VolumeCmd::set(DEFAULT_VOLUME_RAW);
}

#[test]
fn mix_peak_follows_volume_cmd_not_stale_field() {
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let gen = tone_gen(cordic);
    let mut mixer = MixerModule::new(cordic);
    mixer.set_buffer_generator(gen);

    VolumeCmd::set(0);
    mixer.mix();
    assert_eq!(peak(&mixer.get_buffer_speakers()), 0, "vol0 must silence");

    VolumeCmd::set(250);
    mixer.mix();
    let p25 = peak(&mixer.get_buffer_speakers());
    assert!(p25 > 0, "vol250 silent");

    VolumeCmd::set(500);
    mixer.set_buffer_generator(gen);
    mixer.mix();
    let p50 = peak(&mixer.get_buffer_speakers());

    VolumeCmd::set(1000);
    mixer.set_buffer_generator(gen);
    mixer.mix();
    let p100 = peak(&mixer.get_buffer_speakers());

    assert!(
        p50 > p25,
        "vol500 must be louder than 250: p25={p25} p50={p50}"
    );
    assert!(
        p100 > p50,
        "vol1000 must be louder than 500: p50={p50} p100={p100}"
    );
    assert!(
        p100 > 20_000,
        "full volume peak too low: {p100}"
    );
    assert!(
        (p50 as f64 / p100 as f64 - 0.5).abs() < 0.08,
        "half/full peak ratio want ~0.5 got {}",
        p50 as f64 / p100 as f64
    );

    VolumeCmd::set(DEFAULT_VOLUME_RAW);
}

#[test]
fn mix_speakers_usb_same_peak_under_volume() {
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let gen = tone_gen(cordic);
    let mut mixer = MixerModule::new(cordic);
    mixer.set_buffer_generator(gen);

    for vol in [0i16, 100, 500, 1000] {
        VolumeCmd::set(vol);
        mixer.set_buffer_generator(gen);
        mixer.mix();
        let spk = peak(&mixer.get_buffer_speakers());
        let usb = peak(&mixer.get_buffer_usb_rx());
        assert_eq!(spk, usb, "speakers/usb mismatch at vol={vol}");
    }

    VolumeCmd::set(DEFAULT_VOLUME_RAW);
}

#[test]
fn volume_zero_is_exact_midpoint_silence() {
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let gen = tone_gen(cordic);
    let mut mixer = MixerModule::new(cordic);
    mixer.set_buffer_generator(gen);
    VolumeCmd::set(0);
    mixer.mix();
    assert!(
        mixer
            .get_buffer_speakers()
            .iter()
            .all(|&s| s == 32768),
        "vol0 must be exact mid"
    );
    VolumeCmd::set(DEFAULT_VOLUME_RAW);
}
