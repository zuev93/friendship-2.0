use crate::app::cordic_math::CordicMutex;
use crate::i2c_map::PeripheralI2cMap;
use crate::peripherals::modules::bpf::Bpf;
use crate::peripherals::modules::hf_amp::HfAmp;
use crate::peripherals::modules::lpf::Lpf;
use crate::peripherals::types::PeripheralsI2cMutex;

#[derive(Debug, defmt::Format)]
pub enum PeripheralsError {}

#[druzhba_macros::module(error = PeripheralsError)]
pub struct Peripherals {
    #[submodule(enabled = false)]
    pub bpf: Bpf,
    #[submodule]
    pub lpf: Lpf,
    #[submodule]
    pub hf_amp: HfAmp,
}

impl Peripherals {
    #[cfg(target_os = "none")]
    fn spawn_workers(_spawner: embassy_executor::SendSpawner) {}

    pub fn new(
        i2c_mutex: PeripheralsI2cMutex,
        i2c_map: PeripheralI2cMap,
        cordic: &'static CordicMutex,
    ) -> Self {
        Self {
            bpf: Bpf::new(i2c_mutex, i2c_map.bpf_tca_gpio, i2c_map.bpf_pca_gpio),
            lpf: Lpf::new(i2c_mutex, i2c_map.lpf_gpio, i2c_map.lpf_ads1015, cordic),
            hf_amp: HfAmp::new(
                i2c_mutex,
                i2c_map.hf_amp_mcp4728,
                i2c_map.hf_amp_adc,
                cordic,
            ),
        }
    }
}
