use crate::consts::AUDIO_BUFFER_SIZE;
use crate::dsp::types::{IqBuffer, DSP_BLOCK_SIZE};

pub struct DspScratch {
    pub iq: IqBuffer,
    pub demod: [f32; DSP_BLOCK_SIZE],
    pub tx_float: [f32; DSP_BLOCK_SIZE],
}

impl DspScratch {
    pub const fn new() -> Self {
        Self {
            iq: IqBuffer::zero(),
            demod: [0.0; DSP_BLOCK_SIZE],
            tx_float: [0.0; DSP_BLOCK_SIZE],
        }
    }
}

static mut SCRATCH: DspScratch = DspScratch::new();

pub fn scratch() -> &'static DspScratch {
    unsafe { &*core::ptr::addr_of!(SCRATCH) }
}

pub fn scratch_mut() -> &'static mut DspScratch {
    unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH) }
}

pub fn rx_out_mut() -> &'static mut [u16; AUDIO_BUFFER_SIZE] {
    static mut RX_OUT: [u16; AUDIO_BUFFER_SIZE] = [0; AUDIO_BUFFER_SIZE];
    unsafe { &mut *core::ptr::addr_of_mut!(RX_OUT) }
}
