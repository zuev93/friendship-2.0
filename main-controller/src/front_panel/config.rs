use heapless::index_map::FnvIndexMap;

use crate::front_panel::types::{ButtonFunction, EncoderFunction};

/// Button ID to Function mapping
/// Maps physical button indices (0-11) to their logical functions
pub struct ButtonMapping {
    pub map: FnvIndexMap<u8, ButtonFunction, 32>,
}

impl ButtonMapping {
    pub fn new() -> Self {
        let mut map = FnvIndexMap::new();

        // Main buttons (0-6)
        map.insert(0, ButtonFunction::Power).ok();
        map.insert(1, ButtonFunction::Transmit).ok();
        map.insert(2, ButtonFunction::Tone).ok();
        map.insert(3, ButtonFunction::TransmitMode).ok();
        map.insert(4, ButtonFunction::NoiseReduction).ok();
        map.insert(5, ButtonFunction::RfGain).ok();
        map.insert(6, ButtonFunction::Agc).ok();

        // Encoder pushes (docs/controls/README.md 3.2): id 7 = ENC3SW (SW11),
        // 8 = ENC4SW (SW10), 9 = ENC1SW (SW6), 10 = ENC5SW (SW12), 11 = ENC2SW (VFO).
        map.insert(7, ButtonFunction::DspPush).ok();
        map.insert(8, ButtonFunction::MultiPush).ok();
        map.insert(9, ButtonFunction::ClarifierPush).ok();
        map.insert(10, ButtonFunction::AfPush).ok();
        map.insert(11, ButtonFunction::VfoPush).ok();

        map.insert(25, ButtonFunction::NoiseBlanker).ok();

        map.insert(12, ButtonFunction::IcomPtt).ok();
        map.insert(13, ButtonFunction::IcomSql).ok();
        map.insert(14, ButtonFunction::IcomUpDown).ok();
        map.insert(15, ButtonFunction::AutoNotch).ok();
        map.insert(16, ButtonFunction::CwPeak).ok();
        map.insert(17, ButtonFunction::AudioAgc).ok();
        map.insert(18, ButtonFunction::DspFilter).ok();
        map.insert(19, ButtonFunction::TxEqualizer).ok();
        map.insert(20, ButtonFunction::RxEqualizer).ok();
        map.insert(21, ButtonFunction::Vox).ok();
        map.insert(22, ButtonFunction::Filter).ok();
        map.insert(23, ButtonFunction::CwKeyMode).ok();
        map.insert(24, ButtonFunction::CwPaddleSwap).ok();

        Self { map }
    }

    pub fn get(&self, button_id: u8) -> Option<ButtonFunction> {
        self.map.get(&button_id).copied()
    }
}

pub fn default_button_mapping() -> ButtonMapping {
    ButtonMapping::new()
}

pub struct EncoderMapping {
    map: FnvIndexMap<u8, EncoderFunction, 32>,
}

impl EncoderMapping {
    pub fn new() -> Self {
        let mut map = FnvIndexMap::new();

        // Rings (docs/controls/README.md 3.2). An outer ring with an alternate is
        // resolved through `knobs::KnobLayers`: Squelch/IfGain, RfPower/Microphone,
        // DspShift/NrLevel.
        map.insert(0, EncoderFunction::Vfo).ok(); // VFO SW4
        map.insert(1, EncoderFunction::Squelch).ok(); // SW12 outer
        map.insert(2, EncoderFunction::Volume).ok(); // SW12 inner
        map.insert(3, EncoderFunction::RfPower).ok(); // SW6 outer
        map.insert(4, EncoderFunction::FilterWidth).ok(); // SW11 inner
        map.insert(5, EncoderFunction::Band).ok(); // SW10 outer
        map.insert(6, EncoderFunction::Menu).ok(); // SW10 inner (MULTI)
        map.insert(7, EncoderFunction::Clarifier).ok(); // SW6 inner
        map.insert(8, EncoderFunction::DspShift).ok(); // SW11 outer
        map.insert(9, EncoderFunction::NbLevel).ok();
        map.insert(10, EncoderFunction::Compression).ok();
        map.insert(11, EncoderFunction::NrLevel).ok();
        map.insert(12, EncoderFunction::DspBandwidth).ok();
        map.insert(13, EncoderFunction::DspShift).ok();
        map.insert(14, EncoderFunction::CwPeakWidth).ok();
        map.insert(15, EncoderFunction::CwPitch).ok();
        map.insert(16, EncoderFunction::TxEqLow).ok();
        map.insert(17, EncoderFunction::TxEqMid).ok();
        map.insert(18, EncoderFunction::TxEqHigh).ok();
        map.insert(19, EncoderFunction::RxEqLow).ok();
        map.insert(20, EncoderFunction::RxEqMid).ok();
        map.insert(21, EncoderFunction::RxEqHigh).ok();
        map.insert(22, EncoderFunction::VoxGain).ok();
        map.insert(23, EncoderFunction::VoxDelay).ok();
        map.insert(24, EncoderFunction::VoxAntiTrip).ok();
        map.insert(25, EncoderFunction::ScanStep).ok();
        map.insert(26, EncoderFunction::ScanResume).ok();
        map.insert(27, EncoderFunction::CwWpm).ok();
        map.insert(28, EncoderFunction::CwWeight).ok();
        map.insert(29, EncoderFunction::CwBreakInDelay).ok();

        Self { map }
    }

    pub fn get(&self, encoder_id: u8) -> Option<EncoderFunction> {
        self.map.get(&encoder_id).copied()
    }
}

pub fn default_encoder_mapping() -> EncoderMapping {
    EncoderMapping::new()
}
