use core::fmt::Debug;
use core::future::Future;
use core::sync::atomic::{AtomicBool, Ordering};

use embassy_executor::SendSpawner;

static HARDWARE_DEGRADED: AtomicBool = AtomicBool::new(false);

pub fn mark_degraded() {
    HARDWARE_DEGRADED.store(true, Ordering::Release);
}

pub fn clear_degraded() {
    HARDWARE_DEGRADED.store(false, Ordering::Release);
}

pub fn is_degraded() -> bool {
    HARDWARE_DEGRADED.load(Ordering::Acquire)
}

pub trait Module: Sized + Send + 'static {
    type Error: Debug + defmt::Format + Send;
    type Change: Send;

    fn init(&mut self) -> impl Future<Output = Result<(), Self::Error>> {
        async { Ok(()) }
    }

    fn shutdown(&mut self) -> impl Future<Output = Result<(), Self::Error>> {
        async { Ok(()) }
    }

    fn update(
        &mut self,
        change: Self::Change,
    ) -> impl Future<Output = Result<(), Self::Error>>;
}

pub trait Spawnable: Module {
    fn spawn_tasks(self, spawner: SendSpawner);
}
