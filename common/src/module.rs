use core::fmt::Debug;
use core::future::Future;

use embassy_executor::SendSpawner;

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
