use core::fmt::Debug;
use core::future::Future;

use embassy_executor::SendSpawner;

pub trait Module: Sized + Send + 'static {
    type Error: Debug + defmt::Format + Send;

    fn update(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

pub trait Spawnable: Module {
    fn spawn_tasks(self, spawner: SendSpawner);
}
