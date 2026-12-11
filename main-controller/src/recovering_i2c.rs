use embassy_stm32::i2c::{mode, Error, I2c};
use embassy_stm32::mode::Async;
use embassy_stm32::pac::i2c::I2c as I2cRegs;
use embassy_time::Duration;
use embedded_hal_async::i2c::{ErrorType, I2c as I2cTrait, Operation, SevenBitAddress};

pub const I2C_TIMEOUT: Duration = Duration::from_millis(20);

const PE_CLEAR_SPINS: u32 = 10_000;

pub struct RecoveringI2c {
    inner: I2c<'static, Async, mode::Master>,
    regs: I2cRegs,
}

impl RecoveringI2c {
    pub fn new(inner: I2c<'static, Async, mode::Master>, regs: I2cRegs) -> Self {
        Self { inner, regs }
    }

    fn reset_peripheral(&self) {
        // embassy-stm32 drops a timed-out transfer without a STOP, leaving the controller
        // mid-transaction with BUSY set and the lines held. Clearing PE resets the
        // controller state machine and releases SCL/SDA; the configuration registers
        // (TIMINGR, CR1 filters) survive it. PE must read back 0 before it is set again
        // (RM0481 I2C functional description, software reset by clearing PE).
        self.regs.cr1().modify(|w| w.set_pe(false));
        for _ in 0..PE_CLEAR_SPINS {
            if !self.regs.cr1().read().pe() {
                break;
            }
        }
        self.regs.cr1().modify(|w| w.set_pe(true));
    }
}

impl ErrorType for RecoveringI2c {
    type Error = Error;
}

impl I2cTrait<SevenBitAddress> for RecoveringI2c {
    async fn transaction(
        &mut self,
        address: SevenBitAddress,
        operations: &mut [Operation<'_>],
    ) -> Result<(), Error> {
        let result = self.inner.transaction(address, operations).await;
        if matches!(result, Err(Error::Timeout)) {
            self.reset_peripheral();
        }
        result
    }
}
