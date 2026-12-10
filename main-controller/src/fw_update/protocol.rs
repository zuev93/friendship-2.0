pub const FRAME_SOF: u8 = 0x7E;
pub const MAX_CHUNK: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_os = "none", derive(defmt::Format))]
pub enum FrameError {
    Short,
    BadSof,
    BadLen,
    BadCrc,
    UnknownCmd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Info,
    Begin {
        target: u8,
        size: u32,
        crc32: u32,
    },
    Data {
        offset: u32,
        data_len: usize,
    },
    Commit,
    Abort,
    Status,
    EnterDfu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response {
    Ok,
    Info {
        target_mask: u8,
        bank_size: u32,
        write_size: u16,
        erase_size: u16,
        swap: u8,
        version: u32,
        active_base: u32,
        inactive_base: u32,
    },
    Status {
        state: u8,
        offset: u32,
        size: u32,
        error: u8,
    },
    Err(u8),
    ErrDetail {
        code: u8,
        state: u8,
        error: u8,
        offset: u32,
    },
}

impl Response {
    pub fn err_code(self) -> Option<u8> {
        match self {
            Response::Err(c) => Some(c),
            Response::ErrDetail { code, .. } => Some(code),
            _ => None,
        }
    }
}

pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

pub fn parse_frame(buf: &[u8]) -> Result<(Command, usize, usize), FrameError> {
    if buf.len() < 1 + 1 + 2 + 4 {
        return Err(FrameError::Short);
    }
    if buf[0] != FRAME_SOF {
        return Err(FrameError::BadSof);
    }
    let cmd = buf[1];
    let len = u16::from_le_bytes([buf[2], buf[3]]) as usize;
    let total = 1 + 1 + 2 + len + 4;
    if buf.len() < total {
        return Err(FrameError::Short);
    }
    if len > 4 + MAX_CHUNK {
        return Err(FrameError::BadLen);
    }
    let payload = &buf[4..4 + len];
    let want = u32::from_le_bytes([
        buf[4 + len],
        buf[5 + len],
        buf[6 + len],
        buf[7 + len],
    ]);
    let mut crc_input = [0u8; 3 + 4 + MAX_CHUNK];
    crc_input[0] = cmd;
    crc_input[1] = buf[2];
    crc_input[2] = buf[3];
    crc_input[3..3 + len].copy_from_slice(payload);
    let got = crc32_ieee(&crc_input[..3 + len]);
    if got != want {
        return Err(FrameError::BadCrc);
    }

    let command = match cmd {
        0x01 => Command::Info,
        0x02 => {
            if len < 9 {
                return Err(FrameError::BadLen);
            }
            Command::Begin {
                target: payload[0],
                size: u32::from_le_bytes(payload[1..5].try_into().unwrap()),
                crc32: u32::from_le_bytes(payload[5..9].try_into().unwrap()),
            }
        }
        0x03 => {
            if len < 4 {
                return Err(FrameError::BadLen);
            }
            let offset = u32::from_le_bytes(payload[0..4].try_into().unwrap());
            let data_len = len - 4;
            if data_len > MAX_CHUNK {
                return Err(FrameError::BadLen);
            }
            Command::Data { offset, data_len }
        }
        0x04 => Command::Commit,
        0x05 => Command::Abort,
        0x06 => Command::Status,
        0x07 => Command::EnterDfu,
        _ => return Err(FrameError::UnknownCmd),
    };

    Ok((command, total, 4))
}

pub fn data_payload<'a>(buf: &'a [u8], data_len: usize) -> &'a [u8] {
    &buf[4 + 4..4 + 4 + data_len]
}

pub fn encode_response(resp: Response, out: &mut [u8]) -> usize {
    let mut payload = [0u8; 32];
    let (status, plen) = match resp {
        Response::Ok => (0u8, 0usize),
        Response::Info {
            target_mask,
            bank_size,
            write_size,
            erase_size,
            swap,
            version,
            active_base,
            inactive_base,
        } => {
            payload[0] = target_mask;
            payload[1..5].copy_from_slice(&bank_size.to_le_bytes());
            payload[5..7].copy_from_slice(&write_size.to_le_bytes());
            payload[7..9].copy_from_slice(&erase_size.to_le_bytes());
            payload[9] = swap;
            payload[10..14].copy_from_slice(&version.to_le_bytes());
            payload[14..18].copy_from_slice(&active_base.to_le_bytes());
            payload[18..22].copy_from_slice(&inactive_base.to_le_bytes());
            (0, 22)
        }
        Response::Status {
            state,
            offset,
            size,
            error,
        } => {
            payload[0] = state;
            payload[1..5].copy_from_slice(&offset.to_le_bytes());
            payload[5..9].copy_from_slice(&size.to_le_bytes());
            payload[9] = error;
            (0, 10)
        }
        Response::Err(code) => {
            payload[0] = code;
            (1, 1)
        }
        Response::ErrDetail {
            code,
            state,
            error,
            offset,
        } => {
            payload[0] = code;
            payload[1] = state;
            payload[2] = error;
            payload[3..7].copy_from_slice(&offset.to_le_bytes());
            (1, 7)
        }
    };

    let body_len = 1 + plen;
    let total = 1 + 1 + 2 + body_len + 4;
    if out.len() < total {
        return 0;
    }

    out[0] = FRAME_SOF;
    out[1] = 0x80;
    let len_u16 = body_len as u16;
    out[2..4].copy_from_slice(&len_u16.to_le_bytes());
    out[4] = status;
    out[5..5 + plen].copy_from_slice(&payload[..plen]);

    let mut crc_input = [0u8; 3 + 1 + 32];
    crc_input[0] = out[1];
    crc_input[1] = out[2];
    crc_input[2] = out[3];
    crc_input[3] = status;
    crc_input[4..4 + plen].copy_from_slice(&payload[..plen]);
    let crc = crc32_ieee(&crc_input[..3 + body_len]);
    let crc_at = 4 + body_len;
    out[crc_at..crc_at + 4].copy_from_slice(&crc.to_le_bytes());
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_info_frame() {
        let payload = [0u8; 0];
        let mut frame = [0u8; 64];
        frame[0] = FRAME_SOF;
        frame[1] = 0x01;
        frame[2] = 0;
        frame[3] = 0;
        let crc = crc32_ieee(&[0x01, 0, 0]);
        frame[4..8].copy_from_slice(&crc.to_le_bytes());
        let (cmd, total, _) = parse_frame(&frame[..8]).unwrap();
        assert_eq!(cmd, Command::Info);
        assert_eq!(total, 8);
        let _ = payload;
    }

    #[test]
    fn encode_err_detail_keeps_code_first_and_appends_front_state() {
        let mut out = [0u8; 40];
        let n = encode_response(
            Response::ErrDetail {
                code: 10,
                state: 2,
                error: 0,
                offset: 0x0001_8A40,
            },
            &mut out,
        );
        assert_eq!(n, 4 + 8 + 4);
        assert_eq!(out[4], 1);
        assert_eq!(out[5], 10);
        assert_eq!(out[6], 2);
        assert_eq!(out[7], 0);
        assert_eq!(&out[8..12], &0x0001_8A40u32.to_le_bytes());
        assert_eq!(
            Response::ErrDetail { code: 10, state: 2, error: 0, offset: 0 }.err_code(),
            Some(10)
        );
    }

    #[test]
    fn encode_ok() {
        let mut out = [0u8; 32];
        let n = encode_response(Response::Ok, &mut out);
        assert!(n >= 8);
        assert_eq!(out[0], FRAME_SOF);
    }
}
