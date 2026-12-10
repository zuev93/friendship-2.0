static DSP_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

use std::cell::RefCell;
use std::path::PathBuf;

use embassy_sync::blocking_mutex::Mutex;

use druzhba_main_controller::consts::{ADC_BUFFER_SIZE, ADC_SAMPLE_RATE, AUDIO_BUFFER_SIZE};
use druzhba_main_controller::cordic_math::{CordicMath, CordicMutex};
use druzhba_main_controller::dsp::fir::SoftwareFir;
use druzhba_main_controller::dsp::types::{
    AgcPreset, DemodMode, FM_PREEMPH_A, FM_PREEMPH_G1K, DSP_BLOCK_SIZE,
};
use druzhba_main_controller::app::dsp_module::DspModule;
use druzhba_main_controller::tone_module::ToneModule;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("test-fixtures")
}

fn output_dir(subdir: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("test-output")
        .join(subdir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_cordic() -> &'static CordicMutex {
    let m: &'static CordicMutex = Box::leak(Box::new(Mutex::new(RefCell::new(CordicMath::new()))));
    m
}

fn load_wav_u16(path: &std::path::Path) -> Vec<u16> {
    let mut reader = hound::WavReader::open(path).unwrap();
    reader
        .samples::<i16>()
        .map(|s| (s.unwrap() as i32 + 32768) as u16)
        .collect()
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

fn to_blocks(samples: &[u16]) -> Vec<[u16; AUDIO_BUFFER_SIZE]> {
    let num_blocks = samples.len() / AUDIO_BUFFER_SIZE;
    let mut blocks = Vec::with_capacity(num_blocks);
    for block in 0..num_blocks {
        let start = block * AUDIO_BUFFER_SIZE;
        let mut buf = [0u16; AUDIO_BUFFER_SIZE];
        buf.copy_from_slice(&samples[start..start + AUDIO_BUFFER_SIZE]);
        blocks.push(buf);
    }
    blocks
}

fn mode_name(mode: DemodMode) -> &'static str {
    match mode {
        DemodMode::Usb => "usb",
        DemodMode::Lsb => "lsb",
        DemodMode::Cw => "cw",
        DemodMode::Am => "am",
        DemodMode::Fm => "fm",
        DemodMode::Sam => "sam",
    }
}

struct Loopback {
    if_f32: Vec<f32>,
    audio_f32: Vec<f32>,
    if_i16: Vec<i16>,
    audio_i16: Vec<i16>,
}

fn tx_then_rx(
    cordic: &'static CordicMutex,
    mode: DemodMode,
    audio_blocks: &[[u16; AUDIO_BUFFER_SIZE]],
    cw_key_down: bool,
) -> Loopback {
    tx_then_rx_agc(cordic, mode, audio_blocks, cw_key_down, AgcPreset::Off)
}

fn tx_then_rx_agc(
    cordic: &'static CordicMutex,
    mode: DemodMode,
    audio_blocks: &[[u16; AUDIO_BUFFER_SIZE]],
    cw_key_down: bool,
    agc: AgcPreset,
) -> Loopback {
    let mut dsp_tx = DspModule::new(cordic, ());
    dsp_tx.set_demod_mode(mode);
    dsp_tx.set_filter_enabled(true);
    dsp_tx.set_compressor_enabled(false);
    if cw_key_down {
        dsp_tx.set_cw_key(true);
    }

    let mut tx_if_buffers: Vec<[u32; ADC_BUFFER_SIZE]> = Vec::with_capacity(audio_blocks.len());

    for audio_block in audio_blocks {
        let mut dac_out = [0u32; ADC_BUFFER_SIZE];
        dsp_tx.process_tx(audio_block, &mut dac_out);
        tx_if_buffers.push(dac_out);
    }

    let if_f32: Vec<f32> = tx_if_buffers
        .iter()
        .flat_map(|buf| {
            buf.iter().step_by(2).map(|&s| {
                let signed_24 = ((s << 8) as i32) >> 8;
                signed_24 as f32
            })
        })
        .collect();
    let if_samples: Vec<i16> = if_f32.iter().map(|&s| (s / 256.0) as i16).collect();

    let mut dsp_rx = DspModule::new(cordic, ());
    dsp_rx.set_demod_mode(mode);
    dsp_rx.set_filter_enabled(true);
    dsp_rx.set_agc_preset(agc);

    let mut raw_samples: Vec<f32> = Vec::with_capacity(audio_blocks.len() * DSP_BLOCK_SIZE);
    for if_buf in &tx_if_buffers {
        let block = dsp_rx.process_rx_raw(if_buf);
        raw_samples.extend_from_slice(block);
    }

    let skip_samples = AUDIO_BUFFER_SIZE * 4;
    let global_peak = raw_samples[skip_samples..]
        .iter()
        .fold(0.0f32, |mx, &s| mx.max(s.abs()));
    let scale = if global_peak > 1e-6 {
        1.0 / global_peak
    } else {
        1.0
    };

    let output_samples: Vec<i16> = raw_samples
        .iter()
        .map(|&s| {
            let normalized = s * scale;
            (normalized * 32767.0).clamp(-32768.0, 32767.0) as i16
        })
        .collect();

    Loopback {
        if_f32,
        audio_f32: raw_samples,
        if_i16: if_samples,
        audio_i16: output_samples,
    }
}

const VOICE_MODES: &[DemodMode] = &[
    DemodMode::Usb,
    DemodMode::Lsb,
    DemodMode::Am,
    DemodMode::Fm,
    DemodMode::Sam,
];

fn find_lag(a: &[f32], b: &[f32], max_lag: usize) -> (i32, f32) {
    let mut best_corr: f32 = -2.0;
    let mut best_lag: i32 = 0;
    let n = a.len().min(b.len());
    for lag in -(max_lag as i32)..=(max_lag as i32) {
        let mut sum = 0.0f32;
        let mut count = 0u32;
        for i in 0..n {
            let j = i as i32 + lag;
            if j >= 0 && (j as usize) < n {
                sum += a[i] * b[j as usize];
                count += 1;
            }
        }
        if count > 0 {
            let corr = sum / count as f32;
            if corr > best_corr {
                best_corr = corr;
                best_lag = lag;
            }
        }
    }
    (best_lag, best_corr)
}

fn rms_error_at_lag(a: &[f32], b: &[f32], lag: i32) -> f32 {
    let n = a.len().min(b.len());
    let mut sum_sq = 0.0f32;
    let mut count = 0u32;
    for i in 0..n {
        let j = i as i32 + lag;
        if j >= 0 && (j as usize) < n {
            let diff = a[i] - b[j as usize];
            sum_sq += diff * diff;
            count += 1;
        }
    }
    libm::sqrtf(sum_sq / count as f32)
}

fn normalize(samples: &[f32]) -> Vec<f32> {
    let peak = samples.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
    if peak < 1.0 {
        return samples.to_vec();
    }
    samples.iter().map(|x| x / peak).collect()
}

fn run_voice_loopback(
    cordic: &'static CordicMutex,
    prefix: &str,
    mode: DemodMode,
    audio_blocks: &[[u16; AUDIO_BUFFER_SIZE]],
) -> Loopback {
    let loopback = tx_then_rx(cordic, mode, audio_blocks, false);
    let name = mode_name(mode);
    let out = output_dir("loopback");
    write_wav(
        &out.join(format!("{prefix}-tx-{name}.wav")),
        &loopback.if_i16,
        ADC_SAMPLE_RATE,
    );
    write_wav(
        &out.join(format!("{prefix}-rx-{name}.wav")),
        &loopback.audio_i16,
        48000,
    );
    loopback
}

fn goertzel_power(samples: &[f32], freq_hz: f32, sample_rate: f32) -> f32 {
    let n = samples.len();
    if n == 0 {
        return 0.0;
    }
    let k = (freq_hz * n as f32 / sample_rate).round();
    let w = 2.0 * core::f32::consts::PI * k / n as f32;
    let coeff = 2.0 * libm::cosf(w);
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    for &x in samples {
        let s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    s1 * s1 + s2 * s2 - coeff * s1 * s2
}

fn thd_dbc(samples: &[f32], freq_hz: f32, sample_rate: f32) -> f32 {
    let fund = goertzel_power(samples, freq_hz, sample_rate).max(1e-20);
    let mut harm = 0.0f32;
    for k in 2..8 {
        harm += goertzel_power(samples, freq_hz * k as f32, sample_rate);
    }
    10.0 * libm::log10f(harm / fund)
}

fn sideband_reject_db(if_samples: &[f32], sample_rate: f32, usb: bool) -> f32 {
    let skip = sample_rate as usize / 5;
    let end = (skip + sample_rate as usize).min(if_samples.len());
    let slice = if end > skip {
        &if_samples[skip..end]
    } else {
        if_samples
    };
    let mut upper = 0.0f64;
    let mut lower = 0.0f64;
    let mut f = 300.0f32;
    while f <= 2700.0 {
        upper += goertzel_power(slice, 50_000.0 + f, sample_rate) as f64;
        lower += goertzel_power(slice, 50_000.0 - f, sample_rate) as f64;
        f += 100.0;
    }
    let (wanted, image) = if usb { (upper, lower) } else { (lower, upper) };
    10.0 * libm::log10f((wanted / image.max(1e-30)) as f32)
}

#[test]
fn test_dsp_loopback_tone_1khz() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let input = load_wav_u16(&fixtures_dir().join("tone-1khz.wav"));
    let blocks = to_blocks(&input);

    for &mode in VOICE_MODES {
        run_voice_loopback(cordic, "tone-1khz", mode, &blocks);
    }
}

#[test]
fn test_dsp_loopback_tone_generator() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();

    let mut tone_gen = ToneModule::new(cordic);
    tone_gen.set_tone_active(true);

    let num_blocks = 188;
    let mut blocks: Vec<[u16; AUDIO_BUFFER_SIZE]> = Vec::with_capacity(num_blocks);
    for _ in 0..num_blocks {
        blocks.push(tone_gen.next_buffer());
    }

    let input_i16: Vec<i16> = blocks
        .iter()
        .flat_map(|buf| buf.iter().map(|&s| (s as i32 - 32768) as i16))
        .collect();

    let out = output_dir("loopback");
    write_wav(&out.join("tone-generator-input.wav"), &input_i16, 48000);

    for &mode in VOICE_MODES {
        run_voice_loopback(cordic, "tone-generator", mode, &blocks);
    }
}

#[test]
fn test_dsp_loopback_speech() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let input = load_wav_u16(&fixtures_dir().join("speech.wav"));
    let blocks = to_blocks(&input);

    for &mode in VOICE_MODES {
        run_voice_loopback(cordic, "speech", mode, &blocks);
    }
}

#[test]
fn test_dsp_loopback_idempotent() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let input = load_wav_u16(&fixtures_dir().join("speech.wav"));
    let skip = AUDIO_BUFFER_SIZE * 4;

    for &mode in VOICE_MODES {
        let name = mode_name(mode);
        let mut blocks = to_blocks(&input);
        let mut prev_samples: Option<Vec<i16>> = None;

        let out = output_dir("idempotent");

        for pass in 1..=10 {
            let rx = tx_then_rx(cordic, mode, &blocks, false).audio_i16;

            if pass == 1 || pass == 10 {
                write_wav(&out.join(format!("{name}-pass{pass:02}.wav")), &rx, 48000);
            }

            if let Some(ref prev) = prev_samples {
                let prev_f: Vec<f32> = prev[skip..].iter().map(|&s| s as f32).collect();
                let curr_f: Vec<f32> = rx[skip..].iter().map(|&s| s as f32).collect();
                let prev_n = normalize(&prev_f);
                let curr_n = normalize(&curr_f);
                let (lag, _) = find_lag(&prev_n, &curr_n, 2048);
                let rms = rms_error_at_lag(&prev_n, &curr_n, lag);
                eprintln!(
                    "{name} pass {prev}→{pass}: rms={rms:.4} lag={lag}",
                    prev = pass - 1
                );

                assert!(
                    rms < 0.12,
                    "{name}: excessive degradation at pass {prev}→{pass} (rms={rms:.4}, max=0.12)",
                    prev = pass - 1
                );
            }

            let rx_u16: Vec<u16> = rx.iter().map(|&s| (s as i32 + 32768) as u16).collect();
            blocks = to_blocks(&rx_u16);
            prev_samples = Some(rx);
        }
    }
}

#[test]
fn test_dsp_loopback_cw() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();

    let silence = [32768u16; AUDIO_BUFFER_SIZE];
    let num_blocks = 188;
    let blocks: Vec<[u16; AUDIO_BUFFER_SIZE]> = vec![silence; num_blocks];

    let loopback = tx_then_rx(cordic, DemodMode::Cw, &blocks, true);
    let if_samples = &loopback.if_i16;
    let rx_samples = &loopback.audio_i16;

    let out = output_dir("loopback-cw");

    write_wav(&out.join("cw-tx.wav"), &if_samples, ADC_SAMPLE_RATE);
    write_wav(&out.join("cw-rx.wav"), &rx_samples, 48000);

    let mut env = Vec::with_capacity(loopback.if_f32.len() / 8);
    for chunk in loopback.if_f32.chunks(8) {
        let peak = chunk.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        env.push(peak);
    }
    let steady = env[env.len() / 2..].iter().copied().fold(0.0f32, f32::max);
    let lo = steady * 0.1;
    let hi = steady * 0.9;
    let mut t10 = None;
    let mut t90 = None;
    for (i, &e) in env.iter().enumerate() {
        if t10.is_none() && e >= lo {
            t10 = Some(i);
        }
        if t10.is_some() && t90.is_none() && e >= hi {
            t90 = Some(i);
            break;
        }
    }
    let dt_ms = (t90.unwrap_or(0) - t10.unwrap_or(0)) as f32 * 8.0 / ADC_SAMPLE_RATE as f32 * 1000.0;
    eprintln!("cw rise {dt_ms:.2} ms steady={steady:.0}");
    assert!(
        (3.0..5.5).contains(&dt_ms),
        "CW keying rise must be 3-5 ms (got {dt_ms:.2})"
    );
}

fn tone_blocks(freq_hz: f32, seconds: f32, amplitude: f32) -> Vec<[u16; AUDIO_BUFFER_SIZE]> {
    let n = (48000.0 * seconds) as usize;
    let mut samples = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / 48000.0;
        let v = amplitude * libm::sinf(2.0 * core::f32::consts::PI * freq_hz * t);
        samples.push((v * 32767.0).clamp(-32767.0, 32767.0) as i16);
    }
    let u16s: Vec<u16> = samples.iter().map(|&s| (s as i32 + 32768) as u16).collect();
    to_blocks(&u16s)
}

#[test]
fn test_tone_thd_and_freq() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let blocks = tone_blocks(1000.0, 1.0, 0.8);
    let skip = AUDIO_BUFFER_SIZE * 4;
    for &mode in &[DemodMode::Usb, DemodMode::Lsb, DemodMode::Am] {
        let lb = tx_then_rx(cordic, mode, &blocks, false);
        let audio = &lb.audio_f32[skip..];
        let thd = thd_dbc(audio, 1000.0, 48000.0);
        let p1k = goertzel_power(audio, 1000.0, 48000.0);
        let p990 = goertzel_power(audio, 990.0, 48000.0);
        let p1010 = goertzel_power(audio, 1010.0, 48000.0);
        eprintln!(
            "{} tone thd={thd:.1} dBc p1k={p1k:.3e}",
            mode_name(mode)
        );
        assert!(
            thd < -60.0,
            "{} THD {thd:.1} dBc, want < -60",
            mode_name(mode)
        );
        assert!(
            p1k > p990 * 10.0 && p1k > p1010 * 10.0,
            "{} tone not at 1 kHz",
            mode_name(mode)
        );
    }
}

#[test]
fn test_ssb_if_sideband_reject() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let speech = load_wav_u16(&fixtures_dir().join("speech.wav"));
    let blocks = to_blocks(&speech);
    for &mode in &[DemodMode::Usb, DemodMode::Lsb] {
        let lb = tx_then_rx(cordic, mode, &blocks, false);
        let reject = sideband_reject_db(&lb.if_f32, ADC_SAMPLE_RATE as f32, mode == DemodMode::Usb);
        eprintln!("{} speech image reject={reject:.1} dB", mode_name(mode));
        assert!(
            reject >= 45.0,
            "{} speech opposite sideband {reject:.1} dB, want >= 45",
            mode_name(mode)
        );
    }
    let tone = tone_blocks(1000.0, 1.0, 0.8);
    let lb = tx_then_rx(cordic, DemodMode::Usb, &tone, false);
    let reject = sideband_reject_db(&lb.if_f32, ADC_SAMPLE_RATE as f32, true);
    eprintln!("usb tone image reject={reject:.1} dB");
    assert!(
        reject >= 45.0,
        "usb 1 kHz opposite sideband {reject:.1} dB, want >= 45"
    );
}

#[test]
fn test_ssb_passband_flatness() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let skip = AUDIO_BUFFER_SIZE * 4;
    let p1500 = {
        let lb = tx_then_rx(cordic, DemodMode::Usb, &tone_blocks(1500.0, 1.0, 0.5), false);
        goertzel_power(&lb.audio_f32[skip..], 1500.0, 48000.0)
    };
    for &f in &[300.0f32, 600.0, 1000.0, 2400.0, 2700.0] {
        let p = {
            let lb = tx_then_rx(cordic, DemodMode::Usb, &tone_blocks(f, 1.0, 0.5), false);
            goertzel_power(&lb.audio_f32[skip..], f, 48000.0)
        };
        let delta = 10.0 * libm::log10f(p / p1500.max(1e-20));
        eprintln!("ssb shelf {f:.0} vs 1500: {delta:.2} dB");
        assert!(
            delta.abs() < 2.0,
            "SSB {f:.0} Hz vs 1500 Hz delta {delta:.2} dB, want < 2"
        );
    }
}

#[test]
fn test_fm_carson_and_thd() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use druzhba_main_controller::dsp::types::{FM_AUDIO_HZ, FM_DEVIATION_HZ, FilterPreset};
    let need = 2.0 * (FM_DEVIATION_HZ + FM_AUDIO_HZ);
    let bw = FilterPreset::FM_NARROW.bw_hz;
    eprintln!("fm filter {bw:.0} Hz, Carson {need:.0} Hz");
    assert!(
        bw >= need,
        "FM IF {bw:.0} Hz narrower than Carson {need:.0} Hz"
    );
    let cordic = make_cordic();
    let lb = tx_then_rx(
        cordic,
        DemodMode::Fm,
        &tone_blocks(1000.0, 1.0, 0.8),
        false,
    );
    let skip = AUDIO_BUFFER_SIZE * 4;
    let thd = thd_dbc(&lb.audio_f32[skip..], 1000.0, 48000.0);
    eprintln!("fm 1 kHz THD={thd:.1} dBc");
    assert!(thd < -40.0, "FM tone THD {thd:.1} dBc, want < -40");
}

fn bandpass_speech(samples: &[f32], cordic: &'static CordicMutex) -> Vec<f32> {
    let mut coeffs = [0.0f32; 255];
    SoftwareFir::compute_bandpass_coeffs(2400.0, 1500.0, 48000.0, 255, cordic, &mut coeffs);
    let mut fir = SoftwareFir::new();
    fir.load_coefficients(&coeffs, 255);
    samples.iter().map(|&s| fir.process_sample(s)).collect()
}

fn slice_at_lag(a: &[f32], b: &[f32], lag: i32) -> (Vec<f32>, Vec<f32>) {
    let n = a.len().min(b.len());
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for i in 0..n {
        let j = i as i32 + lag;
        if j >= 0 && (j as usize) < b.len() && i < a.len() {
            xs.push(a[i]);
            ys.push(b[j as usize]);
        }
    }
    (xs, ys)
}

fn pearson(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    if n < 8 {
        return 0.0;
    }
    let mut ma = 0.0f32;
    let mut mb = 0.0f32;
    for i in 0..n {
        ma += a[i];
        mb += b[i];
    }
    ma /= n as f32;
    mb /= n as f32;
    let mut num = 0.0f32;
    let mut da = 0.0f32;
    let mut db = 0.0f32;
    for i in 0..n {
        let xa = a[i] - ma;
        let xb = b[i] - mb;
        num += xa * xb;
        da += xa * xa;
        db += xb * xb;
    }
    if da < 1e-12 || db < 1e-12 {
        return 0.0;
    }
    num / libm::sqrtf(da * db)
}

fn align_pair(a: &[f32], b: &[f32], max_lag: usize) -> (Vec<f32>, Vec<f32>, i32, f32, bool) {
    let (lag, _) = find_lag(a, b, max_lag);
    let (x, y) = slice_at_lag(a, b, lag);
    let c = pearson(&x, &y);
    let inv: Vec<f32> = b.iter().map(|s| -s).collect();
    let (lag_inv, _) = find_lag(a, &inv, max_lag);
    let (x_inv, y_inv) = slice_at_lag(a, &inv, lag_inv);
    let c_inv = pearson(&x_inv, &y_inv);
    if c_inv > c {
        (x_inv, y_inv, lag_inv, c_inv, true)
    } else {
        (x, y, lag, c, false)
    }
}

fn third_octave_db(samples: &[f32], center_hz: f32) -> f32 {
    let edge = libm::powf(2.0, 1.0 / 6.0);
    let mut f = center_hz / edge;
    let hi = center_hz * edge;
    let mut power = 0.0f32;
    while f < hi {
        power += goertzel_power(samples, f, 48000.0);
        f += 25.0;
    }
    10.0 * libm::log10f(power.max(1e-20))
}

fn band_energy_db(samples: &[f32], f_lo: f32, f_hi: f32, step: f32) -> f32 {
    let mut f = f_lo;
    let mut power = 0.0f32;
    while f < f_hi {
        power += goertzel_power(samples, f, 48000.0);
        f += step;
    }
    10.0 * libm::log10f(power.max(1e-20))
}

fn preemph_gain_db(freq_hz: f32) -> f32 {
    let w = 2.0 * core::f32::consts::PI * freq_hz / 48000.0;
    let c = libm::cosf(w);
    let s = libm::sinf(w);
    let num = libm::sqrtf((1.0 - FM_PREEMPH_A * c).powi(2) + (FM_PREEMPH_A * s).powi(2));
    let den = (1.0 - FM_PREEMPH_A) * FM_PREEMPH_G1K;
    20.0 * libm::log10f((num / den).max(1e-20))
}

fn rms_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return -120.0;
    }
    let mut s = 0.0f32;
    for &x in samples {
        s += x * x;
    }
    10.0 * libm::log10f((s / samples.len() as f32).max(1e-20))
}

fn tone_at_1k(audio: &[f32], label: &str) -> f32 {
    let p1k = goertzel_power(audio, 1000.0, 48000.0);
    let p990 = goertzel_power(audio, 990.0, 48000.0);
    let p1010 = goertzel_power(audio, 1010.0, 48000.0);
    let level = rms_db(audio);
    eprintln!("{label} tone level={level:.1} dBFS p1k/p990={:.1}", p1k / p990.max(1e-20));
    assert!(
        p1k > p990 * 10.0 && p1k > p1010 * 10.0,
        "{label} tone not at 1 kHz"
    );
    level
}

fn write_f32_wav(path: &std::path::Path, samples: &[f32]) {
    let peak = samples.iter().map(|x| x.abs()).fold(0.0f32, f32::max).max(1e-6);
    let pcm: Vec<i16> = samples
        .iter()
        .map(|&s| ((s / peak) * 32767.0).clamp(-32768.0, 32767.0) as i16)
        .collect();
    write_wav(path, &pcm, 48000);
}

#[test]
fn test_mode_compare() {
    let _serial = DSP_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let cordic = make_cordic();
    let speech = load_wav_u16(&fixtures_dir().join("speech.wav"));
    let blocks = to_blocks(&speech);
    let skip = 12000usize;
    let take = 48000usize;
    let out = output_dir("mode-compare");

    let mut band = Vec::new();
    for &mode in VOICE_MODES {
        let lb = tx_then_rx(cordic, mode, &blocks, false);
        let end = (skip + take).min(lb.audio_f32.len());
        let slice = &lb.audio_f32[skip..end];
        write_f32_wav(&out.join(format!("{}.wav", mode_name(mode))), slice);
        band.push(bandpass_speech(slice, cordic));
        let low = band_energy_db(slice, 80.0, 300.0, 20.0);
        let mid = band_energy_db(slice, 300.0, 2700.0, 50.0);
        let high = band_energy_db(slice, 3000.0, 6000.0, 100.0);
        eprintln!(
            "{} spectrum low={low:.1} mid={mid:.1} high={high:.1} dB",
            mode_name(mode)
        );
    }

    let centers = [400.0f32, 500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0];

    let (usb, lsb, lag, corr, flipped) = align_pair(&band[0], &band[1], 800);
    eprintln!("usb-lsb lag={lag} corr={corr:.3} flip={flipped}");
    assert!(corr >= 0.97, "USB vs LSB corr {corr:.3}, want >= 0.97");
    for &fc in &centers {
        let dx = (third_octave_db(&usb, fc) - third_octave_db(&lsb, fc)).abs();
        eprintln!("usb-lsb 1/3oct {fc:.0} Hz delta={dx:.2} dB");
        assert!(dx < 1.5, "USB vs LSB {fc:.0} Hz delta {dx:.2} dB, want < 1.5");
    }

    let (_am, _sam, lag, corr, flipped) = align_pair(&band[2], &band[4], 800);
    eprintln!("am-sam lag={lag} corr={corr:.3} flip={flipped}");
    assert!(corr >= 0.93, "AM vs SAM corr {corr:.3}, want >= 0.93");

    let (_usb_s, _sam_s, lag, corr, flipped) = align_pair(&band[0], &band[4], 800);
    eprintln!("usb-sam lag={lag} corr={corr:.3} flip={flipped}");
    assert!(
        corr >= 0.85,
        "USB vs SAM in 300-2700 corr {corr:.3}, want >= 0.85"
    );

    let (_, _, _, fm_usb, _) = align_pair(&band[0], &band[3], 800);
    eprintln!("fm-usb in-band corr={fm_usb:.3} (log only, not a pass/fail)");

    let tone = tone_blocks(1000.0, 0.8, 0.5);
    let skip_tone = AUDIO_BUFFER_SIZE * 4;
    let mut am_thd = 0.0f32;
    let mut sam_thd = 0.0f32;
    for &mode in VOICE_MODES {
        let lb = tx_then_rx_agc(cordic, mode, &tone, false, AgcPreset::SsbFast);
        let audio = &lb.audio_f32[skip_tone..];
        let _level = tone_at_1k(audio, mode_name(mode));
        if mode == DemodMode::Am {
            am_thd = thd_dbc(audio, 1000.0, 48000.0);
        }
        if mode == DemodMode::Sam {
            sam_thd = thd_dbc(audio, 1000.0, 48000.0);
        }
    }
    eprintln!("tone THD am={am_thd:.1} sam={sam_thd:.1} dBc");
    assert!(
        sam_thd <= am_thd + 1.0,
        "SAM THD {sam_thd:.1} worse than AM {am_thd:.1}"
    );

    let fm300 = tx_then_rx(cordic, DemodMode::Fm, &tone_blocks(300.0, 0.6, 0.2), false);
    let fm3k = tx_then_rx(cordic, DemodMode::Fm, &tone_blocks(3000.0, 0.6, 0.2), false);
    let steady = AUDIO_BUFFER_SIZE * 4;
    let slope_fm = 10.0
        * libm::log10f(
            goertzel_power(&fm3k.audio_f32[steady..], 3000.0, 48000.0)
                / goertzel_power(&fm300.audio_f32[steady..], 300.0, 48000.0).max(1e-20),
        );
    let slope_pre = preemph_gain_db(3000.0) - preemph_gain_db(300.0);
    let vs_pre = slope_fm - slope_pre;
    eprintln!(
        "fm slope 3k-300={slope_fm:.1} dB, preemph={slope_pre:.1} dB, vs preemph ref={vs_pre:.1} dB"
    );
    assert!(
        (-28.0..-12.0).contains(&vs_pre),
        "FM vs 750 us pre-emph ref {vs_pre:.1} dB, want about -20"
    );
}
