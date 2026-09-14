use crate::consts::AUDIO_BUFFER_SIZE;

pub struct MixerPcm {
    pub rx: [u16; AUDIO_BUFFER_SIZE],
    pub generator: [u16; AUDIO_BUFFER_SIZE],
    pub mic: [u16; AUDIO_BUFFER_SIZE],
    pub out_front_panel: [u16; AUDIO_BUFFER_SIZE],
    pub out_tx: [u16; AUDIO_BUFFER_SIZE],
    pub out_speakers: [u16; AUDIO_BUFFER_SIZE],
    pub out_usb_rx: [u16; AUDIO_BUFFER_SIZE],
    pub usb_tx: [u16; AUDIO_BUFFER_SIZE],
    pub scratch_f32: [f32; AUDIO_BUFFER_SIZE],
}

impl MixerPcm {
    pub const fn new() -> Self {
        Self {
            rx: [0; AUDIO_BUFFER_SIZE],
            generator: [0; AUDIO_BUFFER_SIZE],
            mic: [0; AUDIO_BUFFER_SIZE],
            out_front_panel: [0; AUDIO_BUFFER_SIZE],
            out_tx: [0; AUDIO_BUFFER_SIZE],
            out_speakers: [0; AUDIO_BUFFER_SIZE],
            out_usb_rx: [32768; AUDIO_BUFFER_SIZE],
            usb_tx: [32768; AUDIO_BUFFER_SIZE],
            scratch_f32: [0.0; AUDIO_BUFFER_SIZE],
        }
    }
}

static mut PCM: MixerPcm = MixerPcm::new();

pub fn pcm() -> &'static MixerPcm {
    unsafe { &*core::ptr::addr_of!(PCM) }
}

pub fn pcm_mut() -> &'static mut MixerPcm {
    unsafe { &mut *core::ptr::addr_of_mut!(PCM) }
}
