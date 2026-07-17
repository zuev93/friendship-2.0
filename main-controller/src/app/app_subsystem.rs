use common::PlatformMutex;
use embassy_executor::SendSpawner;
use embassy_stm32::peripherals::FMAC;
use embassy_stm32::Peri;
use embassy_sync::mutex::Mutex;
use static_cell::StaticCell;

use crate::app::{cordic_math::CordicMutex, tasks::audio_task, tone_generator::ToneGenerator};

use super::tasks::{
    alc::alc_task,
    arbiters::{
        anf::anf_arbiter_task, audio_agc::audio_agc_arbiter_task,
        clarifier_mode::clarifier_mode_arbiter_task, clarifier_value::clarifier_value_arbiter_task,
        compression::compression_arbiter_task, cw_keyer::cw_keyer_arbiter_task,
        cw_peak::cw_peak_arbiter_task, cw_peak_width::cw_peak_width_arbiter_task,
        cw_pitch::cw_pitch_arbiter_task, dsp_bandwidth::dsp_bandwidth_arbiter_task,
        dsp_filter::dsp_filter_arbiter_task, dsp_shift::dsp_shift_arbiter_task,
        filter::filter_arbiter_task, frequency::frequency_arbiter_task,
        if_gain::if_gain_arbiter_task, if_gain_mode::if_gain_mode_arbiter_task,
        microphone::microphone_arbiter_task, mode::mode_arbiter_task, nb::nb_arbiter_task,
        nb_level::nb_level_arbiter_task, nr::nr_arbiter_task, nr_level::nr_level_arbiter_task,
        rf_gain_mode::rf_gain_mode_arbiter_task, rf_power::rf_power_arbiter_task,
        rx_eq::rx_eq_arbiter_task, scan::scan_arbiter_task, squelch::squelch_arbiter_task,
        tone::tone_arbiter_task, transmit_mode::transmit_mode_arbiter_task,
        tx_eq::tx_eq_arbiter_task, volume::volume_arbiter_task, vox::vox_arbiter_task,
    },
    buttons_task::buttons_task,
    encoder_task::encoder_task,
    scan_task::scan_task,
    scheduler_monitor_task,
    stats_task::stats_task,
    sweep_scheduler::sweep_scheduler_task,
    tone_task,
};

pub struct AppSubsystem {}

impl AppSubsystem {
    pub fn init_subsystem(
        spawner: SendSpawner,
        cordic: &'static CordicMutex,
        _fmac_peri: Peri<'static, FMAC>,
    ) {
        crate::fw_update::sticky_mark(130);
        static TONE_GENERATOR: StaticCell<Mutex<PlatformMutex, ToneGenerator>> = StaticCell::new();
        let mutex = TONE_GENERATOR.init(Mutex::new(ToneGenerator::new(cordic)));
        crate::fw_update::sticky_mark(131);

        scheduler_monitor_task::spawn_tasks(spawner);
        crate::fw_update::sticky_mark(132);
        spawner.spawn(stats_task().unwrap());
        crate::fw_update::sticky_mark(133);
        // spawner.spawn(alc_task().unwrap());
        spawner.spawn(buttons_task().unwrap());
        crate::fw_update::sticky_mark(134);
        spawner.spawn(encoder_task().unwrap());
        crate::fw_update::sticky_mark(135);
        // spawner.spawn(sweep_scheduler_task().unwrap());

        spawner.spawn(mode_arbiter_task().unwrap());
        crate::fw_update::sticky_mark(136);
        spawner.spawn(tone_arbiter_task().unwrap());
        crate::fw_update::sticky_mark(137);
        spawner.spawn(transmit_mode_arbiter_task().unwrap());
        crate::fw_update::sticky_mark(138);
        spawner.spawn(filter_arbiter_task().unwrap());
        crate::fw_update::sticky_mark(139);
        spawner.spawn(frequency_arbiter_task().unwrap());
        crate::fw_update::sticky_mark(140);
        spawner.spawn(if_gain_mode_arbiter_task().unwrap());
        crate::fw_update::sticky_mark(141);
        spawner.spawn(rf_gain_mode_arbiter_task().unwrap());
        crate::fw_update::sticky_mark(142);
        spawner.spawn(clarifier_mode_arbiter_task().unwrap());
        crate::fw_update::sticky_mark(143);
        // spawner.spawn(nb_arbiter_task().unwrap());
        // spawner.spawn(nr_arbiter_task().unwrap());
        // spawner.spawn(anf_arbiter_task().unwrap());
        // spawner.spawn(dsp_filter_arbiter_task().unwrap());
        // spawner.spawn(cw_peak_arbiter_task().unwrap());
        // spawner.spawn(audio_agc_arbiter_task().unwrap());
        // spawner.spawn(dsp_bandwidth_arbiter_task().unwrap());
        // spawner.spawn(dsp_shift_arbiter_task().unwrap());
        // spawner.spawn(cw_peak_width_arbiter_task().unwrap());
        // spawner.spawn(cw_pitch_arbiter_task().unwrap());
        // spawner.spawn(tx_eq_arbiter_task().unwrap());
        // spawner.spawn(rx_eq_arbiter_task().unwrap());
        // spawner.spawn(compression_arbiter_task().unwrap());
        // spawner.spawn(vox_arbiter_task().unwrap());
        // spawner.spawn(scan_arbiter_task().unwrap());
        // spawner.spawn(cw_keyer_arbiter_task().unwrap());

        // spawner.spawn(scan_task().unwrap());
        // spawner.spawn(volume_arbiter_task().unwrap());
        // spawner.spawn(microphone_arbiter_task().unwrap());
        // spawner.spawn(rf_power_arbiter_task().unwrap());
        // spawner.spawn(if_gain_arbiter_task().unwrap());
        // spawner.spawn(clarifier_value_arbiter_task().unwrap());
        // spawner.spawn(squelch_arbiter_task().unwrap());
        // spawner.spawn(nb_level_arbiter_task().unwrap());
        // spawner.spawn(nr_level_arbiter_task().unwrap());

        // tone_task::spawn(spawner, mutex);
        // TODO: re-enable after fixing audio task stack overflow (~33KB needed, default 4KB)
        // audio_task::spawn_tasks(spawner, mutex, cordic, fmac_peri);
    }
}
