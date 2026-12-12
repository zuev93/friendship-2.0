use crate::runtime_stats::TaskId;
use crate::tasks::frame_pace::FramePacer;
use crate::tasks::fw_ui::{FwUiPresenter, FwUiStep};
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, Either};
use embedded_graphics::prelude::*;

use crate::hardware::display::displays_ready;
use crate::hardware::Displays;
use druzhba_front_panel_controller::state::error_log::ErrorLog;
use embassy_time::{Duration, Instant, Timer};
use druzhba_front_panel_controller::state::frame_timing::FrameTiming;
use druzhba_front_panel_controller::state::input::{FwUiSignal, RadioState, RadioStateSignal};
use druzhba_front_panel_controller::state::menu::{MenuScreen, MenuScreenSignal};
use druzhba_front_panel_controller::ui;
use crate::hardware::display::Display;
use druzhba_front_panel_controller::ui::main_screen::{self, dirty, MainRegions, Region};
use druzhba_front_panel_controller::ui::BLACK;

pub fn spawn_tasks(
    spawner: SendSpawner,
    displays: &'static Displays,
    radio_state_signal: &'static RadioStateSignal,
    menu_screen_signal: &'static MenuScreenSignal,
    error_log: &'static ErrorLog,
    fw_ui: &'static FwUiSignal,
    display_index: usize,
) {
    spawner.spawn(
        render_main_task(
            displays,
            radio_state_signal,
            menu_screen_signal,
            error_log,
            fw_ui,
            display_index,
        )
        .unwrap(),
    );
}

#[druzhba_macros::instrumented(TaskId::RenderMain)]
#[embassy_executor::task]
async fn render_main_task(
    displays: &'static Displays,
    radio_state_signal: &'static RadioStateSignal,
    menu_screen_signal: &'static MenuScreenSignal,
    error_log: &'static ErrorLog,
    fw_ui: &'static FwUiSignal,
    display_index: usize,
) {
    let mut menu_active = false;
    let mut last_radio_state: Option<RadioState> = None;
    let mut painted_state: Option<RadioState> = None;
    let mut painted_err: u32 = 0;
    let mut pending_menu: Option<MenuScreen> = None;
    let mut have_base = false;
    let mut force_full = true;
    let slot = displays.slot(display_index);
    let mut pacer = FramePacer::main_screen();
    let mut fw = FwUiPresenter::new(fw_ui);
    let mut redraw = false;

    let mut radio_rx = radio_state_signal.receiver().unwrap();
    let mut menu_rx = menu_screen_signal.receiver().unwrap();

    loop {
        if !displays_ready() {
            Timer::after(Duration::from_millis(50)).await;
            have_base = false;
            force_full = true;
            continue;
        }

        match fw.step(slot).await {
            FwUiStep::Showing => continue,
            FwUiStep::Exited => {
                have_base = false;
                force_full = true;
                redraw = true;
                if menu_active {
                    pending_menu = menu_rx.try_get();
                }
            }
            FwUiStep::Idle => {}
        }

        if pending_menu.is_none() && !redraw {
            let mut got = false;
            if let Some(s) = radio_rx.try_changed() {
                last_radio_state = Some(s);
                got = true;
            }
            if let Some(m) = menu_rx.try_changed() {
                menu_active = m.active;
                pending_menu = Some(m);
                force_full = true;
                got = true;
            }
            if !got {
                match select(radio_rx.changed(), menu_rx.changed()).await {
                    Either::First(state) => last_radio_state = Some(state),
                    Either::Second(menu) => {
                        menu_active = menu.active;
                        pending_menu = Some(menu);
                        force_full = true;
                    }
                }
            }
        }

        while let Some(s) = radio_rx.try_changed() {
            last_radio_state = Some(s);
        }
        while let Some(m) = menu_rx.try_changed() {
            menu_active = m.active;
            pending_menu = Some(m);
            force_full = true;
        }

        redraw = false;
        let error_count = error_log.total();
        let mask = if let Some(menu) = &pending_menu {
            if menu.active || last_radio_state.is_some() {
                dirty::ALL
            } else {
                0
            }
        } else if menu_active {
            0
        } else if let Some(state) = &last_radio_state {
            if have_base && !force_full {
                main_screen::dirty_mask(painted_state.as_ref(), state, painted_err, error_count)
            } else {
                dirty::ALL
            }
        } else {
            0
        };

        if mask == 0 && pending_menu.is_none() {
            continue;
        }

        pacer.wait_frame_slot().await;

        while let Some(s) = radio_rx.try_changed() {
            last_radio_state = Some(s);
        }
        while let Some(m) = menu_rx.try_changed() {
            menu_active = m.active;
            pending_menu = Some(m);
            force_full = true;
        }

        let error_count = error_log.total();
        let mut display = slot.lock().await;
        let mut drew = false;

        let mut present_mask = dirty::ALL;

        if let Some(menu) = pending_menu.take() {
            if menu.active {
                let render_started = Instant::now();
                let _ = display.fb.clear(BLACK);
                ui::menu_screen::render(&mut display.fb, &menu);
                FrameTiming::record_render(
                    display.index(),
                    render_started.elapsed().as_micros() as u32,
                );
                have_base = false;
                present_mask = dirty::ALL;
                drew = true;
            } else if let Some(state) = last_radio_state {
                let render_started = Instant::now();
                let _ = display.fb.clear(BLACK);
                main_screen::render_content(&mut display.fb, &state, error_count, dirty::ALL);
                FrameTiming::record_render(
                    display.index(),
                    render_started.elapsed().as_micros() as u32,
                );
                painted_state = Some(state);
                painted_err = error_count;
                have_base = true;
                force_full = false;
                present_mask = dirty::ALL;
                drew = true;
            }
        } else if !menu_active {
            if let Some(state) = last_radio_state {
                let mut mask = if have_base && !force_full {
                    main_screen::dirty_mask(
                        painted_state.as_ref(),
                        &state,
                        painted_err,
                        error_count,
                    )
                } else {
                    dirty::ALL
                };

                if mask != 0 {
                    let render_started = Instant::now();
                    if mask == dirty::ALL || !have_base || force_full {
                        let _ = display.fb.clear(BLACK);
                        mask = dirty::ALL;
                        force_full = false;
                    }
                    main_screen::render_content(&mut display.fb, &state, error_count, mask);
                    FrameTiming::record_render(
                        display.index(),
                        render_started.elapsed().as_micros() as u32,
                    );
                    painted_state = Some(state);
                    painted_err = error_count;
                    have_base = true;
                    present_mask = mask;
                    drew = true;
                }
            }
        }

        if drew {
            if MainPresent::present(&mut display, present_mask).await {
                display.count_frame();
                pacer.mark_frame_done();
            } else {
                have_base = false;
                force_full = true;
                druzhba_common::log_error!(mod: "RMain", "SPI draw failed");
            }
        }
    }
}

struct MainPresent;

impl MainPresent {
    async fn present(display: &mut Display, mask: u8) -> bool {
        let mut rects = [Region {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        }; 5];
        let n = MainRegions::fill(mask, &mut rects);
        let mut regions = [(0u16, 0u16, 0u16, 0u16); 5];
        for (i, r) in rects.iter().take(n).enumerate() {
            regions[i] = (r.x, r.y, r.w, r.h);
        }
        display.reset_spi_wait_us();
        let present_started = Instant::now();
        if !display.present_regions(&regions[..n]).await {
            return false;
        }
        FrameTiming::record_present(
            display.index(),
            present_started.elapsed().as_micros() as u32,
            display.take_spi_wait_us(),
        );
        true
    }
}
