#[cfg(target_os = "none")]
use common::PlatformMutex;
#[cfg(target_os = "none")]
use embassy_sync::mutex::Mutex;

use crate::app::cordic_math::CordicMutex;
use crate::app::dsp_scratch;
use crate::app::events::{
    AUDIO_AGC_MODE, CLARIFIER_MODE, CLARIFIER_VALUE, CW_PEAK_ENABLED, CW_PEAK_WIDTH, CW_PITCH,
    CW_SIDETONE_ACTIVE, DEMOD_MODE_OVERRIDE, DSP_BW, DSP_FILTER_ENABLED, DSP_PBT, FILTER, IF_GAIN,
    NB_ENABLED, NB_LEVEL, TRANSMIT_MODE,
};
use crate::app::types::{
    AudioAgcMode, ClarifierMode, ClarifierValue, CwPeakWidth, CwPitch, DspBandwidth, DspShift,
    FilterType, IfGain, NbLevel, TransmitMode,
};
use crate::consts::{ADC_BUFFER_SIZE, AUDIO_BUFFER_SIZE, DSP_SAMPLE_RATE};
use crate::dsp::agc::{AnalogAgc, DigitalAgc};
use crate::dsp::ddc::Ddc;
use crate::dsp::demod::Demodulator;
use crate::dsp::fft::FftEngine;
use crate::dsp::fir::{ComplexFir, IqDcServo, SoftwareFir, MAX_FIR_TAPS};
use crate::dsp::smeter::Smeter;
use crate::dsp::tx::TxModulator;
use crate::dsp::types::{AgcPreset, DemodMode, FftResult, FilterPreset, DSP_BLOCK_SIZE};
use crate::fmac_fir::FmacFir;

#[derive(Debug, defmt::Format)]
pub enum DspModuleError {}

#[druzhba_macros::module(error = DspModuleError)]
pub struct DspModule {
    ddc: Ddc,
    fmac: FmacFir,
    complex_fir: ComplexFir,
    analytic_filter: bool,
    filter_taps: usize,
    agc: DigitalAgc,
    analog_agc: AnalogAgc,
    demod: Demodulator,
    fft: FftEngine,
    smeter: Smeter,
    tx: TxModulator,
    cordic: &'static CordicMutex,
    filter_enabled: bool,
    bw_hz: f32,
    shift_hz: f32,
    cw_peak_enabled: bool,
    cw_peak_filter: SoftwareFir,
    cw_pitch_hz: f32,
    cw_peak_bw_hz: f32,
    audio_lpf: SoftwareFir,
    ssb_shelf_x1: f32,
    ssb_shelf_x2: f32,
    ssb_shelf_y1: f32,
    ssb_shelf_y2: f32,
    ssb_peak_x1: f32,
    ssb_peak_x2: f32,
    ssb_peak_y1: f32,
    ssb_peak_y2: f32,
    dc: IqDcServo,
    mode_fade: f32,
    adc_overload: bool,

    #[dep(DSP_FILTER_ENABLED)]
    filter_enabled_dep: bool,
    #[dep(DSP_BW)]
    bandwidth: DspBandwidth,
    #[dep(DSP_PBT)]
    pbt: DspShift,
    #[dep(TRANSMIT_MODE)]
    transmit_mode: TransmitMode,
    #[dep(AUDIO_AGC_MODE)]
    agc_mode: AudioAgcMode,
    #[dep(NB_ENABLED)]
    nb_enabled: bool,
    #[dep(NB_LEVEL)]
    nb_level: NbLevel,
    #[dep(CW_PITCH)]
    cw_pitch: CwPitch,
    #[dep(CW_PEAK_ENABLED)]
    cw_peak_enabled_dep: bool,
    #[dep(CW_PEAK_WIDTH)]
    cw_peak_width: CwPeakWidth,
    #[dep(DEMOD_MODE_OVERRIDE)]
    demod_override: u8,
    #[dep(CLARIFIER_MODE)]
    clarifier_mode: ClarifierMode,
    #[dep(CLARIFIER_VALUE)]
    clarifier_value: ClarifierValue,
    #[dep(CW_SIDETONE_ACTIVE)]
    sidetone_active: bool,
    #[dep(IF_GAIN)]
    if_gain: IfGain,
    #[dep(FILTER)]
    filter_type: FilterType,
}

impl DspModule {
    
    #[cfg(target_os = "none")]
    pub fn new(cordic: &'static CordicMutex, fmac_peri: embassy_stm32::Peri<'static, embassy_stm32::peripherals::FMAC>) -> Self {
        Self::construct(cordic, FmacFir::new(fmac_peri))
    }

    #[cfg(not(target_os = "none"))]
    pub fn new<T>(cordic: &'static CordicMutex, fmac_peri: T) -> Self {
        Self::construct(cordic, FmacFir::new(fmac_peri))
    }

    fn construct(cordic: &'static CordicMutex, fmac: FmacFir) -> Self {
        let mut pipeline = Self {
            ddc: Ddc::new(cordic),
            fmac,
            complex_fir: ComplexFir::new(),
            analytic_filter: false,
            filter_taps: 127,
            agc: DigitalAgc::new(cordic),
            analog_agc: AnalogAgc::new(),
            demod: Demodulator::new(cordic),
            fft: FftEngine::new(cordic),
            smeter: Smeter::new(),
            tx: TxModulator::new(cordic),
            cordic,
            filter_enabled: false,
            bw_hz: 2700.0,
            shift_hz: 0.0,
            cw_peak_enabled: false,
            cw_peak_filter: SoftwareFir::new(),
            cw_pitch_hz: 700.0,
            cw_peak_bw_hz: 200.0,
            audio_lpf: SoftwareFir::new(),
            ssb_shelf_x1: 0.0,
            ssb_shelf_x2: 0.0,
            ssb_shelf_y1: 0.0,
            ssb_shelf_y2: 0.0,
            ssb_peak_x1: 0.0,
            ssb_peak_x2: 0.0,
            ssb_peak_y1: 0.0,
            ssb_peak_y2: 0.0,
            dc: IqDcServo::new(),
            mode_fade: 1.0,
            adc_overload: false,
            filter_enabled_dep: false,
            bandwidth: DspBandwidth::new(2700),
            pbt: DspShift::new(0),
            transmit_mode: TransmitMode::Usb,
            agc_mode: AudioAgcMode::Off,
            nb_enabled: false,
            nb_level: NbLevel::new(0),
            cw_pitch: CwPitch::new(700),
            cw_peak_enabled_dep: false,
            cw_peak_width: CwPeakWidth::new(100),
            demod_override: 0,
            clarifier_mode: ClarifierMode::Off,
            clarifier_value: ClarifierValue::new(0),
            sidetone_active: false,
            if_gain: IfGain::new(0),
            filter_type: FilterType::Narrow,
        };
        pipeline.fft.init();
        pipeline.set_nco_frequency(crate::dsp::types::NCO_CENTER_HZ);
        pipeline.set_smeter_calibration(0.0);
        pipeline.init_audio_lpf();
        pipeline
    }

    pub fn process_rx(&mut self, adc_buffer: &[u32; ADC_BUFFER_SIZE], out: &mut [u16; AUDIO_BUFFER_SIZE]) {
        self.process_rx_common(adc_buffer);
        self.float_to_u16_into(out);
    }

    pub fn process_rx_raw(&mut self, adc_buffer: &[u32; ADC_BUFFER_SIZE]) -> &[f32; DSP_BLOCK_SIZE] {
        self.process_rx_common(adc_buffer);
        &dsp_scratch::scratch().demod
    }

    fn process_rx_common(&mut self, adc_buffer: &[u32; ADC_BUFFER_SIZE]) {
        self.detect_adc_overload(adc_buffer);

        let s = dsp_scratch::scratch_mut();
        self.ddc.process(adc_buffer, &mut s.iq);
        if self.analytic_filter {
            for i in 0..DSP_BLOCK_SIZE {
                let (yi, yq) = self.dc.process(s.iq.i[i], s.iq.q[i]);
                s.iq.i[i] = yi;
                s.iq.q[i] = yq;
            }
        }

        if self.filter_enabled {
            self.apply_selectivity_filter();
        }

        let s = dsp_scratch::scratch_mut();
        self.agc.process(&mut s.iq, &[]);

        self.demod.process(&s.iq, &mut s.demod);

        if self.analytic_filter && self.bw_hz >= 2000.0 {
            for i in 0..DSP_BLOCK_SIZE {
                let x = self.ssb_low_shelf(s.demod[i]);
                s.demod[i] = self.ssb_high_peak(x);
            }
        }

        if self.cw_peak_enabled {
            for i in 0..DSP_BLOCK_SIZE {
                s.demod[i] = self.cw_peak_filter.process_sample(s.demod[i]);
            }
        }

        for i in 0..DSP_BLOCK_SIZE {
            s.demod[i] = self.audio_lpf.process_sample(s.demod[i]);
            let y = s.demod[i] * self.mode_fade;
            s.demod[i] = y;
            self.mode_fade = (self.mode_fade + 1.0 / DSP_BLOCK_SIZE as f32).min(1.0);
        }

        let analog_gain_db = self.analog_agc.gain_db();
        self.smeter
            .update(self.agc.current_level_db(), analog_gain_db);
    }

    pub fn process_rx_with_fft(
        &mut self,
        adc_buffer: &[u32; ADC_BUFFER_SIZE],
        out: &mut [u16; AUDIO_BUFFER_SIZE],
    ) -> FftResult {
        let fft_result = self.fft.process(adc_buffer);
        self.process_rx(adc_buffer, out);
        fft_result
    }

    pub fn process_adc_peak(&mut self, peak_dbfs: f32) -> u16 {
        self.analog_agc.process_adc_peak(peak_dbfs)
    }

    pub fn smeter_dbm(&self) -> f32 {
        self.smeter.dbm()
    }

    pub fn smeter_s_units(&self) -> f32 {
        self.smeter.s_units()
    }

    pub fn smeter_s_string(&self) -> (u8, i8) {
        self.smeter.s_string()
    }

    pub fn agc_current_gain(&self) -> f32 {
        self.agc.current_gain()
    }

    pub fn process_tx(
        &mut self,
        audio_in: &[u16; AUDIO_BUFFER_SIZE],
        dac_out: &mut [u32; ADC_BUFFER_SIZE],
    ) {
        let s = dsp_scratch::scratch_mut();
        for i in 0..DSP_BLOCK_SIZE {
            s.tx_float[i] = audio_in[i] as f32 / 32768.0 - 1.0;
        }
        self.tx.process(&s.tx_float, dac_out);
    }

    pub fn set_demod_mode(&mut self, mode: DemodMode) {
        self.demod.set_mode(mode);
        self.tx.set_mode(mode);
        self.mode_fade = 0.0;
        let mut preset = FilterPreset::for_mode(mode);
        if mode == DemodMode::Lsb {
            preset.shift_hz = -preset.shift_hz;
        }
        self.apply_filter_preset(&preset);
    }

    pub fn apply_filter_preset(&mut self, preset: &FilterPreset) {
        self.bw_hz = preset.bw_hz;
        self.shift_hz = preset.shift_hz;
        self.recompute_filter_with_taps(preset.taps);
    }

    pub fn set_filter_enabled(&mut self, enabled: bool) {
        self.filter_enabled = enabled;
        if enabled {
            self.recompute_filter();
        } else {
            self.fmac.stop();
        }
    }

    pub fn set_bandwidth(&mut self, bw_hz: f32) {
        self.bw_hz = bw_hz;
        if self.filter_enabled {
            self.recompute_filter();
        }
    }

    pub fn set_shift(&mut self, shift_hz: f32) {
        self.shift_hz = shift_hz;
        if self.filter_enabled {
            self.recompute_filter();
        }
    }

    pub fn set_nb_enabled(&mut self, on: bool) {
        self.ddc.set_nb_enabled(on);
    }

    pub fn set_nb_threshold(&mut self, level: u8) {
        self.ddc.set_nb_threshold(level);
    }

    pub fn capture_iq(&mut self, adc_buffer: &[u32; ADC_BUFFER_SIZE]) -> crate::dsp::types::IqBuffer {
        let mut iq = crate::dsp::types::IqBuffer::zero();
        self.ddc.process(adc_buffer, &mut iq);
        iq
    }

    pub fn set_agc_preset(&mut self, preset: AgcPreset) {
        self.agc.set_preset(preset);
    }

    pub fn set_agc_manual_gain(&mut self, gain_db: f32) {
        self.agc.set_manual_gain_db(gain_db);
    }

    pub fn set_nco_frequency(&mut self, freq_hz: u32) {
        self.ddc.set_frequency(freq_hz);
    }

    pub fn set_rit_offset(&mut self, offset_hz: i32) {
        self.ddc.set_rit_offset(offset_hz);
    }

    pub fn set_compressor_enabled(&mut self, enabled: bool) {
        self.tx.set_compressor_enabled(enabled);
    }

    pub fn set_cw_key(&mut self, down: bool) {
        self.tx.set_cw_key(down);
    }

    pub fn set_cw_pitch(&mut self, pitch_hz: u16) {
        self.cw_pitch_hz = pitch_hz as f32;
        self.tx.set_cw_pitch(pitch_hz);
        if self.cw_peak_enabled {
            self.recompute_cw_peak_filter();
        }
    }

    pub fn set_smeter_calibration(&mut self, offset: f32) {
        self.smeter.set_calibration(offset);
    }

    pub fn set_cw_peak_enabled(&mut self, enabled: bool) {
        self.cw_peak_enabled = enabled;
        if enabled {
            self.recompute_cw_peak_filter();
        } else {
            self.cw_peak_filter.reset();
        }
    }

    pub fn set_cw_peak_bw(&mut self, bw_hz: f32) {
        self.cw_peak_bw_hz = bw_hz;
        if self.cw_peak_enabled {
            self.recompute_cw_peak_filter();
        }
    }

    pub fn adc_overload(&self) -> bool {
        self.adc_overload
    }

    fn recompute_cw_peak_filter(&mut self) {
        let mut coeffs = [0.0f32; MAX_FIR_TAPS];
        let taps = 63;
        SoftwareFir::compute_bandpass_coeffs(
            self.cw_peak_bw_hz,
            self.cw_pitch_hz,
            DSP_SAMPLE_RATE as f32,
            taps,
            self.cordic,
            &mut coeffs,
        );
        self.cw_peak_filter.load_coefficients(&coeffs, taps);
    }

    fn ssb_low_shelf(&mut self, x: f32) -> f32 {
        const B0: f32 = 1.013003;
        const B1: f32 = -1.898798;
        const B2: f32 = 0.893189;
        const A1: f32 = -1.900162;
        const A2: f32 = 0.904828;
        let y = B0 * x + B1 * self.ssb_shelf_x1 + B2 * self.ssb_shelf_x2
            - A1 * self.ssb_shelf_y1
            - A2 * self.ssb_shelf_y2;
        self.ssb_shelf_x2 = self.ssb_shelf_x1;
        self.ssb_shelf_x1 = x;
        self.ssb_shelf_y2 = self.ssb_shelf_y1;
        self.ssb_shelf_y1 = y;
        y
    }

    fn ssb_high_peak(&mut self, x: f32) -> f32 {
        const B0: f32 = 1.046188;
        const B1: f32 = -1.689796;
        const B2: f32 = 0.74643;
        const A1: f32 = -1.689796;
        const A2: f32 = 0.792618;
        let y = B0 * x + B1 * self.ssb_peak_x1 + B2 * self.ssb_peak_x2
            - A1 * self.ssb_peak_y1
            - A2 * self.ssb_peak_y2;
        self.ssb_peak_x2 = self.ssb_peak_x1;
        self.ssb_peak_x1 = x;
        self.ssb_peak_y2 = self.ssb_peak_y1;
        self.ssb_peak_y1 = y;
        y
    }

    fn init_audio_lpf(&mut self) {
        let mut coeffs = [0.0f32; MAX_FIR_TAPS];
        let taps = 31;
        SoftwareFir::compute_lowpass_coeffs(
            6000.0,
            DSP_SAMPLE_RATE as f32,
            taps,
            self.cordic,
            &mut coeffs,
        );
        self.audio_lpf.load_coefficients(&coeffs, taps);
    }

    fn recompute_filter(&mut self) {
        self.recompute_filter_with_taps(self.filter_taps);
    }

    fn recompute_filter_with_taps(&mut self, taps: usize) {
        self.filter_taps = taps.max(1);
        let num_taps = taps.min(MAX_FIR_TAPS);
        let mut re = [0.0f32; MAX_FIR_TAPS];
        let mut im = [0.0f32; MAX_FIR_TAPS];
        if self.shift_hz.abs() > 1.0 {
            SoftwareFir::compute_complex_bandpass_coeffs(
                self.bw_hz,
                self.shift_hz,
                DSP_SAMPLE_RATE as f32,
                num_taps,
                self.cordic,
                &mut re,
                &mut im,
            );
            self.analytic_filter = true;
        } else {
            SoftwareFir::compute_bandpass_coeffs(
                self.bw_hz,
                0.0,
                DSP_SAMPLE_RATE as f32,
                num_taps,
                self.cordic,
                &mut re,
            );
            self.analytic_filter = false;
        }
        self.complex_fir.load(&re, &im, num_taps);
    }

    fn detect_adc_overload(&mut self, adc_buffer: &[u32; ADC_BUFFER_SIZE]) {
        const OVERLOAD_THRESHOLD: i32 = 8_300_000;
        let mono_samples = ADC_BUFFER_SIZE / 2;
        let mut overloaded = false;
        let mut frame = 0;
        while frame < mono_samples {
            let raw = adc_buffer[frame * 2];
            let signed_24 = ((raw << 8) as i32) >> 8;
            let abs = if signed_24 < 0 { -signed_24 } else { signed_24 };
            if abs > OVERLOAD_THRESHOLD {
                overloaded = true;
                break;
            }
            frame += 16;
        }
        self.adc_overload = overloaded;
    }

    fn apply_selectivity_filter(&mut self) {
        let s = dsp_scratch::scratch_mut();
        for i in 0..DSP_BLOCK_SIZE {
            let (yi, yq) = self.complex_fir.process(s.iq.i[i], s.iq.q[i]);
            s.iq.i[i] = yi;
            s.iq.q[i] = yq;
        }
    }

    fn float_to_u16_into(&self, out: &mut [u16; AUDIO_BUFFER_SIZE]) {
        let demod = &dsp_scratch::scratch().demod;
        for i in 0..AUDIO_BUFFER_SIZE {
            out[i] = ((demod[i] + 1.0) * 32768.0).clamp(0.0, 65535.0) as u16;
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(
        mutex: &'static Mutex<PlatformMutex, Self>,
        _spawner: embassy_executor::SendSpawner,
    ) {
        crate::app::audio_module::attach_dsp(mutex);
    }


    async fn update(&mut self, change: DspModuleDepChange) -> Result<(), DspModuleError> {
        match change {
            DspModuleDepChange::filter_enabled_dep { to, .. } => self.set_filter_enabled(to),
            DspModuleDepChange::bandwidth { to, .. } => self.set_bandwidth(to.raw() as f32),
            DspModuleDepChange::pbt { to, .. } => self.set_shift(to.raw() as f32),
            DspModuleDepChange::transmit_mode { to, .. } => {
                let (demod, default_agc) = match to {
                    TransmitMode::Usb => (DemodMode::Usb, AgcPreset::SsbFast),
                    TransmitMode::Lsb => (DemodMode::Lsb, AgcPreset::SsbFast),
                    TransmitMode::Cw => (DemodMode::Cw, AgcPreset::Cw),
                    TransmitMode::Am => (DemodMode::Am, AgcPreset::Am),
                };
                self.set_demod_mode(demod);
                self.set_agc_preset(default_agc);
            }
            DspModuleDepChange::agc_mode { to, .. } => {
                let preset = match to {
                    AudioAgcMode::Off => AgcPreset::Off,
                    AudioAgcMode::Slow => AgcPreset::SsbSlow,
                    AudioAgcMode::Med => AgcPreset::SsbFast,
                    AudioAgcMode::Fast => AgcPreset::SsbFast,
                };
                self.set_agc_preset(preset);
            }
            DspModuleDepChange::nb_enabled { to, .. } => self.set_nb_enabled(to),
            DspModuleDepChange::nb_level { to, .. } => self.set_nb_threshold(to.raw() as u8),
            DspModuleDepChange::cw_pitch { to, .. } => self.set_cw_pitch(to.raw()),
            DspModuleDepChange::cw_peak_enabled_dep { to, .. } => self.set_cw_peak_enabled(to),
            DspModuleDepChange::cw_peak_width { to, .. } => self.set_cw_peak_bw(to.raw() as f32),
            DspModuleDepChange::demod_override { to, .. } => {
                self.set_demod_mode(DemodMode::from_index(to))
            }
            DspModuleDepChange::clarifier_mode { to, .. } => {
                if to == ClarifierMode::Off {
                    self.set_rit_offset(0);
                } else if to == ClarifierMode::Rit {
                    self.set_rit_offset(self.clarifier_value.raw() as i32);
                }
            }
            DspModuleDepChange::clarifier_value { to, .. } => {
                if self.clarifier_mode == ClarifierMode::Rit {
                    self.set_rit_offset(to.raw() as i32);
                }
            }
            DspModuleDepChange::sidetone_active { to, .. } => self.set_cw_key(to),
            DspModuleDepChange::if_gain { to, .. } => {
                let gain_db = to.raw() as f32 * 80.0 / 1000.0;
                self.set_agc_manual_gain(gain_db);
            }
            DspModuleDepChange::filter_type { to, .. } => {
                let preset_idx: u8 = match to {
                    FilterType::Wide => 3,
                    FilterType::Medium => 2,
                    FilterType::Narrow => 2,
                    FilterType::CwNarrow => 0,
                };
                let preset = FilterPreset::by_index(preset_idx);
                self.apply_filter_preset(&preset);
            }
        }
        Ok(())
    }
}
