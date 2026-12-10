use embassy_executor::SendSpawner;
use embassy_stm32::peripherals::FMAC;
use embassy_stm32::Peri;

use crate::app::audio_module::Audio;
use crate::app::cordic_math::CordicMutex;
use crate::app::rail_3v3::Rail3v3;
use crate::app::rf_power_manager::RfPowerManager;

use super::tasks::{
    arbiters::{
        anf::anf_arbiter_task, audio_agc::audio_agc_arbiter_task,
        clarifier_mode::clarifier_mode_arbiter_task, clarifier_value::clarifier_value_arbiter_task,
        compression::compression_arbiter_task, cw_keyer::cw_keyer_arbiter_task,
        cw_peak::cw_peak_arbiter_task, cw_peak_width::cw_peak_width_arbiter_task,
        cw_pitch::cw_pitch_arbiter_task, dsp_bandwidth::dsp_bandwidth_arbiter_task,
        dsp_filter::dsp_filter_arbiter_task, dsp_shift::dsp_shift_arbiter_task,
        filter::filter_arbiter_task, frequency::frequency_arbiter_task,
        if_gain::if_gain_arbiter_task, if_gain_mode::if_gain_mode_arbiter_task,
        microphone::microphone_arbiter_task, mode::mode_arbiter_task,
        nb_level::nb_level_arbiter_task, nr::nr_arbiter_task, nr_level::nr_level_arbiter_task,
        preselector_mode::preselector_mode_arbiter_task,
        rf_gain_mode::rf_gain_mode_arbiter_task, rf_power::rf_power_arbiter_task,
        rx_eq::rx_eq_arbiter_task, scan::scan_arbiter_task, squelch::squelch_arbiter_task,
        tone::tone_arbiter_task, transmit_mode::transmit_mode_arbiter_task,
        tx_eq::tx_eq_arbiter_task, volume::volume_arbiter_task, vox::vox_arbiter_task,
    },
    buttons_task::buttons_task,
    encoder_task::encoder_task,
    idle_counter_task::idle_counter_task,
    scan_task::scan_task,
    scheduler_monitor_task,
    stats_task::stats_task,
    sweep_scheduler::sweep_scheduler_task,
};

#[derive(Debug, defmt::Format)]
pub enum AppSubsystemError {}

#[druzhba_macros::module(error = AppSubsystemError)]
pub struct AppSubsystem {
    #[submodule]
    pub audio: Audio,

    #[submodule]
    pub rf_power: RfPowerManager,

    #[submodule]
    pub rail_3v3: Rail3v3,
}

impl AppSubsystem {
    pub fn new(cordic: &'static CordicMutex, fmac_peri: Peri<'static, FMAC>) -> Self {
        Self {
            audio: Audio::new(cordic, fmac_peri),
            rf_power: RfPowerManager::new(),
            rail_3v3: Rail3v3::new(),
        }
    }

    #[cfg(target_os = "none")]
    fn spawn_workers(spawner: SendSpawner) {
        scheduler_monitor_task::spawn_tasks(spawner);
        spawner.spawn(stats_task().unwrap());
        spawner.spawn(idle_counter_task().unwrap());
        spawner.spawn(buttons_task().unwrap());
        spawner.spawn(encoder_task().unwrap());
        spawner.spawn(sweep_scheduler_task().unwrap());

        spawner.spawn(mode_arbiter_task().unwrap());
        spawner.spawn(tone_arbiter_task().unwrap());
        spawner.spawn(transmit_mode_arbiter_task().unwrap());
        spawner.spawn(filter_arbiter_task().unwrap());
        spawner.spawn(frequency_arbiter_task().unwrap());
        spawner.spawn(if_gain_mode_arbiter_task().unwrap());
        spawner.spawn(rf_gain_mode_arbiter_task().unwrap());
        spawner.spawn(preselector_mode_arbiter_task().unwrap());
        spawner.spawn(clarifier_mode_arbiter_task().unwrap());
        spawner.spawn(nr_arbiter_task().unwrap());
        spawner.spawn(anf_arbiter_task().unwrap());
        spawner.spawn(dsp_filter_arbiter_task().unwrap());
        spawner.spawn(cw_peak_arbiter_task().unwrap());
        spawner.spawn(audio_agc_arbiter_task().unwrap());
        spawner.spawn(dsp_bandwidth_arbiter_task().unwrap());
        spawner.spawn(dsp_shift_arbiter_task().unwrap());
        spawner.spawn(cw_peak_width_arbiter_task().unwrap());
        spawner.spawn(cw_pitch_arbiter_task().unwrap());
        spawner.spawn(tx_eq_arbiter_task().unwrap());
        spawner.spawn(rx_eq_arbiter_task().unwrap());
        spawner.spawn(compression_arbiter_task().unwrap());
        spawner.spawn(vox_arbiter_task().unwrap());
        spawner.spawn(scan_arbiter_task().unwrap());
        spawner.spawn(cw_keyer_arbiter_task().unwrap());

        spawner.spawn(scan_task().unwrap());
        spawner.spawn(volume_arbiter_task().unwrap());
        spawner.spawn(microphone_arbiter_task().unwrap());
        spawner.spawn(rf_power_arbiter_task().unwrap());
        spawner.spawn(if_gain_arbiter_task().unwrap());
        spawner.spawn(clarifier_value_arbiter_task().unwrap());
        spawner.spawn(squelch_arbiter_task().unwrap());
        spawner.spawn(nb_level_arbiter_task().unwrap());
        spawner.spawn(nr_level_arbiter_task().unwrap());
    }
}
