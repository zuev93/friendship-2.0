use crate::runtime_stats::TaskId;
use crate::tasks::frame_pace::FramePacer;
use crate::tasks::fw_ui::{FwUiPresenter, FwUiStep};
use embassy_executor::SendSpawner;
use embassy_futures::select::{select, Either};

use crate::hardware::display::displays_ready;
use crate::hardware::Displays;
use druzhba_front_panel_controller::state::error_log::ErrorLog;
use embassy_time::{Duration, Instant, Timer};
use druzhba_front_panel_controller::state::frame_timing::FrameTiming;
use druzhba_front_panel_controller::state::input::{FwUiSignal, RadioState, RadioStateSignal};
use druzhba_front_panel_controller::state::menu::{MenuScreen, MenuScreenSignal};
use druzhba_front_panel_controller::ui;
use crate::hardware::display::Display;
use druzhba_front_panel_controller::ui::main_screen::MainScreen;
use druzhba_front_panel_controller::ui::paint::Regions;
use druzhba_front_panel_controller::ui::theme::{Palette, Theme};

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
    let mut painted: Option<(RadioState, u32)> = None;
    let mut pending_menu: Option<MenuScreen> = None;
    let mut have_base = false;
    let mut force_full = true;
    let slot = displays.slot(display_index);
    let mut pacer = FramePacer::main_screen();
    let mut fw = FwUiPresenter::new(fw_ui);
    let mut redraw = false;
    let mut theme_seen = Theme::current();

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
        if Theme::current() != theme_seen {
            theme_seen = Theme::current();
            force_full = true;
        }
        let error_count = error_log.total();
        let wanted = if let Some(menu) = &pending_menu {
            menu.active || last_radio_state.is_some()
        } else if menu_active {
            false
        } else if let Some(state) = &last_radio_state {
            !have_base || force_full || !MainPainted::dirty(&painted, state, error_count).is_empty()
        } else {
            false
        };

        if !wanted && pending_menu.is_none() {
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

        let mut present = Regions::full();

        if let Some(menu) = pending_menu.take() {
            if menu.active {
                let render_started = Instant::now();
                ui::menu_screen::render(&mut display.fb, Palette::active(), &menu);
                FrameTiming::record_render(
                    display.index(),
                    render_started.elapsed().as_micros() as u32,
                );
                have_base = false;
                drew = true;
            } else if let Some(state) = last_radio_state {
                let render_started = Instant::now();
                MainScreen::render(&mut display.fb, Palette::active(), &state, error_count);
                FrameTiming::record_render(
                    display.index(),
                    render_started.elapsed().as_micros() as u32,
                );
                painted = Some((state, error_count));
                have_base = true;
                force_full = false;
                drew = true;
            }
        } else if !menu_active {
            if let Some(state) = last_radio_state {
                let regions = if have_base && !force_full {
                    MainPainted::dirty(&painted, &state, error_count)
                } else {
                    Regions::full()
                };

                if !regions.is_empty() {
                    let render_started = Instant::now();
                    force_full = false;
                    MainScreen::render_regions(
                        &mut display.fb,
                        Palette::active(),
                        &state,
                        error_count,
                        &regions,
                    );
                    FrameTiming::record_render(
                        display.index(),
                        render_started.elapsed().as_micros() as u32,
                    );
                    painted = Some((state, error_count));
                    have_base = true;
                    present = regions;
                    drew = true;
                }
            }
        }

        if drew {
            if MainPresent::present(&mut display, &present).await {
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

struct MainPainted;

impl MainPainted {
    fn dirty(painted: &Option<(RadioState, u32)>, state: &RadioState, errors: u32) -> Regions {
        MainScreen::dirty(painted.as_ref().map(|(s, e)| (s, *e)), state, errors)
    }
}

struct MainPresent;

impl MainPresent {
    async fn present(display: &mut Display, regions: &Regions) -> bool {
        let mut windows = [(0u16, 0u16, 0u16, 0u16); Regions::MAX];
        let n = regions.windows(&mut windows);
        let regions = &windows;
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
