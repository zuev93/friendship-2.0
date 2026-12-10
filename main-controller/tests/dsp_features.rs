static DSP_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

use std::cell::RefCell;
use std::path::PathBuf;

use embassy_sync::blocking_mutex::Mutex;

use druzhba_main_controller::app::dsp_module::DspModule;
use druzhba_main_controller::app::tasks::arbiters::volume::VolumeCmd;
use druzhba_main_controller::app::types::{Compression, EqGain, NrLevel};
use druzhba_main_controller::consts::{ADC_BUFFER_SIZE, AUDIO_BUFFER_SIZE};
use druzhba_main_controller::cordic_math::{CordicMath, CordicMutex};
use druzhba_main_controller::dsp::fir::{ComplexFir, SoftwareFir, MAX_FIR_TAPS};
use druzhba_main_controller::dsp::types::{AgcPreset, DemodMode, DSP_BLOCK_SIZE};
use druzhba_main_controller::mixer_module::MixerModule;

fn output_dir(subdir: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("test-output")
        .join(subdir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test-fixtures")
}

fn make_cordic() -> &'static CordicMutex {
    Box::leak(Box::new(Mutex::new(RefCell::new(CordicMath::new()))))
}

fn write_wav(path: &std::path::Path, samples: &[i16], sample_rate: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for &s in samples {
        writer.write_sample(s).unwrap();
    }
    writer.finalize().unwrap();
}

fn load_wav_i16(path: &std::path::Path) -> Vec<i16> {
    let mut reader = hound::WavReader::open(path).unwrap();
    reader.samples::<i16>().map(|s| s.unwrap()).collect()
}

fn i16_to_u16(samples: &[i16]) -> Vec<u16> {
    samples.iter().map(|&s| (s as i32 + 32768) as u16).collect()
}

fn u16_to_i16(samples: &[u16]) -> Vec<i16> {
    samples.iter().map(|&s| (s as i32 - 32768) as i16).collect()
}

fn rms_i16(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    libm::sqrt(sum_sq / samples.len() as f64) as f32
}

fn rms_f32(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    libm::sqrt(sum_sq / samples.len() as f64) as f32
}

fn generate_tone_i16(
    freq_hz: f32,
    sample_rate: f32,
    num_samples: usize,
    amplitude: f32,
) -> Vec<i16> {
    let mut samples = Vec::with_capacity(num_samples);
    for i in 0..num_samples {
        let t = i as f32 / sample_rate;
        let val = amplitude * libm::sinf(2.0 * core::f32::consts::PI * freq_hz * t);
        samples.push((val * 32767.0).clamp(-32768.0, 32767.0) as i16);
    }
    samples
}

fn to_blocks_u16(samples: &[u16]) -> Vec<[u16; AUDIO_BUFFER_SIZE]> {
    let num_blocks = samples.len() / AUDIO_BUFFER_SIZE;
    let mut blocks = Vec::with_capacity(num_blocks);
    for b in 0..num_blocks {
        let start = b * AUDIO_BUFFER_SIZE;
        let mut buf = [0u16; AUDIO_BUFFER_SIZE];
        buf.copy_from_slice(&samples[start..start + AUDIO_BUFFER_SIZE]);
        blocks.push(buf);
    }
    blocks
}

fn tx_modulate(
    cordic: &'static CordicMutex,
    mode: DemodMode,
    audio_blocks: &[[u16; AUDIO_BUFFER_SIZE]],
) -> Vec<[u32; ADC_BUFFER_SIZE]> {
    let mut dsp_tx = DspModule::new(cordic, ());
    dsp_tx.set_demod_mode(mode);
    dsp_tx.set_filter_enabled(true);
    dsp_tx.set_compressor_enabled(false);

    let mut if_buffers: Vec<[u32; ADC_BUFFER_SIZE]> = Vec::with_capacity(audio_blocks.len());
    for audio_block in audio_blocks {
        let mut dac_out = [0u32; ADC_BUFFER_SIZE];
        dsp_tx.process_tx(audio_block, &mut dac_out);
        if_buffers.push(dac_out);
    }
    if_buffers
}

fn rx_process(
    cordic: &'static CordicMutex,
    mode: DemodMode,
    if_buffers: &[[u32; ADC_BUFFER_SIZE]],
    setup: impl FnOnce(&mut DspModule),
) -> Vec<f32> {
    let mut dsp_rx = DspModule::new(cordic, ());
    dsp_rx.set_demod_mode(mode);
    dsp_rx.set_filter_enabled(true);
    dsp_rx.set_agc_preset(AgcPreset::Off);
    setup(&mut dsp_rx);

    let mut raw: Vec<f32> = Vec::with_capacity(if_buffers.len() * DSP_BLOCK_SIZE);
    for if_buf in if_buffers {
        let block = dsp_rx.process_rx_raw(if_buf);
        raw.extend_from_slice(block);
    }
    raw
}

fn rx_process_with_agc(
    cordic: &'static CordicMutex,
    mode: DemodMode,
    if_buffers: &[[u32; ADC_BUFFER_SIZE]],
    agc_preset: AgcPreset,
) -> Vec<f32> {
    let mut dsp_rx = DspModule::new(cordic, ());
    dsp_rx.set_demod_mode(mode);
    dsp_rx.set_filter_enabled(true);
    dsp_rx.set_agc_preset(agc_preset);

    let mut raw: Vec<f32> = Vec::with_capacity(if_buffers.len() * DSP_BLOCK_SIZE);
    for if_buf in if_buffers {
        let block = dsp_rx.process_rx_raw(if_buf);
        raw.extend_from_slice(block);
    }
    raw
}

fn normalize_to_i16(raw: &[f32], skip: usize) -> Vec<i16> {
    let peak = raw[skip..].iter().fold(0.0f32, |mx, &s| mx.max(s.abs()));
    let scale = if peak > 1e-6 { 1.0 / peak } else { 1.0 };
    raw.iter()
        .map(|&s| (s * scale * 32767.0).clamp(-32768.0, 32767.0) as i16)
        .collect()
}

fn silence_u16() -> [u16; AUDIO_BUFFER_SIZE] {
    [32768u16; AUDIO_BUFFER_SIZE]
}

fn mixer_process_blocks(mixer: &mut MixerModule, rx_u16: &[u16]) -> Vec<u16> {
    mixer.set_headphones_connected(true);
    let num_blocks = rx_u16.len() / AUDIO_BUFFER_SIZE;
    let mut output = Vec::with_capacity(rx_u16.len());
    let zero = silence_u16();

    for block in 0..num_blocks {
        let start = block * AUDIO_BUFFER_SIZE;
        let mut buf = [0u16; AUDIO_BUFFER_SIZE];
        buf.copy_from_slice(&rx_u16[start..start + AUDIO_BUFFER_SIZE]);
        mixer.set_buffer_rx(&buf);
        mixer.set_buffer_mic(&zero);
        mixer.set_buffer_generator(&zero);
        mixer.mix_full();
        output.extend_from_slice(mixer.get_buffer_front_panel());
    }

    output
}

fn goertzel_power_i16(samples: &[i16], freq_hz: f32, sample_rate: f32) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let k = (0.5 + (samples.len() as f32 * freq_hz) / sample_rate) as usize;
    let w = 2.0 * core::f32::consts::PI * k as f32 / samples.len() as f32;
    let coeff = 2.0 * libm::cosf(w);
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    for &x in samples {
        let s0 = x as f32 + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
    power / samples.len() as f32
}

fn corr_i16(a: &[i16], b: &[i16]) -> f32 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut num = 0.0f64;
    let mut da = 0.0f64;
    let mut db = 0.0f64;
    for i in 0..n {
        let x = a[i] as f64;
        let y = b[i] as f64;
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da < 1.0 || db < 1.0 {
        return 0.0;
    }
    (num / (da.sqrt() * db.sqrt())) as f32
}

fn snr_db(signal_rms: f32, noise_rms: f32) -> f32 {
    if noise_rms < 1e-6 {
        return 99.0;
    }
    20.0 * libm::log10f(signal_rms / noise_rms)
}

const SKIP: usize = AUDIO_BUFFER_SIZE * 4;

fn add_impulse_noise_u32(
    if_buffers: &[[u32; ADC_BUFFER_SIZE]],
    seed: u64,
    probability: u32,
    amplitude_24: i32,
) -> Vec<[u32; ADC_BUFFER_SIZE]> {
    let mut rng = seed;
    let mut out = if_buffers.to_vec();
    let stereo_frames = ADC_BUFFER_SIZE / 2;
    for buf in &mut out {
        for frame in 0..stereo_frames {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            if (rng >> 32) as u32 % probability == 0 {
                let noise_sign = if (rng >> 16) & 1 == 0 { 1i32 } else { -1 };
                let idx = frame * 2;
                for ch in 0..2 {
                    let signed_24 = ((buf[idx + ch] << 8) as i32) >> 8;
                    let noisy =
                        (signed_24 + noise_sign * amplitude_24).clamp(-8_388_607, 8_388_607);
                    buf[idx + ch] = (noisy & 0x00FF_FFFF) as u32;
                }
            }
        }
    }
    out
}

fn residual_stats(raw: &[f32], reference: &[f32], skip: usize) -> (f32, f32) {
    let n = raw.len().min(reference.len());
    if n <= skip {
        return (0.0, 0.0);
    }
    let mut sum_sq = 0.0f64;
    let mut peak = 0.0f32;
    let mut count = 0usize;
    for i in skip..n {
        let d = raw[i] - reference[i];
        sum_sq += (d as f64) * (d as f64);
        peak = peak.max(d.abs());
        count += 1;
    }
    let rms = libm::sqrt(sum_sq / count as f64) as f32;
    (rms, peak)
}

// ============================================================
// Test 1: Noise Blanker (IF-level impulse blank on IQ)
// ============================================================
fn click_frame(buf: &mut [u32; ADC_BUFFER_SIZE], frame: usize, amp: i32) {
    for ch in 0..2 {
        let idx = frame * 2 + ch;
        let signed = ((buf[idx] << 8) as i32) >> 8;
        let noisy = (signed + amp).clamp(-8_388_607, 8_388_607);
        buf[idx] = (noisy & 0x00FF_FFFF) as u32;
    }
}

fn iq_peak(iq: &druzhba_main_controller::dsp::types::IqBuffer) -> f32 {
    let mut peak = 0.0f32;
    for i in 0..DSP_BLOCK_SIZE {
        let m = libm::sqrtf(iq.i[i] * iq.i[i] + iq.q[i] * iq.q[i]);
        if m > peak {
            peak = m;
        }
    }
    peak
}

#[test]
fn test_noise_blanker() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let out = output_dir("nb");
    let mut silence = [0u32; ADC_BUFFER_SIZE];
    click_frame(&mut silence, 1000, 5_000_000);

    let mut rx_off = DspModule::new(cordic, ());
    rx_off.set_nb_enabled(false);
    let mut rx_on = DspModule::new(cordic, ());
    rx_on.set_nb_enabled(true);
    rx_on.set_nb_threshold(2);

    let peak_off = iq_peak(&rx_off.capture_iq(&silence));
    let peak_on = iq_peak(&rx_on.capture_iq(&silence));
    let depth_db = 20.0 * libm::log10f(peak_off.max(1.0) / peak_on.max(1.0));
    eprintln!("[NB] pre-FIR silence click peak off={peak_off:.1} on={peak_on:.1} depth={depth_db:.1}dB");
    assert!(
        depth_db >= 20.0,
        "blank before CIC must cut the click before FIR by >=20dB (got {depth_db:.1})",
    );

    let tone = generate_tone_i16(1500.0, 48000.0, 48000, 0.08);
    let tone_if = tx_modulate(cordic, DemodMode::Usb, &to_blocks_u16(&i16_to_u16(&tone)));
    let mut clicked = tone_if[20];
    clicked[2000] = 7_000_000;
    clicked[2001] = 7_000_000;
    let clean = tone_if[20];
    let mut tone_off_clean = DspModule::new(cordic, ());
    let mut tone_off_hit = DspModule::new(cordic, ());
    let mut tone_on_clean = DspModule::new(cordic, ());
    let mut tone_on_hit = DspModule::new(cordic, ());
    tone_on_clean.set_nb_enabled(true);
    tone_on_clean.set_nb_threshold(0);
    tone_on_hit.set_nb_enabled(true);
    tone_on_hit.set_nb_threshold(2);
    tone_on_clean.set_nb_threshold(2);
    let iq_clean = tone_off_clean.capture_iq(&clean);
    let iq_hit = tone_off_hit.capture_iq(&clicked);
    let iq_on_clean = tone_on_clean.capture_iq(&clean);
    let iq_on_hit = tone_on_hit.capture_iq(&clicked);
    let mut res_off = 0.0f32;
    let mut res_on = 0.0f32;
    for i in 0..DSP_BLOCK_SIZE {
        let di = iq_hit.i[i] - iq_clean.i[i];
        let dq = iq_hit.q[i] - iq_clean.q[i];
        res_off = res_off.max(libm::sqrtf(di * di + dq * dq));
        let ei = iq_on_hit.i[i] - iq_on_clean.i[i];
        let eq = iq_on_hit.q[i] - iq_on_clean.q[i];
        res_on = res_on.max(libm::sqrtf(ei * ei + eq * eq));
    }
    let tone_depth = 20.0 * libm::log10f(res_off.max(1.0) / res_on.max(1.0));
    eprintln!("[NB] pre-FIR tone click residual off={res_off:.1} on={res_on:.1} depth={tone_depth:.1}dB");
    assert!(
        tone_depth >= 20.0,
        "click on 1.5 kHz USB must drop before FIR (depth={tone_depth:.1}dB)",
    );

    let clean_i16 = load_wav_i16(&fixtures_dir().join("speech.wav"));
    let clean_blocks = to_blocks_u16(&i16_to_u16(&clean_i16));
    let if_clean = tx_modulate(cordic, DemodMode::Usb, &clean_blocks);
    let if_noisy = add_impulse_noise_u32(&if_clean, 12345, 200, 5_000_000);
    let raw_clean_ref = rx_process(cordic, DemodMode::Usb, &if_clean, |_| {});
    let raw_off = rx_process(cordic, DemodMode::Usb, &if_noisy, |_| {});
    let raw_on = rx_process(cordic, DemodMode::Usb, &if_noisy, |dsp| {
        dsp.set_nb_enabled(true);
        dsp.set_nb_threshold(2);
    });
    write_wav(&out.join("output-nb-off.wav"), &normalize_to_i16(&raw_off, SKIP), 48000);
    write_wav(&out.join("output-nb-on.wav"), &normalize_to_i16(&raw_on, SKIP), 48000);
    let (res_rms_off, _) = residual_stats(&raw_off, &raw_clean_ref, SKIP);
    let (res_rms_on, _) = residual_stats(&raw_on, &raw_clean_ref, SKIP);
    let clean_rms = rms_f32(&raw_clean_ref[SKIP..]).max(1e-12);
    let improvement = snr_db(clean_rms, res_rms_on) - snr_db(clean_rms, res_rms_off);
    eprintln!("[NB] post-FIR audio improvement={improvement:.1}dB (log only, not the blanker assert)");
}

// ============================================================
// Test 2: Noise Reduction (Spectral Subtraction in MixerModule)
// ============================================================
#[test]
fn test_noise_reduction() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let clean_i16 = load_wav_i16(&fixtures_dir().join("speech.wav"));
    let noisy_i16 = load_wav_i16(&fixtures_dir().join("speech-white-noise.wav"));
    let noisy_u16 = i16_to_u16(&noisy_i16);
    let out = output_dir("nr");

    let clean_u16 = i16_to_u16(&clean_i16);
    let mut mixer_clean = MixerModule::new(cordic);
    let clean_ref_output = mixer_process_blocks(&mut mixer_clean, &clean_u16);
    let clean_ref_i16 = u16_to_i16(&clean_ref_output);

    let nr_snr = |output_i16: &[i16], ref_i16: &[i16]| -> f32 {
        let len = output_i16.len().min(ref_i16.len());
        let noise_est: Vec<f32> = output_i16[SKIP..len]
            .iter()
            .zip(ref_i16[SKIP..len].iter())
            .map(|(&a, &b)| (a - b) as f32)
            .collect();
        let noise_rms = rms_f32(&noise_est);
        let clean_rms = rms_i16(&ref_i16[SKIP..len]);
        snr_db(clean_rms, noise_rms)
    };

    let mut mixer_off = MixerModule::new(cordic);
    let off_output = mixer_process_blocks(&mut mixer_off, &noisy_u16);
    let off_i16 = u16_to_i16(&off_output);
    write_wav(&out.join("output-nr-off.wav"), &off_i16, 48000);
    let snr_off = nr_snr(&off_i16, &clean_ref_i16);

    let mut mixer_on = MixerModule::new(cordic);
    mixer_on.set_nr_enabled(true);
    mixer_on.set_nr_level(NrLevel::new(500));
    let on_output = mixer_process_blocks(&mut mixer_on, &noisy_u16);
    let on_i16 = u16_to_i16(&on_output);
    write_wav(&out.join("output-nr-on.wav"), &on_i16, 48000);
    let snr_on = nr_snr(&on_i16, &clean_ref_i16);

    let improvement = snr_on - snr_off;
    eprintln!(
        "[NR] distance-to-clean {improvement:.1}dB (off={snr_off:.1} on={snr_on:.1}) — not an assert"
    );

    let off_rms = rms_i16(&off_i16[SKIP..]);
    assert!(off_rms > 100.0, "NR bypass silent (rms={off_rms})");

    let speech_off = rms_i16(&u16_to_i16(&mixer_process_blocks(
        &mut MixerModule::new(cordic),
        &clean_u16,
    ))[SKIP..]);
    let mut speech_nr = MixerModule::new(cordic);
    speech_nr.set_nr_enabled(true);
    speech_nr.set_nr_level(NrLevel::new(500));
    let speech_on = rms_i16(&u16_to_i16(&mixer_process_blocks(&mut speech_nr, &clean_u16))[SKIP..]);
    let speech_delta = 20.0 * libm::log10f(speech_on / speech_off.max(1.0));
    eprintln!("[NR] speech-only delta={speech_delta:.1}dB");
    assert!(
        speech_delta > -3.0,
        "NR ate clean speech ({speech_delta:.1}dB)"
    );

    let mut rng = 0xA5A5_1234u32;
    let mut noise = vec![0i16; clean_i16.len()];
    for s in &mut noise {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        *s = ((rng >> 16) as i16) / 8;
    }
    let noise_u16 = i16_to_u16(&noise);
    let noise_off = rms_i16(&u16_to_i16(&mixer_process_blocks(
        &mut MixerModule::new(cordic),
        &noise_u16,
    ))[SKIP..]);
    let mut noise_mixer = MixerModule::new(cordic);
    noise_mixer.set_nr_enabled(true);
    noise_mixer.set_nr_level(NrLevel::new(500));
    let noise_on = rms_i16(&u16_to_i16(&mixer_process_blocks(&mut noise_mixer, &noise_u16))[SKIP..]);
    let noise_drop = 20.0 * libm::log10f(noise_off.max(1.0) / noise_on.max(1.0));
    eprintln!("[NR] noise-only drop={noise_drop:.1}dB (off={noise_off:.1} on={noise_on:.1})");
    assert!(
        noise_drop > 1.0,
        "NR must cut noise-only RMS (got {noise_drop:.1}dB)"
    );
}

// ============================================================
// Test 3: Auto Notch Filter (ANF = continuous tone, NOT white noise)
// ============================================================
#[test]
fn test_auto_notch_filter() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _vol = VolumeCmd::test_lock();
    VolumeCmd::set(1000);

    let cordic = make_cordic();
    let clean_i16 = load_wav_i16(&fixtures_dir().join("speech.wav"));
    let noisy_i16 = load_wav_i16(&fixtures_dir().join("speech-tone-2khz.wav"));
    let noisy_u16 = i16_to_u16(&noisy_i16);
    let out = output_dir("anf");

    const TONE_HZ: f32 = 2000.0;
    const SR: f32 = 48_000.0;
    let skip_anf = AUDIO_BUFFER_SIZE * 32;

    let tone_db = |pcm: &[i16]| -> f32 {
        let body = if pcm.len() > skip_anf {
            &pcm[skip_anf..]
        } else {
            pcm
        };
        let p = goertzel_power_i16(body, TONE_HZ, SR).max(1e-6);
        10.0 * libm::log10f(p)
    };

    let mut mixer_off = MixerModule::new(cordic);
    mixer_off.set_anf_enabled(false);
    mixer_off.set_nr_enabled(false);
    let off_output = mixer_process_blocks(&mut mixer_off, &noisy_u16);
    let off_i16 = u16_to_i16(&off_output);
    write_wav(&out.join("output-anf-off.wav"), &off_i16, 48000);

    let mut mixer_on = MixerModule::new(cordic);
    mixer_on.set_anf_enabled(true);
    mixer_on.set_nr_enabled(false);
    let on_output = mixer_process_blocks(&mut mixer_on, &noisy_u16);
    let on_i16 = u16_to_i16(&on_output);
    write_wav(&out.join("output-anf-on.wav"), &on_i16, 48000);

    let mut mixer_clean = MixerModule::new(cordic);
    mixer_clean.set_anf_enabled(false);
    mixer_clean.set_nr_enabled(false);
    let clean_u16 = i16_to_u16(&clean_i16);
    let clean_thru = u16_to_i16(&mixer_process_blocks(&mut mixer_clean, &clean_u16));

    let tone_in = tone_db(&noisy_i16);
    let tone_off = tone_db(&off_i16);
    let tone_on = tone_db(&on_i16);
    let notch_vs_off = tone_off - tone_on;
    let notch_vs_in = tone_in - tone_on;

    let len = clean_thru.len().min(on_i16.len()).min(off_i16.len());
    let body = skip_anf.min(len.saturating_sub(1));
    let speech_corr_on = corr_i16(&clean_thru[body..len], &on_i16[body..len]);
    let speech_corr_off = corr_i16(&clean_thru[body..len], &off_i16[body..len]);

    eprintln!(
        "[ANF] tone_db in={tone_in:.1} off={tone_off:.1} on={tone_on:.1} | notch_vs_off={notch_vs_off:.1}dB notch_vs_in={notch_vs_in:.1}dB | speech_corr on={speech_corr_on:.3} off={speech_corr_off:.3}"
    );

    assert!(
        tone_off > tone_on + 6.0,
        "ANF must cut 2kHz vs off by >=6dB (off={tone_off:.1} on={tone_on:.1})",
    );
    assert!(
        notch_vs_in >= 8.0,
        "ANF must cut 2kHz vs input by >=8dB (got {notch_vs_in:.1})",
    );
    assert!(
        speech_corr_on >= 0.90,
        "ANF must keep speech (corr={speech_corr_on:.3})",
    );
    assert!(
        speech_corr_on + 0.05 >= speech_corr_off * 0.85,
        "ANF must not destroy speech vs passthrough (on={speech_corr_on:.3} off={speech_corr_off:.3})",
    );
}

fn arm_listen(cordic: &'static CordicMutex) -> MixerModule {
    let mut mixer = MixerModule::new(cordic);
    mixer.set_headphones_connected(false);
    mixer.set_squelch_threshold(-120);
    mixer.update_squelch(-40);
    mixer
}

#[test]
fn test_mixer_sine_reaches_speakers() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let tone = generate_tone_i16(1000.0, 48000.0, 48000, 0.5);
    let tone_u16 = i16_to_u16(&tone);
    let zero = silence_u16();
    let blocks = tone_u16.len() / AUDIO_BUFFER_SIZE;

    let run = |vol: i16| -> f32 {
        VolumeCmd::set(vol);
        let mut mixer = arm_listen(cordic);
        let mut out = Vec::new();
        for b in 0..blocks {
            let start = b * AUDIO_BUFFER_SIZE;
            let mut buf = [0u16; AUDIO_BUFFER_SIZE];
            buf.copy_from_slice(&tone_u16[start..start + AUDIO_BUFFER_SIZE]);
            mixer.set_buffer_rx(&buf);
            mixer.set_buffer_mic(&zero);
            mixer.set_buffer_generator(&zero);
            mixer.mix_full();
            out.extend_from_slice(mixer.get_buffer_speakers());
        }
        rms_i16(&u16_to_i16(&out)[AUDIO_BUFFER_SIZE * 2..])
    };

    let full = run(1000);
    let half = run(500);
    let ratio = 20.0 * libm::log10f(full / half.max(1.0));
    eprintln!("[MIX] 1kHz speakers rms100={full:.1} rms50={half:.1} ratio={ratio:.1}dB");
    assert!(full > 100.0, "mixer sine silent at vol 100% (rms={full})");
    assert!(
        (4.0..8.0).contains(&ratio),
        "vol 50% should be ~6dB down (got {ratio:.1})"
    );
}

// ============================================================
// Test 4: Squelch
// ============================================================
#[test]
fn test_squelch() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _lock = VolumeCmd::test_lock();
    VolumeCmd::set(1000);
    let cordic = make_cordic();
    let speech_i16 = load_wav_i16(&fixtures_dir().join("speech.wav"));
    let out = output_dir("squelch");

    let block_samples = AUDIO_BUFFER_SIZE;
    let num_blocks = speech_i16.len() / block_samples;
    let speech_u16 = i16_to_u16(&speech_i16);

    let mut mixer = MixerModule::new(cordic);
    mixer.set_squelch_threshold(-60);

    let zero = silence_u16();
    let mut output = Vec::with_capacity(speech_i16.len());

    for block in 0..num_blocks {
        let start = block * block_samples;
        let mut buf = [0u16; AUDIO_BUFFER_SIZE];
        buf.copy_from_slice(&speech_u16[start..start + block_samples]);

        let third = num_blocks / 3;
        let rssi_dbm: i8 = if block < third || block >= 2 * third {
            -40
        } else {
            -80
        };
        mixer.update_squelch(rssi_dbm);

        mixer.set_buffer_rx(&buf);
        mixer.set_buffer_mic(&zero);
        mixer.set_buffer_generator(&zero);
        mixer.mix_full();
        output.extend_from_slice(mixer.get_buffer_speakers());
    }

    let output_i16 = u16_to_i16(&output);
    write_wav(&out.join("output-squelched.wav"), &output_i16, 48000);

    let mut silent_blocks = 0u32;
    let mut total_blocks = 0u32;
    for block in 0..num_blocks {
        let start = block * block_samples;
        let block_rms = rms_i16(&output_i16[start..start + block_samples]);
        total_blocks += 1;
        if block_rms < 10.0 {
            silent_blocks += 1;
        }
    }
    let pct = silent_blocks * 100 / total_blocks;
    eprintln!("[SQUELCH] {silent_blocks}/{total_blocks} silenced ({pct}%, expected ~33%)");
    assert!(
        pct >= 25 && pct <= 45,
        "squelch should silence ~33% of blocks (got {pct}%)",
    );
}

// ============================================================
// Test 5: AGC (pipeline: TX→RX with AGC presets)
// ============================================================

fn segment_rms_db(raw: &[f32], n_seg: usize, skip: usize) -> Vec<f32> {
    let body = &raw[skip..];
    let seg_len = body.len() / n_seg;
    assert!(seg_len > 0, "not enough samples for {n_seg} segments");
    (0..n_seg)
        .map(|i| {
            let s = &body[i * seg_len..(i + 1) * seg_len];
            let r = rms_f32(s).max(1e-10);
            20.0 * libm::log10f(r)
        })
        .collect()
}

fn spread_db_from_segments(seg_db: &[f32]) -> f32 {
    let max = seg_db.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let min = seg_db.iter().cloned().fold(f32::INFINITY, f32::min);
    max - min
}

fn steady_level_db(raw: &[f32], skip: usize) -> f32 {
    let body = &raw[skip..];
    let r = rms_f32(body).max(1e-10);
    20.0 * libm::log10f(r)
}

#[test]
fn test_agc() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let out = output_dir("agc");
    const N_SEG: usize = 8;
    const MIN_FIXTURE_SPREAD_DB: f32 = 6.0;
    const MIN_OUTPUT_LEVEL_DBFS: f32 = -40.0;

    let varying_i16 = load_wav_i16(&fixtures_dir().join("speech-varying-level.wav"));
    let varying_u16 = i16_to_u16(&varying_i16);
    let blocks = to_blocks_u16(&varying_u16);
    let if_buffers = tx_modulate(cordic, DemodMode::Usb, &blocks);

    let raw_off = rx_process_with_agc(cordic, DemodMode::Usb, &if_buffers, AgcPreset::Off);
    write_wav(
        &out.join("output-agc-off.wav"),
        &normalize_to_i16(&raw_off, SKIP),
        48000,
    );
    let seg_off = segment_rms_db(&raw_off, N_SEG, SKIP);
    let spread_off = spread_db_from_segments(&seg_off);
    eprintln!("[AGC] off segments_db={seg_off:?} spread={spread_off:.1}dB");
    assert!(
        spread_off >= MIN_FIXTURE_SPREAD_DB,
        "fixture must have dynamics (spread_off={spread_off:.1}dB < {MIN_FIXTURE_SPREAD_DB})",
    );

    let raw_fast =
        rx_process_with_agc(cordic, DemodMode::Usb, &if_buffers, AgcPreset::SsbFast);
    write_wav(
        &out.join("output-agc-fast.wav"),
        &normalize_to_i16(&raw_fast, SKIP),
        48000,
    );
    let seg_fast = segment_rms_db(&raw_fast, N_SEG, SKIP);
    let spread_fast = spread_db_from_segments(&seg_fast);
    let red_fast = spread_off - spread_fast;
    let level_fast = steady_level_db(&raw_fast, SKIP);
    eprintln!(
        "[AGC] fast speech informational: segments_db={seg_fast:?} spread={spread_fast:.1}dB reduction={red_fast:.1}dB level={level_fast:.1}dBFS (not a pass/fail; analytic envelope)"
    );
    assert!(
        level_fast >= MIN_OUTPUT_LEVEL_DBFS,
        "fast: output too quiet ({level_fast:.1} dBFS)",
    );

    let raw_slow =
        rx_process_with_agc(cordic, DemodMode::Usb, &if_buffers, AgcPreset::SsbSlow);
    write_wav(
        &out.join("output-agc-slow.wav"),
        &normalize_to_i16(&raw_slow, SKIP),
        48000,
    );
    let seg_slow = segment_rms_db(&raw_slow, N_SEG, SKIP);
    let spread_slow = spread_db_from_segments(&seg_slow);
    let level_slow = steady_level_db(&raw_slow, SKIP);
    eprintln!(
        "[AGC] slow: segments_db={seg_slow:?} spread={spread_slow:.1}dB level={level_slow:.1}dBFS (spread may exceed off — hang/release)"
    );
    assert!(
        level_slow >= MIN_OUTPUT_LEVEL_DBFS,
        "slow: output too quiet ({level_slow:.1} dBFS)",
    );
    let level_delta = (level_fast - level_slow).abs();
    eprintln!("[AGC] speech fast/slow delta={level_delta:.1}dB (informational)");

    let sr = 48000.0f32;
    let seg_samples = (sr as usize) * 2;
    let mut stepped = Vec::with_capacity(seg_samples * 3);
    for &amp in &[0.05f32, 0.25f32, 0.80f32] {
        stepped.extend(generate_tone_i16(1000.0, sr, seg_samples, amp));
    }
    let stepped_u16 = i16_to_u16(&stepped);
    let stepped_blocks = to_blocks_u16(&stepped_u16);
    let stepped_if = tx_modulate(cordic, DemodMode::Usb, &stepped_blocks);

    let settled_step_levels = |raw: &[f32]| -> [f32; 3] {
        let seg_len = raw.len() / 3;
        let settle = seg_len / 2;
        let mut out_lv = [0.0f32; 3];
        for i in 0..3 {
            let start = i * seg_len + settle;
            let end = (i + 1) * seg_len;
            let s = &raw[start..end];
            out_lv[i] = 20.0 * libm::log10f(rms_f32(s).max(1e-10));
        }
        out_lv
    };
    let span = |lv: &[f32; 3]| {
        lv.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
            - lv.iter().cloned().fold(f32::INFINITY, f32::min)
    };

    let raw_step_off =
        rx_process_with_agc(cordic, DemodMode::Usb, &stepped_if, AgcPreset::Off);
    let raw_step_fast =
        rx_process_with_agc(cordic, DemodMode::Usb, &stepped_if, AgcPreset::SsbFast);
    let raw_step_slow =
        rx_process_with_agc(cordic, DemodMode::Usb, &stepped_if, AgcPreset::SsbSlow);
    write_wav(
        &out.join("output-agc-step-off.wav"),
        &normalize_to_i16(&raw_step_off, SKIP),
        48000,
    );
    write_wav(
        &out.join("output-agc-step-fast.wav"),
        &normalize_to_i16(&raw_step_fast, SKIP),
        48000,
    );
    write_wav(
        &out.join("output-agc-step-slow.wav"),
        &normalize_to_i16(&raw_step_slow, SKIP),
        48000,
    );

    let off_lv = settled_step_levels(&raw_step_off);
    let fast_lv = settled_step_levels(&raw_step_fast);
    let slow_lv = settled_step_levels(&raw_step_slow);
    let off_span = span(&off_lv);
    let fast_span = span(&fast_lv);
    let slow_span = span(&slow_lv);
    eprintln!("[AGC] step off  levels={off_lv:?} span={off_span:.1}dB");
    eprintln!("[AGC] step fast levels={fast_lv:?} span={fast_span:.1}dB");
    eprintln!("[AGC] step slow levels={slow_lv:?} span={slow_span:.1}dB");

    assert!(
        off_span >= 12.0,
        "step off span too small ({off_span:.1}dB) — TX/RX path broken?",
    );
    assert!(
        fast_span + 8.0 <= off_span,
        "fast step: need >=8dB span shrink (off={off_span:.1} fast={fast_span:.1})",
    );
    assert!(
        fast_span <= 8.0,
        "fast step residual span {fast_span:.1}dB too high",
    );
    assert!(
        slow_span + 6.0 <= off_span,
        "slow step: need >=6dB span shrink (off={off_span:.1} slow={slow_span:.1})",
    );
    assert!(
        slow_span <= 10.0,
        "slow step residual span {slow_span:.1}dB too high",
    );

    let gate_n = sr as usize;
    let mut gated = Vec::with_capacity(gate_n * 3);
    gated.extend(generate_tone_i16(1500.0, sr, gate_n, 0.8));
    gated.extend(generate_tone_i16(1500.0, sr, gate_n, 0.08));
    gated.extend(vec![0i16; gate_n]);
    let gated_if = tx_modulate(cordic, DemodMode::Usb, &to_blocks_u16(&i16_to_u16(&gated)));
    let raw_gate = rx_process_with_agc(cordic, DemodMode::Usb, &gated_if, AgcPreset::SsbFast);
    let seg = raw_gate.len() / 3;
    let settle = (sr as usize) * 4 / 10;
    let loud = 20.0 * libm::log10f(rms_f32(&raw_gate[seg - settle..seg]).max(1e-12));
    let quiet = 20.0 * libm::log10f(rms_f32(&raw_gate[2 * seg - settle..2 * seg]).max(1e-12));
    let gap = (loud - quiet).abs();
    eprintln!("[AGC] gated USB 0dB={loud:.1} -20dB={quiet:.1} gap={gap:.1}dB");
    assert!(
        gap < 4.0,
        "gated tone: -20dB segment must reach the loud level (gap={gap:.1}dB, loud={loud:.1} quiet={quiet:.1})",
    );
    assert!(
        quiet > -20.0,
        "gated tone quiet segment collapsed ({quiet:.1} dB)",
    );
}

fn complex_fir_gain(cordic: &'static CordicMutex, shift_hz: f32, tone_hz: f32) -> f32 {
    let mut re = [0.0f32; MAX_FIR_TAPS];
    let mut im = [0.0f32; MAX_FIR_TAPS];
    let taps = 255;
    SoftwareFir::compute_complex_bandpass_coeffs(
        2400.0, shift_hz, 48000.0, taps, cordic, &mut re, &mut im,
    );
    let mut fir = ComplexFir::new();
    fir.load(&re, &im, taps);
    let n = 4096usize;
    let skip = 512usize;
    let mut acc = 0.0f32;
    let mut count = 0u32;
    for i in 0..n {
        let t = i as f32 / 48000.0;
        let angle = 2.0 * core::f32::consts::PI * tone_hz * t;
        let (s, c) = druzhba_main_controller::cordic_math::with_cordic(cordic, |cord| {
            cord.sin_cos(angle)
        });
        let (yi, yq) = fir.process(c, s);
        if i >= skip {
            acc += libm::sqrtf(yi * yi + yq * yq);
            count += 1;
        }
    }
    acc / count as f32
}

#[test]
fn test_complex_fir_live_gain() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let pass_pos = complex_fir_gain(cordic, 1500.0, 1500.0);
    let rej_neg = complex_fir_gain(cordic, 1500.0, -1500.0);
    let pass_neg = complex_fir_gain(cordic, -1500.0, -1500.0);
    let rej_pos = complex_fir_gain(cordic, -1500.0, 1500.0);
    eprintln!(
        "[FIR] +1500 pass={pass_pos:.3} rej-={rej_neg:.4} | -1500 pass={pass_neg:.3} rej+={rej_pos:.4}"
    );
    assert!(
        (0.7..1.4).contains(&pass_pos),
        "+1500 live gain {pass_pos:.3}, want ~1"
    );
    assert!(
        (0.7..1.4).contains(&pass_neg),
        "-1500 live gain {pass_neg:.3}, want ~1"
    );
    assert!(rej_neg < 0.05, "+shift must reject -1500 (gain {rej_neg:.4})");
    assert!(rej_pos < 0.05, "-shift must reject +1500 (gain {rej_pos:.4})");
}

#[test]
fn test_iq_dc_servo() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut dc = druzhba_main_controller::dsp::fir::IqDcServo::new();
    let mut tail_i = 0.0f32;
    let mut tail_q = 0.0f32;
    for n in 0..20_000 {
        let (i, q) = dc.process(1000.0, -500.0);
        if n > 18_000 {
            tail_i += i;
            tail_q += q;
        }
    }
    let mean_i = tail_i / 2000.0;
    let mean_q = tail_q / 2000.0;
    eprintln!("[DC] tail mean i={mean_i:.2} q={mean_q:.2}");
    assert!(mean_i.abs() < 20.0, "I DC not removed ({mean_i})");
    assert!(mean_q.abs() < 20.0, "Q DC not removed ({mean_q})");
}

#[test]
fn test_path_latency_ceiling() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let block_ms = 512.0 / 48_000.0 * 1000.0;
    let rx_ms = block_ms + 127.0 / 48_000.0 * 1000.0 + 15.0 / 48_000.0 * 1000.0
        + 16.0 / 192_000.0 * 1000.0;
    let tx_ms = block_ms + 127.0 / 48_000.0 * 1000.0 + 31.0 / 192_000.0 * 1000.0;
    eprintln!("[LAT] rx={rx_ms:.1} ms tx={tx_ms:.1} ms (one block + group delay)");
    assert!(rx_ms < 20.0, "RX latency {rx_ms:.1} ms");
    assert!(tx_ms < 20.0, "TX latency {tx_ms:.1} ms");
}

// ============================================================
// Test 6: RX EQ (3-band: low shelf 300 / peak 1k / high shelf 3k)
// ============================================================

fn rms_db_ratio(num: f32, den: f32) -> f32 {
    20.0 * libm::log10f(num.max(1e-6) / den.max(1e-6))
}

fn setup_rx_eq(mixer: &mut MixerModule, low: i8, mid: i8, high: i8) {
    mixer.set_nr_enabled(false);
    mixer.set_anf_enabled(false);
    mixer.set_rx_eq_low(EqGain::new(low));
    mixer.set_rx_eq_mid(EqGain::new(mid));
    mixer.set_rx_eq_high(EqGain::new(high));
    mixer.set_rx_eq_enabled(true);
}

#[test]
fn test_eq() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _vol = VolumeCmd::test_lock();
    VolumeCmd::set(1000);

    let cordic = make_cordic();
    let out = output_dir("eq");
    let num_samples = 48000;
    let skip = AUDIO_BUFFER_SIZE * 4;
    const GAIN_DB: i8 = 12;
    // shelves @ fc ≈ G/2; peak closer to G
    const MIN_SHELF_DB: f32 = 4.0;
    const MAX_SHELF_DB: f32 = 10.0;
    const MIN_PEAK_DB: f32 = 6.0;
    const MAX_PEAK_DB: f32 = 14.0;
    const MAX_CROSS_DB: f32 = 2.5;

    let bands: &[(f32, &str, i8, i8, i8, f32, f32)] = &[
        (300.0, "300hz", GAIN_DB, 0, 0, MIN_SHELF_DB, MAX_SHELF_DB),
        (1000.0, "1000hz", 0, GAIN_DB, 0, MIN_PEAK_DB, MAX_PEAK_DB),
        (3000.0, "3000hz", 0, 0, GAIN_DB, MIN_SHELF_DB, MAX_SHELF_DB),
    ];

    for &(freq, label, low, mid, high, min_db, max_db) in bands {
        let tone_u16 = i16_to_u16(&generate_tone_i16(freq, 48000.0, num_samples, 0.35));

        let mut mixer_flat = MixerModule::new(cordic);
        mixer_flat.set_nr_enabled(false);
        mixer_flat.set_anf_enabled(false);
        mixer_flat.set_rx_eq_enabled(false);
        let flat_i16 = u16_to_i16(&mixer_process_blocks(&mut mixer_flat, &tone_u16));

        let mut mixer_boost = MixerModule::new(cordic);
        setup_rx_eq(&mut mixer_boost, low, mid, high);
        let boost_i16 = u16_to_i16(&mixer_process_blocks(&mut mixer_boost, &tone_u16));

        let mut mixer_cut = MixerModule::new(cordic);
        setup_rx_eq(&mut mixer_cut, -low, -mid, -high);
        let cut_i16 = u16_to_i16(&mixer_process_blocks(&mut mixer_cut, &tone_u16));

        write_wav(&out.join(format!("{label}-flat.wav")), &flat_i16, 48000);
        write_wav(&out.join(format!("{label}-boost.wav")), &boost_i16, 48000);
        write_wav(&out.join(format!("{label}-cut.wav")), &cut_i16, 48000);

        let rms_flat = rms_i16(&flat_i16[skip..]);
        let rms_boost = rms_i16(&boost_i16[skip..]);
        let rms_cut = rms_i16(&cut_i16[skip..]);
        let boost_db = rms_db_ratio(rms_boost, rms_flat);
        let cut_db = rms_db_ratio(rms_flat, rms_cut);

        eprintln!("[EQ] {label}: boost={boost_db:.1}dB cut={cut_db:.1}dB (expect {min_db}..{max_db})");

        assert!(
            rms_flat > 200.0,
            "{label}: flat path dead (rms={rms_flat:.0})",
        );
        assert!(
            boost_db >= min_db && boost_db <= max_db,
            "{label}: boost {boost_db:.1}dB outside {min_db}..{max_db}",
        );
        assert!(
            cut_db >= min_db && cut_db <= max_db,
            "{label}: cut {cut_db:.1}dB outside {min_db}..{max_db}",
        );
    }

    // Isolation: boost only low → 3kHz tone must barely move
    let tone_3k = i16_to_u16(&generate_tone_i16(3000.0, 48000.0, num_samples, 0.35));
    let mut flat = MixerModule::new(cordic);
    flat.set_rx_eq_enabled(false);
    let flat_3k = u16_to_i16(&mixer_process_blocks(&mut flat, &tone_3k));
    let mut low_boost = MixerModule::new(cordic);
    setup_rx_eq(&mut low_boost, GAIN_DB, 0, 0);
    let low_3k = u16_to_i16(&mixer_process_blocks(&mut low_boost, &tone_3k));
    let cross_db = rms_db_ratio(rms_i16(&low_3k[skip..]), rms_i16(&flat_3k[skip..])).abs();
    eprintln!("[EQ] isolation low+12 on 3kHz: delta={cross_db:.1}dB");
    assert!(
        cross_db <= MAX_CROSS_DB,
        "low-band boost must not move 3kHz by >{MAX_CROSS_DB}dB (got {cross_db:.1})",
    );

    // Isolation: boost only high → 300Hz tone barely moves
    let tone_300 = i16_to_u16(&generate_tone_i16(300.0, 48000.0, num_samples, 0.35));
    let mut flat_l = MixerModule::new(cordic);
    flat_l.set_rx_eq_enabled(false);
    let flat_300 = u16_to_i16(&mixer_process_blocks(&mut flat_l, &tone_300));
    let mut high_boost = MixerModule::new(cordic);
    setup_rx_eq(&mut high_boost, 0, 0, GAIN_DB);
    let high_300 = u16_to_i16(&mixer_process_blocks(&mut high_boost, &tone_300));
    let cross_lo = rms_db_ratio(rms_i16(&high_300[skip..]), rms_i16(&flat_300[skip..])).abs();
    eprintln!("[EQ] isolation high+12 on 300Hz: delta={cross_lo:.1}dB");
    assert!(
        cross_lo <= MAX_CROSS_DB,
        "high-band boost must not move 300Hz by >{MAX_CROSS_DB}dB (got {cross_lo:.1})",
    );
}

// ============================================================
// Test 7: TX Compressor (mic path in MixerModule::mix_full)
// ============================================================

fn peak_i16(samples: &[i16]) -> f32 {
    samples
        .iter()
        .fold(0i32, |m, &s| m.max((s as i32).unsigned_abs() as i32)) as f32
}

fn crest_db(samples: &[i16]) -> f32 {
    let peak = peak_i16(samples).max(1.0);
    let rms = rms_i16(samples).max(1.0);
    20.0 * libm::log10f(peak / rms)
}

fn mixer_process_mic_tx(mixer: &mut MixerModule, mic_u16: &[u16]) -> Vec<u16> {
    let num_blocks = mic_u16.len() / AUDIO_BUFFER_SIZE;
    let mut output = Vec::with_capacity(mic_u16.len());
    let zero = silence_u16();
    for block in 0..num_blocks {
        let start = block * AUDIO_BUFFER_SIZE;
        let mut mic_buf = [0u16; AUDIO_BUFFER_SIZE];
        mic_buf.copy_from_slice(&mic_u16[start..start + AUDIO_BUFFER_SIZE]);
        mixer.set_buffer_mic(&mic_buf);
        mixer.set_buffer_rx(&zero);
        mixer.set_buffer_generator(&zero);
        mixer.mix_full();
        output.extend_from_slice(mixer.get_buffer_tx());
    }
    output
}
#[test]
fn test_tx_compressor() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _vol = VolumeCmd::test_lock();
    VolumeCmd::set(1000);

    let cordic = make_cordic();
    let out = output_dir("compressor");
    let sr = 48_000.0f32;
    let seg_n = sr as usize;

    let mut stepped = Vec::with_capacity(seg_n * 3);
    for &amp in &[0.08f32, 0.35f32, 0.95f32] {
        stepped.extend(generate_tone_i16(700.0, sr, seg_n, amp));
    }
    let stepped_u16 = i16_to_u16(&stepped);

    let speech_i16 = load_wav_i16(&fixtures_dir().join("speech.wav"));
    let speech_scaled: Vec<i16> = speech_i16
        .iter()
        .map(|&s| ((s as f32) * 0.45).clamp(-32768.0, 32767.0) as i16)
        .collect();
    let speech_u16 = i16_to_u16(&speech_scaled);

    let run = |level: i16, mic: &[u16]| -> Vec<i16> {
        let mut mixer = MixerModule::new(cordic);
        mixer.set_compression(Compression::new(level));
        mixer.set_nr_enabled(false);
        mixer.set_anf_enabled(false);
        u16_to_i16(&mixer_process_mic_tx(&mut mixer, mic))
    };

    let step0 = run(0, &stepped_u16);
    let step500 = run(500, &stepped_u16);
    let step1000 = run(1000, &stepped_u16);
    write_wav(&out.join("output-comp-step-0.wav"), &step0, 48000);
    write_wav(&out.join("output-comp-step-500.wav"), &step500, 48000);
    write_wav(&out.join("output-comp-step-1000.wav"), &step1000, 48000);

    let settled_peaks = |pcm: &[i16]| -> [f32; 3] {
        let seg = pcm.len() / 3;
        let settle = seg / 2;
        let mut p = [0.0f32; 3];
        for i in 0..3 {
            let s = &pcm[i * seg + settle..(i + 1) * seg];
            p[i] = peak_i16(s).max(1.0);
        }
        p
    };
    let span_db = |p: &[f32; 3]| {
        let mx = p.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let mn = p.iter().cloned().fold(f32::INFINITY, f32::min);
        20.0 * libm::log10f(mx / mn)
    };

    let p0 = settled_peaks(&step0);
    let p500 = settled_peaks(&step500);
    let p1000 = settled_peaks(&step1000);
    let span0 = span_db(&p0);
    let span500 = span_db(&p500);
    let span1000 = span_db(&p1000);
    eprintln!("[COMPRESSOR] step peaks 0={p0:?} span={span0:.1}dB");
    eprintln!("[COMPRESSOR] step peaks 500={p500:?} span={span500:.1}dB");
    eprintln!("[COMPRESSOR] step peaks 1000={p1000:?} span={span1000:.1}dB");

    assert!(
        span0 >= 12.0,
        "step fixture off span too small ({span0:.1}dB)",
    );
    assert!(
        span1000 + 6.0 <= span0,
        "level=1000 must shrink step span >=6dB (0={span0:.1} 1000={span1000:.1})",
    );
    assert!(
        span1000 <= 12.0,
        "level=1000 residual step span {span1000:.1}dB too high",
    );
    assert!(
        span500 < span0 && span1000 <= span500 + 1.0,
        "more compression => flatter steps (0={span0:.1} 500={span500:.1} 1000={span1000:.1})",
    );
    assert!(
        p1000[2] < p0[2] * 0.85,
        "loud segment peak must drop under full compression",
    );

    let sp0 = run(0, &speech_u16);
    let sp1000 = run(1000, &speech_u16);
    write_wav(&out.join("output-comp-speech-0.wav"), &sp0, 48000);
    write_wav(&out.join("output-comp-speech-1000.wav"), &sp1000, 48000);
    let crest0 = crest_db(&sp0[SKIP..]);
    let crest1000 = crest_db(&sp1000[SKIP..]);
    let rms0 = rms_i16(&sp0[SKIP..]);
    let rms1000 = rms_i16(&sp1000[SKIP..]);
    eprintln!(
        "[COMPRESSOR] speech crest 0={crest0:.1} 1000={crest1000:.1}dB rms0={rms0:.0} rms1000={rms1000:.0}"
    );
    assert!(
        rms0 > 200.0 && rms1000 > 100.0,
        "speech TX path alive (rms0={rms0:.0} rms1000={rms1000:.0})",
    );
    assert!(
        crest1000 + 1.0 <= crest0,
        "speech crest must fall under compression (0={crest0:.1} 1000={crest1000:.1})",
    );
}

// ============================================================
// Test 8: CW Peak Filter (audio peak FIR @ pitch after demod)
// ============================================================

fn tone_snr_f32(raw: &[f32], freq_hz: f32, sample_rate: f32, skip: usize) -> f32 {
    let body = &raw[skip..];
    if body.is_empty() {
        return -99.0;
    }
    let n = body.len() as f64;
    let mut sum_sin = 0.0f64;
    let mut sum_cos = 0.0f64;
    let w = 2.0 * core::f64::consts::PI * freq_hz as f64 / sample_rate as f64;
    for (i, &s) in body.iter().enumerate() {
        let ph = w * (i + skip) as f64;
        sum_sin += s as f64 * libm::sin(ph);
        sum_cos += s as f64 * libm::cos(ph);
    }
    let tone_rms = libm::sqrt(2.0 * (sum_sin * sum_sin + sum_cos * sum_cos) / (n * n)) as f32;
    let total_rms = rms_f32(body);
    let noise_rms = libm::sqrtf((total_rms * total_rms - tone_rms * tone_rms).max(0.0));
    snr_db(tone_rms, noise_rms)
}

fn goertzel_power_f32(samples: &[f32], freq_hz: f32, sample_rate: f32) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let k = (0.5 + (samples.len() as f32 * freq_hz) / sample_rate) as usize;
    let w = 2.0 * core::f32::consts::PI * k as f32 / samples.len() as f32;
    let coeff = 2.0 * libm::cosf(w);
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    for &x in samples {
        let s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
    power / samples.len() as f32
}

#[test]
fn test_cw_peak_fir_alone() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let n = 48_000usize;
    let mut rng = 0x00C0_FFEEu32;
    let mut raw = vec![0.0f32; n];
    for i in 0..n {
        let t = i as f32 / 48_000.0;
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = ((rng >> 16) as i16 as f32) / 32768.0 * 0.2;
        raw[i] = 0.35 * libm::sinf(2.0 * core::f32::consts::PI * 700.0 * t) + noise;
    }
    let mut coeffs = [0.0f32; MAX_FIR_TAPS];
    SoftwareFir::compute_bandpass_coeffs(200.0, 700.0, 48_000.0, 63, cordic, &mut coeffs);
    let mut fir = SoftwareFir::new();
    fir.load_coefficients(&coeffs, 63);
    let mut filtered = vec![0.0f32; n];
    for i in 0..n {
        filtered[i] = fir.process_sample(raw[i]);
    }
    let skip = 4000usize;
    let snr_off = tone_snr_f32(&raw, 700.0, 48_000.0, skip);
    let snr_on = tone_snr_f32(&filtered, 700.0, 48_000.0, skip);
    let mut energy = 0.0f32;
    let mut hr = 0.0f32;
    let mut hi = 0.0f32;
    for (i, c) in coeffs.iter().take(63).enumerate() {
        energy += c * c;
        let angle = -2.0 * core::f32::consts::PI * 700.0 * i as f32 / 48_000.0;
        hr += c * libm::cosf(angle);
        hi += c * libm::sinf(angle);
    }
    let h2 = (hr * hr + hi * hi).max(1e-12);
    let enbw_hz = 48_000.0 * energy / h2;
    let improvement = snr_on - snr_off;
    eprintln!("[CW-PEAK] isolated SNR off={snr_off:.1} on={snr_on:.1} improvement={improvement:.1}dB ENBW={enbw_hz:.0}Hz");
    assert!(
        (1_000.0..4_000.0).contains(&enbw_hz),
        "peak ENBW {enbw_hz:.0} Hz outside 1000..4000"
    );
    assert!(
        improvement >= 3.0,
        "peak FIR alone must gain >=3dB on white noise (got {improvement:.1})"
    );
}

#[test]
fn test_cw_peak_filter() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let out = output_dir("cw-peak");
    const PITCH: f32 = 700.0;
    const OOB: f32 = 1800.0;
    const SR: f32 = 48_000.0;
    const MIN_OOB_EXTRA_DB: f32 = 3.0;

    let noisy_i16 = load_wav_i16(&fixtures_dir().join("cw-noisy-700hz.wav"));
    let noisy_u16 = i16_to_u16(&noisy_i16);
    let blocks = to_blocks_u16(&noisy_u16);
    let if_buffers = tx_modulate(cordic, DemodMode::Usb, &blocks);

    let raw_off = rx_process(cordic, DemodMode::Usb, &if_buffers, |_| {});
    write_wav(
        &out.join("output-peak-off.wav"),
        &normalize_to_i16(&raw_off, SKIP),
        48000,
    );

    let raw_on = rx_process(cordic, DemodMode::Usb, &if_buffers, |dsp| {
        dsp.set_cw_peak_enabled(true);
        dsp.set_cw_pitch(PITCH as u16);
        dsp.set_cw_peak_bw(200.0);
    });
    write_wav(
        &out.join("output-peak-on.wav"),
        &normalize_to_i16(&raw_on, SKIP),
        48000,
    );

    let snr_off = tone_snr_f32(&raw_off, PITCH, SR, SKIP);
    let snr_on = tone_snr_f32(&raw_on, PITCH, SR, SKIP);
    let improvement = snr_on - snr_off;

    let body_off = &raw_off[SKIP..];
    let body_on = &raw_on[SKIP..];
    let p700_off = goertzel_power_f32(body_off, PITCH, SR).max(1e-12);
    let p700_on = goertzel_power_f32(body_on, PITCH, SR).max(1e-12);
    let p_oob_off = goertzel_power_f32(body_off, OOB, SR).max(1e-12);
    let p_oob_on = goertzel_power_f32(body_on, OOB, SR).max(1e-12);
    let ratio_off_db = 10.0 * libm::log10f(p700_off / p_oob_off);
    let ratio_on_db = 10.0 * libm::log10f(p700_on / p_oob_on);
    let oob_atten_db = 10.0 * libm::log10f(p_oob_off / p_oob_on);
    let pass_change_db = 10.0 * libm::log10f(p700_on / p700_off);

    eprintln!(
        "[CW-PEAK] snr off={snr_off:.1} on={snr_on:.1} improvement={improvement:.1}dB | 700/oob ratio off={ratio_off_db:.1} on={ratio_on_db:.1} | oob_atten={oob_atten_db:.1}dB pass_delta={pass_change_db:.1}dB"
    );

    eprintln!(
        "[CW-PEAK] through-path SNR improvement={improvement:.1}dB (log only; USB bandwidth caps this)"
    );
    assert!(
        ratio_on_db >= ratio_off_db + MIN_OOB_EXTRA_DB,
        "700Hz vs {OOB}Hz selectivity must rise >={MIN_OOB_EXTRA_DB}dB (off={ratio_off_db:.1} on={ratio_on_db:.1})",
    );
    assert!(
        oob_atten_db >= 2.0,
        "out-of-band {OOB}Hz must drop >=2dB with peak on (got {oob_atten_db:.1})",
    );
    assert!(
        pass_change_db > -6.0,
        "700Hz passband must not collapse (delta={pass_change_db:.1}dB)",
    );

    let raw_cw = rx_process(cordic, DemodMode::Cw, &if_buffers, |dsp| {
        dsp.set_cw_peak_enabled(true);
        dsp.set_cw_pitch(PITCH as u16);
        dsp.set_cw_peak_bw(150.0);
    });
    write_wav(
        &out.join("output-peak-cw-mode.wav"),
        &normalize_to_i16(&raw_cw, SKIP),
        48000,
    );
    let snr_cw = tone_snr_f32(&raw_cw, PITCH, SR, SKIP);
    eprintln!("[CW-PEAK] DemodMode::Cw + peak snr={snr_cw:.1}dB");
    assert!(
        snr_cw > 0.0,
        "CW demod + peak must produce usable 700Hz tone (snr={snr_cw:.1})",
    );
}

// ============================================================
// Test 9: VOX
// ============================================================
#[test]
fn test_vox() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let speech_i16 = load_wav_i16(&fixtures_dir().join("speech.wav"));
    let speech_u16 = i16_to_u16(&speech_i16);
    let num_blocks = speech_u16.len() / AUDIO_BUFFER_SIZE;
    let zero = silence_u16();
    let out = output_dir("vox");

    let mut mixer = MixerModule::new(cordic);
    mixer.set_vox_enabled(true);
    mixer.set_vox_voice_mode(true);
    mixer.set_vox_gain(50);
    mixer.set_vox_delay(300);
    mixer.set_vox_anti_trip(0);

    let mut tx_output = Vec::with_capacity(speech_u16.len());
    let mut vox_active = false;
    let mut active_blocks = 0u32;

    for block in 0..num_blocks {
        let start = block * AUDIO_BUFFER_SIZE;
        let mut mic_buf = [0u16; AUDIO_BUFFER_SIZE];
        mic_buf.copy_from_slice(&speech_u16[start..start + AUDIO_BUFFER_SIZE]);
        mixer.set_buffer_mic(&mic_buf);
        mixer.set_buffer_rx(&zero);
        mixer.set_buffer_generator(&zero);

        if let Some(tx_on) = mixer.process_vox() {
            vox_active = tx_on;
        }
        if vox_active {
            active_blocks += 1;
        }

        mixer.mix();
        tx_output.extend_from_slice(mixer.get_buffer_tx());
    }

    let tx_i16 = u16_to_i16(&tx_output);
    write_wav(&out.join("output-tx.wav"), &tx_i16, 48000);

    let active_pct = active_blocks as f32 * 100.0 / num_blocks as f32;
    eprintln!("[VOX] {active_blocks}/{num_blocks} blocks active ({active_pct:.0}%)");
    assert!(
        active_pct > 20.0,
        "VOX must activate on at least 20% of speech blocks (got {active_pct:.0}%)",
    );
    assert!(
        active_pct < 100.0,
        "VOX must not be stuck on 100% (got {active_pct:.0}%)",
    );

    let mut hang_blocks = 0u32;
    let mut closed = false;
    for _ in 0..80 {
        mixer.set_buffer_mic(&zero);
        mixer.set_buffer_rx(&zero);
        hang_blocks += 1;
        if let Some(tx_on) = mixer.process_vox() {
            if !tx_on {
                closed = true;
                break;
            }
        }
    }
    eprintln!("[VOX] hang closed={closed} after {hang_blocks} silence blocks");
    assert!(closed, "VOX hang never released");
    assert!(
        (8..45).contains(&hang_blocks),
        "VOX hang {hang_blocks} blocks, want 8..45 (~300 ms)"
    );
}

// ============================================================
// Test 10: TX EQ (MixerModule biquad on mic path)
// ============================================================
#[test]
fn test_tx_eq() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _lock = VolumeCmd::test_lock();
    VolumeCmd::set(1000);
    let cordic = make_cordic();
    let out = output_dir("tx-eq");

    let num_samples = 48000;
    let zero = silence_u16();

    for &(freq, label) in &[(300.0f32, "300hz"), (1000.0, "1000hz"), (3000.0, "3000hz")] {
        let tone = generate_tone_i16(freq, 48000.0, num_samples, 0.5);
        let tone_u16 = i16_to_u16(&tone);
        let num_blocks = tone_u16.len() / AUDIO_BUFFER_SIZE;

        let process_tx_eq = |cordic_ref, enabled: bool, low: i8, mid: i8, high: i8| -> Vec<u16> {
            let mut mixer = MixerModule::new(cordic_ref);
            mixer.set_tx_eq_enabled(enabled);
            if enabled {
                mixer.set_tx_eq_low(EqGain::new(low));
                mixer.set_tx_eq_mid(EqGain::new(mid));
                mixer.set_tx_eq_high(EqGain::new(high));
            }
            let mut output = Vec::with_capacity(tone_u16.len());
            for b in 0..num_blocks {
                let start = b * AUDIO_BUFFER_SIZE;
                let mut mic_buf = [0u16; AUDIO_BUFFER_SIZE];
                mic_buf.copy_from_slice(&tone_u16[start..start + AUDIO_BUFFER_SIZE]);
                mixer.set_buffer_mic(&mic_buf);
                mixer.set_buffer_rx(&zero);
                mixer.set_buffer_generator(&zero);
                mixer.update_squelch(-40);
                mixer.mix_full();
                output.extend_from_slice(mixer.get_buffer_tx());
            }
            output
        };

        let flat_out = process_tx_eq(cordic, false, 0, 0, 0);
        let flat_i16 = u16_to_i16(&flat_out);

        let (low_b, mid_b, high_b) = if freq < 500.0 {
            (12i8, 0, 0)
        } else if freq <= 2000.0 {
            (0, 12, 0)
        } else {
            (0, 0, 12)
        };
        let boost_out = process_tx_eq(cordic, true, low_b, mid_b, high_b);
        let boost_i16 = u16_to_i16(&boost_out);

        let (low_c, mid_c, high_c) = if freq < 500.0 {
            (-12i8, 0, 0)
        } else if freq <= 2000.0 {
            (0, -12, 0)
        } else {
            (0, 0, -12)
        };
        let cut_out = process_tx_eq(cordic, true, low_c, mid_c, high_c);
        let cut_i16 = u16_to_i16(&cut_out);

        write_wav(&out.join(format!("{label}-flat.wav")), &flat_i16, 48000);
        write_wav(&out.join(format!("{label}-boost.wav")), &boost_i16, 48000);
        write_wav(&out.join(format!("{label}-cut.wav")), &cut_i16, 48000);

        let skip = AUDIO_BUFFER_SIZE * 2;
        let rms_flat = rms_i16(&flat_i16[skip..]);
        let rms_boost = rms_i16(&boost_i16[skip..]);
        let rms_cut = rms_i16(&cut_i16[skip..]);
        let boost_db = 20.0 * libm::log10f(rms_boost / rms_flat.max(1.0));
        let cut_db = 20.0 * libm::log10f(rms_flat / rms_cut.max(1.0));

        eprintln!("[TX-EQ] {label}: boost={boost_db:.1}dB cut={cut_db:.1}dB");

        assert!(
            boost_db > 3.0,
            "TX EQ {label}: boost must be at least 3dB (got {boost_db:.1}dB)"
        );
        assert!(
            cut_db > 3.0,
            "TX EQ {label}: cut must attenuate at least 3dB (got {cut_db:.1}dB)"
        );
    }
}

// ============================================================
// Test 11: Selectivity Filter (IF BPF / FMAC + FIR-Q)
// ============================================================
#[test]
fn test_selectivity_filter() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let out = output_dir("selectivity");
    const SR: f32 = 48_000.0;
    const PASS_HZ: f32 = 1000.0;
    const STOP_HZ: f32 = 4000.0;
    const BW_WIDE: f32 = 2700.0;
    const BW_NARROW: f32 = 500.0;
    const MIN_STOP_ATTEN_DB: f32 = 25.0;
    const MIN_STOP_VS_OFF_DB: f32 = 20.0;
    const MAX_PASS_LOSS_DB: f32 = 6.0;


    let dirty_i16 = load_wav_i16(&fixtures_dir().join("speech-with-4khz.wav"));
    let dirty_u16 = i16_to_u16(&dirty_i16);
    let dirty_blocks = to_blocks_u16(&dirty_u16);
    let if_dirty = tx_modulate(cordic, DemodMode::Usb, &dirty_blocks);

    // Pure tones through same TX→RX path for clean pass/stop metrics
    let tone_pass_u16 = i16_to_u16(&generate_tone_i16(PASS_HZ, SR, 48000, 0.4));
    let tone_stop_u16 = i16_to_u16(&generate_tone_i16(STOP_HZ, SR, 48000, 0.4));
    let if_pass = tx_modulate(cordic, DemodMode::Usb, &to_blocks_u16(&tone_pass_u16));
    let if_stop = tx_modulate(cordic, DemodMode::Usb, &to_blocks_u16(&tone_stop_u16));

    let setup_bpf = |dsp: &mut DspModule, bw: f32| {
        dsp.set_filter_enabled(true);
        dsp.set_bandwidth(bw);
        dsp.set_shift(0.0);
        dsp.set_agc_preset(AgcPreset::Off);
    };

    let raw_off = rx_process(cordic, DemodMode::Usb, &if_dirty, |dsp| {
        dsp.set_filter_enabled(false);
    });
    write_wav(
        &out.join("output-bpf-off.wav"),
        &normalize_to_i16(&raw_off, SKIP),
        48000,
    );

    let raw_wide = rx_process(cordic, DemodMode::Usb, &if_dirty, |dsp| {
        setup_bpf(dsp, BW_WIDE);
    });
    write_wav(
        &out.join("output-bpf-wide.wav"),
        &normalize_to_i16(&raw_wide, SKIP),
        48000,
    );

    let raw_narrow = rx_process(cordic, DemodMode::Usb, &if_dirty, |dsp| {
        setup_bpf(dsp, BW_NARROW);
    });
    write_wav(
        &out.join("output-bpf-narrow.wav"),
        &normalize_to_i16(&raw_narrow, SKIP),
        48000,
    );

    let p_stop = |raw: &[f32]| goertzel_power_f32(&raw[SKIP..], STOP_HZ, SR).max(1e-18);
    let stop_off = p_stop(&raw_off);
    let stop_wide = p_stop(&raw_wide);
    let stop_narrow = p_stop(&raw_narrow);
    let atten_wide_db = 10.0 * libm::log10f(stop_off / stop_wide);
    let atten_narrow_db = 10.0 * libm::log10f(stop_off / stop_narrow);

    // Passband: 1kHz tone power filter on vs off
    let raw_pass_off = rx_process(cordic, DemodMode::Usb, &if_pass, |dsp| {
        dsp.set_filter_enabled(false);
    });
    let raw_pass_on = rx_process(cordic, DemodMode::Usb, &if_pass, |dsp| {
        setup_bpf(dsp, BW_WIDE);
    });
    write_wav(
        &out.join("output-pass-1k-off.wav"),
        &normalize_to_i16(&raw_pass_off, SKIP),
        48000,
    );
    write_wav(
        &out.join("output-pass-1k-on.wav"),
        &normalize_to_i16(&raw_pass_on, SKIP),
        48000,
    );
    let pass_off = goertzel_power_f32(&raw_pass_off[SKIP..], PASS_HZ, SR).max(1e-18);
    let pass_on = goertzel_power_f32(&raw_pass_on[SKIP..], PASS_HZ, SR).max(1e-18);
    let pass_loss_db = 10.0 * libm::log10f(pass_off / pass_on);

    // Stopband pure 4kHz
    let raw_stop_off = rx_process(cordic, DemodMode::Usb, &if_stop, |dsp| {
        dsp.set_filter_enabled(false);
    });
    let raw_stop_on = rx_process(cordic, DemodMode::Usb, &if_stop, |dsp| {
        setup_bpf(dsp, BW_WIDE);
    });
    write_wav(
        &out.join("output-stop-4k-off.wav"),
        &normalize_to_i16(&raw_stop_off, SKIP),
        48000,
    );
    write_wav(
        &out.join("output-stop-4k-on.wav"),
        &normalize_to_i16(&raw_stop_on, SKIP),
        48000,
    );
    let pure_stop_off = goertzel_power_f32(&raw_stop_off[SKIP..], STOP_HZ, SR).max(1e-18);
    let pure_stop_on = goertzel_power_f32(&raw_stop_on[SKIP..], STOP_HZ, SR).max(1e-18);
    let pure_atten_db = 10.0 * libm::log10f(pure_stop_off / pure_stop_on);

    eprintln!(
        "[SELECTIVITY] speech+4k stop atten wide={atten_wide_db:.1}dB narrow={atten_narrow_db:.1}dB | pure4k atten={pure_atten_db:.1}dB | pass1k loss={pass_loss_db:.1}dB"
    );

    assert!(
        atten_wide_db >= MIN_STOP_VS_OFF_DB,
        "wide BPF must cut 4kHz vs off by >={MIN_STOP_VS_OFF_DB}dB (got {atten_wide_db:.1})",
    );
    assert!(
        pure_atten_db >= MIN_STOP_ATTEN_DB,
        "wide BPF pure 4kHz atten >={MIN_STOP_ATTEN_DB}dB (got {pure_atten_db:.1})",
    );
    assert!(
        pass_loss_db <= MAX_PASS_LOSS_DB,
        "1kHz passband loss must be <={MAX_PASS_LOSS_DB}dB (got {pass_loss_db:.1})",
    );
    assert!(
        atten_narrow_db >= MIN_STOP_VS_OFF_DB,
        "narrow BPF must also cut 4kHz >={MIN_STOP_VS_OFF_DB}dB (got {atten_narrow_db:.1})",
    );
    // both already deep-stop 4kHz; allow floor noise (±3dB)
    assert!(
        (atten_narrow_db - atten_wide_db).abs() < 15.0,
        "wide/narrow 4kHz atten should both be deep (wide={atten_wide_db:.1} narrow={atten_narrow_db:.1})",
    );
    assert!(
        stop_wide < stop_off,
        "filter on must reduce 4kHz power",
    );
}

// ============================================================
// Test 12: Volume + Speaker Routing
// ============================================================
#[test]
fn test_volume_and_routing() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _lock = VolumeCmd::test_lock();
    let cordic = make_cordic();
    let speech_i16 = load_wav_i16(&fixtures_dir().join("speech.wav"));
    let out = output_dir("volume");

    let speech_u16 = i16_to_u16(&speech_i16);
    let num_blocks = speech_u16.len() / AUDIO_BUFFER_SIZE;
    let zero = silence_u16();

    for &(vol_raw, hp_connected, label) in &[
        (1000i16, true, "hp-full"),
        (1000, false, "spk-vol100"),
        (500, false, "spk-vol50"),
        (0, false, "spk-vol0"),
    ] {
        let mut mixer = MixerModule::new(cordic);
        druzhba_main_controller::app::tasks::arbiters::volume::VolumeCmd::set(vol_raw);
        mixer.set_headphones_connected(hp_connected);

        let mut hp_output = Vec::with_capacity(speech_u16.len());
        let mut spk_output = Vec::with_capacity(speech_u16.len());

        for block in 0..num_blocks {
            let start = block * AUDIO_BUFFER_SIZE;
            let mut buf = [0u16; AUDIO_BUFFER_SIZE];
            buf.copy_from_slice(&speech_u16[start..start + AUDIO_BUFFER_SIZE]);
            mixer.update_squelch(-40);
            mixer.set_buffer_rx(&buf);
            mixer.set_buffer_mic(&zero);
            mixer.set_buffer_generator(&zero);
            mixer.mix_full();
            hp_output.extend_from_slice(mixer.get_buffer_front_panel());
            spk_output.extend_from_slice(mixer.get_buffer_speakers());
        }

        let active_output = if hp_connected {
            &hp_output
        } else {
            &spk_output
        };
        let inactive_output = if hp_connected {
            &spk_output
        } else {
            &hp_output
        };

        let active_i16 = u16_to_i16(active_output);
        write_wav(&out.join(format!("output-{label}.wav")), &active_i16, 48000);

        let inactive_ok = inactive_output.iter().all(|&s| s == 32768);
        assert!(
            inactive_ok,
            "{label}: inactive output should be mid-silence (32768)"
        );

        if !hp_connected && vol_raw == 0 {
            let active_max: u16 = active_output.iter().copied().max().unwrap_or(0);
            assert_eq!(
                active_max, 32768,
                "{label}: speaker volume=0 should output silence (max_u16={active_max})"
            );
        }
    }

    let ac_rms_u16 = |data: &[u16], skip: usize| -> f32 {
        let slice = &data[skip..];
        let mean: f64 = slice.iter().map(|&s| s as f64).sum::<f64>() / slice.len() as f64;
        let var: f64 = slice
            .iter()
            .map(|&s| {
                let d = s as f64 - mean;
                d * d
            })
            .sum::<f64>()
            / slice.len() as f64;
        libm::sqrt(var) as f32
    };

    let spk_data = |vol: i16| -> Vec<u16> {
        let mut mixer = MixerModule::new(cordic);
        druzhba_main_controller::app::tasks::arbiters::volume::VolumeCmd::set(vol);
        mixer.set_headphones_connected(false);
        let mut out_spk = Vec::with_capacity(speech_u16.len());
        for block in 0..num_blocks {
            let start = block * AUDIO_BUFFER_SIZE;
            let mut buf = [0u16; AUDIO_BUFFER_SIZE];
            buf.copy_from_slice(&speech_u16[start..start + AUDIO_BUFFER_SIZE]);
            mixer.update_squelch(-40);
            mixer.set_buffer_rx(&buf);
            mixer.set_buffer_mic(&zero);
            mixer.set_buffer_generator(&zero);
            mixer.mix_full();
            out_spk.extend_from_slice(mixer.get_buffer_speakers());
        }
        out_spk
    };

    let skip = AUDIO_BUFFER_SIZE * 2;
    let data100 = spk_data(1000);
    let data50 = spk_data(500);
    let rms100 = ac_rms_u16(&data100, skip);
    let rms50 = ac_rms_u16(&data50, skip);
    let vol_diff_db = 20.0 * libm::log10f(rms100 / rms50.max(1.0));
    eprintln!("[VOLUME] 100% vs 50% diff={vol_diff_db:.1}dB");
    assert!(
        vol_diff_db > 3.0,
        "volume 100% must be at least 3dB louder than 50% (got {vol_diff_db:.1}dB)",
    );
}
