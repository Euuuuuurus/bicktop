//! Live GPU-direct & hardware-VSync frame rendering helpers for the main window.

use super::*;

thread_local! {
    static LIQUID_LIVE_TIMER_INTERVAL_MS: Cell<u32> = const { Cell::new(0) };
    static ANIMATION_TIMER_INTERVAL_MS: Cell<u32> = const { Cell::new(0) };
    static LAST_VSYNC_PRESENT: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub(super) fn set_liquid_live_timer(hwnd: HWND, active: bool, interval_ms: u32) {
    let target = if active { interval_ms.max(16) } else { 0 };
    if LIQUID_LIVE_TIMER_INTERVAL_MS.get() == target {
        return;
    }
    unsafe {
        if target > 0 {
            let _ = SetTimer(Some(hwnd), TIMER_LIQUID_LIVE, target, None);
        } else {
            let _ = KillTimer(Some(hwnd), TIMER_LIQUID_LIVE);
        }
    }
    LIQUID_LIVE_TIMER_INTERVAL_MS.set(target);
}

pub(super) fn tick_vsync_animation_frame(hwnd: HWND, app: &mut App) {
    let adapted = current_adaptation(hwnd, app.settings.animation_refresh_mode);
    if adapted.target_fps < adapted.monitor_hz {
        let min_gap = Duration::from_secs_f64(0.92 / f64::from(adapted.target_fps.max(30)));
        if let Some(prev) = LAST_VSYNC_PRESENT.get() {
            let elapsed = prev.elapsed();
            if elapsed < min_gap {
                let rem = (min_gap - elapsed).min(Duration::from_millis(16));
                std::thread::sleep(rem);
            }
        }
    }
    let _ = app.advance_animation_at(Instant::now());
    consume_start_hide_request(hwnd, app);
    finish_start_exit_if_ready(hwnd, app);
    if !app.bottom_mode
        && app.run_mode == bicktop_core::RunMode::Start
        && !crate::start_mode::is_visible()
    {
        sync_animation_timers(hwnd, app);
        return;
    }
    REDRAW_PENDING.store(false, std::sync::atomic::Ordering::Release);
    render_animation_frame(hwnd, app);
}

pub(super) fn render_animation_frame(hwnd: HWND, app: &mut App) {
    let changed_async = app.poll_folder_results() > 0 || app.poll_icon_results() > 0;
    if changed_async {
        app.motion_surface_clean = false;
    }
    let width = app.width.max(1) as u32;
    let height = app.height.max(1) as u32;
    let waitable_active = waitable_vsync_handle(app).is_some();
    if !waitable_active
        && app.settings.background_effect != bicktop_core::BackgroundEffect::Liquid
        && app.motion_surface_clean
        && app.is_pure_window_motion()
        && !render::frame_trace_enabled()
        && let Some(presenter) = app.window_presenter.as_ref()
        && presenter.supports_live_backdrop()
        && presenter.matches_dimensions(width, height)
    {
        let _ = presenter.set_motion(render::current_window_motion(app));
        sync_animation_timers(hwnd, app);
        update_diagnostic_title(hwnd, app);
        return;
    }
    render_current_frame(hwnd, app);
}

pub(super) fn render_current_frame(hwnd: HWND, app: &mut App) {
    if !app.bottom_mode
        && app.run_mode == bicktop_core::RunMode::Start
        && !crate::start_mode::is_visible()
    {
        set_liquid_live_timer(hwnd, false, 0);
        if let Some(presenter) = app.window_presenter.as_ref() {
            presenter.release_live_liquid();
        }
        sync_animation_timers(hwnd, app);
        return;
    }
    let adapted = current_adaptation(hwnd, app.settings.animation_refresh_mode);
    let sync_interval = if adapted.target_fps < adapted.monitor_hz {
        (adapted.monitor_hz / adapted.target_fps.max(30)).clamp(1, 4)
    } else {
        1
    };
    let min_capture_ms = if app.is_scrolling_active() {
        adapted.liquid_scroll_capture_ms
    } else if matches!(
        app.animation_kind,
        AnimationKind::StartOpen | AnimationKind::StartClose
    ) && app.animation_active()
    {
        adapted.liquid_motion_capture_ms
    } else {
        u64::from(adapted.liquid_live_poll_ms)
    };
    let fast_spectral = adapted.liquid_fast_spectral;
    let frame_start = Instant::now();
    let _ = app.poll_folder_results();
    let _ = app.poll_icon_results();
    let record_stats = app.needs_continuous_frames();
    let mut stats_backend = "wic";
    let mut stats_gpu = false;
    let mut stats_waitable = false;

    if app.bottom_mode {
        let mut desktop = std::mem::take(&mut app.desktop);
        let vsync = desktop.frame_latency_waitable_object().is_some();
        stats_waitable = vsync;
        if desktop.present_live(app, vsync).is_err() {
            crate::logging::event("desktop-frame.present.failed", &[]);
        }
        app.desktop = desktop;
        stats_backend = "desktop";
        stats_gpu = !render::frame_trace_enabled();
        app.motion_surface_clean = false;
    } else {
        let width = app.width.max(1) as u32;
        let height = app.height.max(1) as u32;
        let presenter_ready = ensure_window_presenter(hwnd, app, width, height).is_ok();
        let (gpu_window_motion, can_gpu_direct, vsync) =
            if presenter_ready && let Some(presenter) = app.window_presenter.as_ref() {
                stats_backend = presenter.strategy().label();
                let live_backdrop = !render::frame_trace_enabled()
                    && (presenter.supports_live_backdrop()
                        || (app.run_mode == bicktop_core::RunMode::Start
                            && presenter.supports_compositor_motion()));
                let gpu = !render::frame_trace_enabled() && presenter.supports_gpu_direct_render();
                let visible = (app.run_mode != bicktop_core::RunMode::Start
                    || crate::start_mode::is_visible())
                    && unsafe {
                        windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
                    };
                let has_waitable = presenter.frame_latency_waitable_object().is_some();
                stats_waitable = has_waitable;
                (live_backdrop, gpu, visible && has_waitable)
            } else {
                (false, false, false)
            };

        let mut presented_gpu = false;
        let material = system_material_parameters(app);
        if can_gpu_direct && let Some(mut presenter) = app.window_presenter.take() {
            if let Some(mat) = material.as_ref() {
                presenter.set_backdrop_material(mat);
            }
            let present_sync = if vsync { sync_interval } else { 0 };
            let mut model = render::build_live_model(app, gpu_window_motion);
            let res =
                presenter.present_live_gpu(&mut model, present_sync, min_capture_ms, fast_spectral);
            drop(model);
            match res {
                Ok(()) => {
                    if vsync {
                        LAST_VSYNC_PRESENT.set(Some(Instant::now()));
                    }
                    app.window_presenter = Some(presenter);
                    presented_gpu = true;
                    stats_gpu = true;
                    app.motion_surface_clean = gpu_window_motion;
                }
                Err(PresentError::DeviceLost) => {
                    drop(presenter);
                    if ensure_window_presenter(hwnd, app, width, height).is_ok()
                        && let Some(mut retry) = app.window_presenter.take()
                    {
                        if let Some(mat) = material.as_ref() {
                            retry.set_backdrop_material(mat);
                        }
                        let mut model = render::build_live_model(app, gpu_window_motion);
                        let retry_ok = retry.supports_gpu_direct_render()
                            && retry
                                .present_live_gpu(
                                    &mut model,
                                    present_sync,
                                    min_capture_ms,
                                    fast_spectral,
                                )
                                .is_ok();
                        drop(model);
                        app.window_presenter = Some(retry);
                        if retry_ok {
                            if vsync {
                                LAST_VSYNC_PRESENT.set(Some(Instant::now()));
                            }
                            presented_gpu = true;
                            stats_gpu = true;
                            app.motion_surface_clean = gpu_window_motion;
                        }
                    }
                }
                Err(PresentError::Other(_)) => {
                    app.window_presenter = Some(presenter);
                }
            }
        }

        if !presented_gpu {
            if let Some(frame) = render::Frame::render_live(app, gpu_window_motion) {
                let ok = present_window_frame(hwnd, app, &frame).is_ok();
                if !ok {
                    crate::logging::event("window-frame.present.failed", &[]);
                }
                app.motion_surface_clean = ok && gpu_window_motion;
                frame.recycle();
            } else {
                app.motion_surface_clean = false;
                crate::logging::event("frame.render.failed", &[]);
            }
        }
    }

    if record_stats {
        let now = Instant::now();
        let draw_ms = now.saturating_duration_since(frame_start).as_secs_f32() * 1000.0;
        frame_stats::record_frame(now, draw_ms, stats_backend, stats_gpu, stats_waitable);
    }
    sync_animation_timers(hwnd, app);
    update_diagnostic_title(hwnd, app);
}

pub(super) fn sync_animation_timers(hwnd: HWND, app: &mut App) {
    let now = Instant::now();
    let adapted = current_adaptation(hwnd, app.settings.animation_refresh_mode);
    if app.needs_continuous_frames() {
        set_liquid_live_timer(hwnd, false, 0);
        if SPARSE_TIMER_DEADLINE.get().is_some() {
            // SAFETY: The sparse timer belongs to this live window.
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_SPARSE) };
            SPARSE_TIMER_DEADLINE.set(None);
        }
        if waitable_vsync_handle(app).is_some() {
            // Hardware VSync waitable handle paces frames via MsgWaitForMultipleObjectsEx.
            if app.timer_animation_running {
                let _ = unsafe { KillTimer(Some(hwnd), TIMER_ANIMATION) };
                app.timer_animation_running = false;
                ANIMATION_TIMER_INTERVAL_MS.set(0);
                set_high_res_timer(false);
            }
            return;
        }
        let interval = adapted.fallback_timer_ms;
        if !app.timer_animation_running || ANIMATION_TIMER_INTERVAL_MS.get() != interval {
            // SAFETY: hwnd is live for the duration of the message loop.
            let timer = unsafe { SetTimer(Some(hwnd), TIMER_ANIMATION, interval, None) };
            app.timer_animation_running = timer != 0;
            ANIMATION_TIMER_INTERVAL_MS.set(if timer != 0 { interval } else { 0 });
            set_high_res_timer(app.timer_animation_running);
        }
        return;
    }

    frame_stats::flush_if_active("idle", adapted.monitor_hz);
    set_liquid_live_timer(
        hwnd,
        is_live_liquid_glass_active(app),
        adapted.liquid_live_poll_ms,
    );
    let _ = app.catch_up_wall_clock(now);
    if app.timer_animation_running {
        // SAFETY: The animation timer belongs to this live window.
        let _ = unsafe { KillTimer(Some(hwnd), TIMER_ANIMATION) };
        app.timer_animation_running = false;
        ANIMATION_TIMER_INTERVAL_MS.set(0);
        set_high_res_timer(false);
    }
    if !app.animation_active() {
        app.animation_kind = AnimationKind::None;
    }

    let Some(delay_ms) = app.next_sparse_wake_ms() else {
        if SPARSE_TIMER_DEADLINE.get().is_some() {
            // SAFETY: The sparse timer belongs to this live window.
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_SPARSE) };
            SPARSE_TIMER_DEADLINE.set(None);
        }
        return;
    };
    let interval_ms = clamp_timer_interval_ms(delay_ms);
    let candidate = now + Duration::from_millis(u64::from(interval_ms));
    let current = SPARSE_TIMER_DEADLINE.get();
    if should_reschedule_sparse(current, candidate) {
        // SAFETY: hwnd is live and this timer id is owned by the window.
        let timer = unsafe { SetTimer(Some(hwnd), TIMER_SPARSE, interval_ms, None) };
        SPARSE_TIMER_DEADLINE.set((timer != 0).then_some(candidate));
    }
}
