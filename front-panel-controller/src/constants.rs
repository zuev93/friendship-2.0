use embassy_time::Duration;

pub const QEI_POLL_INTERVAL: Duration = Duration::from_millis(10);
pub const BUTTON_POLL_INTERVAL: Duration = Duration::from_millis(5);
pub const SOFT_ENCODER_POLL_INTERVAL: Duration = Duration::from_micros(2000);

pub const TX_QUEUE_SIZE: usize = 16;
