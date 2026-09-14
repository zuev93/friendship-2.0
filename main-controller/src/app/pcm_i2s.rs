use crate::consts::AUDIO_BUFFER_SIZE;

pub fn pcm_offset_to_i2s(sample: u16) -> i16 {
    (sample as i32 - 32768) as i16
}

pub fn pcm_to_slot24_in_32(sample: u16) -> u32 {
    let s = pcm_offset_to_i2s(sample) as i32;
    ((s << 8) as u32) & 0x00FF_FFFF
}

pub fn mono_to_stereo_i2s(mono: &[u16; AUDIO_BUFFER_SIZE], stereo: &mut [u32]) {
    debug_assert_eq!(stereo.len(), AUDIO_BUFFER_SIZE * 2);
    let mut o = 0;
    for &s in mono.iter() {
        let v = pcm_to_slot24_in_32(s);
        stereo[o] = v;
        stereo[o + 1] = v;
        o += 2;
    }
}

pub fn hold_sample_to_stereo(sample: u16, stereo: &mut [u32]) {
    debug_assert_eq!(stereo.len(), AUDIO_BUFFER_SIZE * 2);
    let v = pcm_to_slot24_in_32(sample);
    let mut o = 0;
    while o < stereo.len() {
        stereo[o] = v;
        stereo[o + 1] = v;
        o += 2;
    }
}

pub fn pcm_offset_to_i2s_u16(sample: u16) -> u16 {
    pcm_offset_to_i2s(sample) as u16
}

pub fn i2s_u16_to_pcm_offset(sample: u16) -> u16 {
    (sample as i16 as i32 + 32768) as u16
}

pub fn mono_to_stereo_sai16(mono: &[u16; AUDIO_BUFFER_SIZE], stereo: &mut [u16]) {
    debug_assert_eq!(stereo.len(), AUDIO_BUFFER_SIZE * 2);
    let mut o = 0;
    for &s in mono.iter() {
        let v = pcm_offset_to_i2s_u16(s);
        stereo[o] = v;
        stereo[o + 1] = v;
        o += 2;
    }
}

pub fn stereo_left_to_mono_pcm(stereo: &[u16], mono: &mut [u16; AUDIO_BUFFER_SIZE]) {
    debug_assert_eq!(stereo.len(), AUDIO_BUFFER_SIZE * 2);
    for i in 0..AUDIO_BUFFER_SIZE {
        mono[i] = i2s_u16_to_pcm_offset(stereo[i * 2]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_zero() {
        assert_eq!(pcm_to_slot24_in_32(32768), 0);
    }

    #[test]
    fn positive_right_just_16_as_24_in_32() {
        let v = pcm_to_slot24_in_32(32768 + 10000);
        assert_eq!(v, (10000i32 << 8) as u32);
        assert_eq!(v >> 24, 0);
        assert_eq!(((v >> 8) as i32) as i16, 10000);
    }

    #[test]
    fn negative_right_just() {
        let v = pcm_to_slot24_in_32(32768 - 10000);
        assert_eq!((((v << 8) as i32) >> 16) as i16, -10000);
    }

    #[test]
    fn stereo_lr() {
        let mut mono = [32768u16; AUDIO_BUFFER_SIZE];
        mono[0] = 32768 + 1234;
        let mut stereo = [0u32; AUDIO_BUFFER_SIZE * 2];
        mono_to_stereo_i2s(&mono, &mut stereo);
        assert_eq!(stereo[0], stereo[1]);
        assert_eq!(((stereo[0] >> 8) as i32) as i16, 1234);
    }

    #[test]
    fn sai16_stereo_roundtrip_left() {
        let mut mono = [32768u16; AUDIO_BUFFER_SIZE];
        mono[0] = 32768 + 1234;
        mono[1] = 32768 - 500;
        let mut stereo = [0u16; AUDIO_BUFFER_SIZE * 2];
        mono_to_stereo_sai16(&mono, &mut stereo);
        assert_eq!(stereo[0], stereo[1]);
        assert_eq!(stereo[0] as i16, 1234);
        let mut back = [0u16; AUDIO_BUFFER_SIZE];
        stereo_left_to_mono_pcm(&stereo, &mut back);
        assert_eq!(back[0], mono[0]);
        assert_eq!(back[1], mono[1]);
    }
}
