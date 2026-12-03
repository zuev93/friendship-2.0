use crate::fw_update::FwError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontError {
    Front(FwError),
    FlashEcc,
    Timeout,
    Link,
}

impl FrontError {
    pub const FLASH_ECC_CODE: u8 = 8;
    pub const TIMEOUT_CODE: u8 = 10;
    pub const LINK_CODE: u8 = 11;

    pub fn from_code(code: u8) -> Self {
        match code {
            2 => Self::Front(FwError::BadSize),
            3 => Self::Front(FwError::BadState),
            4 => Self::Front(FwError::BadOffset),
            5 => Self::Front(FwError::FlashErase),
            6 => Self::Front(FwError::FlashWrite),
            7 => Self::Front(FwError::CrcMismatch),
            8 => Self::FlashEcc,
            9 => Self::Front(FwError::Busy),
            _ => Self::Front(FwError::BadState),
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::Front(e) => e.code(),
            Self::FlashEcc => Self::FLASH_ECC_CODE,
            Self::Timeout => Self::TIMEOUT_CODE,
            Self::Link => Self::LINK_CODE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_codes_reach_host_unchanged() {
        for code in [2u8, 3, 4, 5, 6, 7, 8, 9] {
            assert_eq!(FrontError::from_code(code).code(), code);
        }
    }

    #[test]
    fn flash_ecc_is_front_local_and_distinct() {
        assert_eq!(FrontError::from_code(8), FrontError::FlashEcc);
        assert_ne!(FrontError::FlashEcc.code(), FwError::Busy.code());
        assert_ne!(FrontError::FlashEcc.code(), FwError::BadState.code());
        assert_ne!(FrontError::FlashEcc.code(), FwError::FlashWrite.code());
    }

    #[test]
    fn timeout_and_link_are_distinct_from_busy() {
        assert_ne!(FrontError::Timeout.code(), FwError::Busy.code());
        assert_ne!(FrontError::Link.code(), FwError::Busy.code());
        assert_ne!(FrontError::Timeout.code(), FrontError::Link.code());
    }

    #[test]
    fn unknown_front_code_is_not_silent_ok_or_busy() {
        assert_eq!(FrontError::from_code(200).code(), FwError::BadState.code());
    }
}
