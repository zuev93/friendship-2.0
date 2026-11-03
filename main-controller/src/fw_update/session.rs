pub const BANK_SIZE: u32 = 1024 * 1024;
pub const ERASE_SIZE: u32 = 8192;
pub const IMAGE_META_OFFSET: u32 = 0x000F_DF00;
pub const IMAGE_META_MAGIC: u32 = 0x4657_4831;
pub const WRITE_SIZE: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_os = "none", derive(defmt::Format))]
pub enum FwTarget {
    Main = 1,
    Front = 2,
}

impl FwTarget {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Main),
            2 => Some(Self::Front),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_os = "none", derive(defmt::Format))]
pub enum FwStatus {
    Idle = 0,
    Receiving = 1,
    Ready = 2,
    Committing = 3,
    Error = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_os = "none", derive(defmt::Format))]
pub enum FwError {
    Ok = 0,
    BadTarget = 1,
    BadSize = 2,
    BadState = 3,
    BadOffset = 4,
    FlashErase = 5,
    FlashWrite = 6,
    CrcMismatch = 7,
    NotSupported = 8,
    Busy = 9,
}

impl FwError {
    pub fn code(self) -> u8 {
        self as u8
    }
}

pub struct FwSession {
    pub status: FwStatus,
    pub target: Option<FwTarget>,
    pub size: u32,
    pub expected_crc: u32,
    pub next_offset: u32,
    pub running_crc: u32,
    pub last_error: FwError,
    erase_done: bool,
    write_buf: [u8; WRITE_SIZE],
    write_len: usize,
    write_base: u32,
}

impl FwSession {
    pub const fn new() -> Self {
        Self {
            status: FwStatus::Idle,
            target: None,
            size: 0,
            expected_crc: 0,
            next_offset: 0,
            running_crc: 0xFFFF_FFFF,
            last_error: FwError::Ok,
            erase_done: false,
            write_buf: [0xFF; WRITE_SIZE],
            write_len: 0,
            write_base: 0,
        }
    }

    pub fn abort(&mut self) {
        *self = Self::new();
    }

    pub fn begin(&mut self, target: u8, size: u32, crc32: u32) -> Result<FwTarget, FwError> {
        let Some(target) = FwTarget::from_u8(target) else {
            self.fail(FwError::BadTarget);
            return Err(FwError::BadTarget);
        };
        if size == 0 || size > IMAGE_META_OFFSET {
            self.fail(FwError::BadSize);
            return Err(FwError::BadSize);
        }
        self.target = Some(target);
        self.size = size;
        self.expected_crc = crc32;
        self.next_offset = 0;
        self.running_crc = 0xFFFF_FFFF;
        self.erase_done = false;
        self.write_len = 0;
        self.write_base = 0;
        self.write_buf = [0xFF; WRITE_SIZE];
        self.status = FwStatus::Receiving;
        self.last_error = FwError::Ok;
        Ok(target)
    }

    pub fn target(&self) -> Option<FwTarget> {
        self.target
    }

    pub fn mark_front_progress(&mut self, offset: u32) {
        self.next_offset = offset;
        if offset >= self.size && self.size > 0 {
            self.status = FwStatus::Ready;
        }
    }

    pub fn mark_front_ready(&mut self) {
        self.status = FwStatus::Ready;
        self.next_offset = self.size;
    }

    pub fn needs_erase(&self) -> bool {
        self.status == FwStatus::Receiving && !self.erase_done
    }

    pub fn mark_erased(&mut self) {
        self.erase_done = true;
    }

    pub fn erase_span(&self) -> u32 {
        let rounded = (self.size + ERASE_SIZE - 1) / ERASE_SIZE * ERASE_SIZE;
        rounded.min(BANK_SIZE)
    }

    pub fn accept_data<F>(&mut self, offset: u32, data: &[u8], mut write_fn: F) -> Result<(), FwError>
    where
        F: FnMut(u32, &[u8; WRITE_SIZE]) -> Result<(), FwError>,
    {
        if self.status != FwStatus::Receiving {
            self.fail(FwError::BadState);
            return Err(FwError::BadState);
        }
        if !self.erase_done {
            self.fail(FwError::BadState);
            return Err(FwError::BadState);
        }
        if offset != self.next_offset {
            self.fail(FwError::BadOffset);
            return Err(FwError::BadOffset);
        }
        if offset as usize + data.len() > self.size as usize {
            self.fail(FwError::BadSize);
            return Err(FwError::BadSize);
        }

        for &b in data {
            self.feed_crc_byte(b);
            if self.write_len == 0 {
                self.write_base = self.next_offset;
                self.write_buf = [0xFF; WRITE_SIZE];
            }
            self.write_buf[self.write_len] = b;
            self.write_len += 1;
            self.next_offset += 1;

            if self.write_len == WRITE_SIZE {
                if let Err(e) = write_fn(self.write_base, &self.write_buf) {
                    self.fail(e);
                    return Err(e);
                }
                self.write_len = 0;
            }
        }

        if self.next_offset == self.size {
            if self.write_len > 0 {
                if let Err(e) = write_fn(self.write_base, &self.write_buf) {
                    self.fail(e);
                    return Err(e);
                }
                self.write_len = 0;
            }
            let got = !self.running_crc;
            if got != self.expected_crc {
                self.fail(FwError::CrcMismatch);
                return Err(FwError::CrcMismatch);
            }
            self.status = FwStatus::Ready;
        }
        Ok(())
    }

    pub fn prepare_commit(&mut self) -> Result<(FwTarget, u32, u32), FwError> {
        if self.status != FwStatus::Ready {
            self.fail(FwError::BadState);
            return Err(FwError::BadState);
        }
        let target = self.target.unwrap_or(FwTarget::Main);
        self.status = FwStatus::Committing;
        Ok((target, self.size, self.expected_crc))
    }

    pub fn status_tuple(&self) -> (u8, u32, u32, u8) {
        (
            self.status as u8,
            self.next_offset,
            self.size,
            self.last_error.code(),
        )
    }

    fn feed_crc_byte(&mut self, b: u8) {
        self.running_crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (self.running_crc & 1).wrapping_neg();
            self.running_crc = (self.running_crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }

    fn fail(&mut self, err: FwError) {
        self.status = FwStatus::Error;
        self.last_error = err;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image_crc32(data: &[u8]) -> u32 {
        super::super::protocol::crc32_ieee(data)
    }

    #[test]
    fn begin_and_data_crc() {
        let mut s = FwSession::new();
        let img = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let crc = image_crc32(&img);
        s.begin(1, img.len() as u32, crc).unwrap();
        s.mark_erased();
        s.accept_data(0, &img, |_, _| Ok(())).unwrap();
        assert_eq!(s.status, FwStatus::Ready);
    }
}
