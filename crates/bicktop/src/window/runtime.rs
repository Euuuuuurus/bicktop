use super::*;

pub(super) static REDRAW_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) fn handle_hosted_settings_changed(hwnd: HWND, app: &mut App) {
    let active_settings = crate::app::settings_path();
    let active_tiles = crate::app::tiles_path();
    if app.store.path() != active_settings {
        app.store = SettingsStore::new(active_settings);
    }
    if app.tile_store.path() != active_tiles {
        app.tile_store = bicktop_core::TileBoardStore::new(active_tiles);
    }
    match app.store.load() {
        Ok(outcome) if outcome.settings != app.settings => {
            app.apply_external_settings(outcome.settings);
            if let Some(warning) = outcome.warning {
                app.status_text = warning;
                app.status_is_error = true;
            }
        }
        Ok(_) => {}
        Err(error) => {
            app.status_text = format!("重新读取设置失败：{error}");
            app.status_is_error = true;
        }
    }
    finalize_hosted_settings_change(hwnd, app);
    sync_animation_timers(hwnd, app);
    invalidate(hwnd);
}

pub(super) fn destroy_application(hwnd: HWND, app: &mut App) {
    aux_dialogs::close_all();
    taskbar_host::destroy_taskbar_host();
    crate::ui::settings_window::destroy_all();
    tray::remove_tray(hwnd);
    shadow::destroy_shadow();
    // SAFETY: Every timer id was created for this live window and is cancelled exactly once.
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_MAINTAIN_DESKTOP);
        let _ = KillTimer(Some(hwnd), TIMER_ANIMATION);
        let _ = KillTimer(Some(hwnd), TIMER_SETTINGS);
        let _ = KillTimer(Some(hwnd), TIMER_TILES);
        let _ = KillTimer(Some(hwnd), TIMER_SPARSE);
        let _ = KillTimer(Some(hwnd), TIMER_SETTINGS_WATCH);
    }
    app.timer_animation_running = false;
    set_high_res_timer(false);
    SPARSE_TIMER_DEADLINE.set(None);
    if let Some(mut target) = app.drop_target.take() {
        target.revoke();
    }
    app.desktop.release();
    app.window_presenter = None;
    app.persist_pending();
    // SAFETY: Posts WM_QUIT to this GUI thread's queue.
    unsafe {
        PostQuitMessage(0);
    }
}

pub(super) fn toggle_window_mode(hwnd: HWND, app: &mut App) {
    if app.bottom_mode {
        app.desktop.detach(hwnd);
        app.window_presenter = None;
        app.bottom_mode = false;
        app.status_is_error = false;
        app.clear_regular_status();
        apply_windowed_window(hwnd);
    } else {
        // Drop the HWND-bound swap chain before reparenting into Explorer.
        app.window_presenter = None;
        match app.desktop.attach(hwnd) {
            Ok(()) => {
                app.bottom_mode = true;
                app.status_is_error = false;
                app.clear_regular_status();
            }
            Err(error) => {
                eprintln!("切换嵌入桌面模式失败：{error}");
                app.bottom_mode = false;
                app.status_text = format!("无法嵌入桌面，保留普通窗口：{error}");
                app.status_is_error = true;
                apply_windowed_window(hwnd);
            }
        }
    }
    app.refresh_metrics();
}

pub(super) fn apply_windowed_window(hwnd: HWND) {
    let style = (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize;
    // SAFETY: hwnd is the live application window owned by this UI thread.
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, 0);
    }

    let (x, y, width, height) = initial_window_bounds(false);
    // SAFETY: The new style matches WS_OVERLAPPEDWINDOW bounds. SWP_SHOWWINDOW
    // sets WS_VISIBLE directly, avoiding the first-call STARTUPINFO override
    // that applies when ShowWindow is invoked for a freshly launched process.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_FRAMECHANGED | SWP_NOZORDER | SWP_SHOWWINDOW,
        );
        let _ = SetForegroundWindow(hwnd);
    }
}

pub(super) fn apply_start_window(
    hwnd: HWND,
    settings: &Settings,
    show: bool,
) -> Result<(), String> {
    let mut work = RECT::default();
    // SAFETY: work is a valid RECT out pointer and the UI thread owns hwnd.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SystemParametersInfoW(
            windows::Win32::UI::WindowsAndMessaging::SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast()),
            Default::default(),
        )
    }
    .map_err(|error| format!("读取主显示器工作区失败：{error}"))?;
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
    let (width, height) = if settings.start_fullscreen {
        (work.right - work.left, work.bottom - work.top)
    } else {
        (
            (settings.start_width_dip * scale).round() as i32,
            (settings.start_height_dip * scale).round() as i32,
        )
    };
    let (width, height) = (width.max(1), height.max(1));
    let x = match settings.start_anchor {
        bicktop_core::StartAnchor::BottomLeft => work.left,
        bicktop_core::StartAnchor::BottomCenter => work.left + (work.right - work.left - width) / 2,
    };
    let y = work.bottom - height;
    // SAFETY: hwnd is live and these scalar bounds/styles are valid UI-thread updates.
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP.0 as isize);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            (WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP).0 as isize,
        );
    }
    let corner = windows::Win32::Graphics::Dwm::DWMWCP_DONOTROUND;
    // SAFETY: corner is a valid preference value for the live start window.
    let _ = unsafe {
        windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner as *const windows::Win32::Graphics::Dwm::DWM_WINDOW_CORNER_PREFERENCE).cast(),
            size_of_val(&corner) as u32,
        )
    };
    let flags = SWP_FRAMECHANGED
        | SWP_NOACTIVATE
        | if show {
            windows::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW
        } else {
            Default::default()
        };
    // SAFETY: hwnd is live; the bounds are clamped to the primary work area.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(windows::Win32::UI::WindowsAndMessaging::HWND_TOPMOST),
            x,
            y,
            width,
            height,
            flags,
        )
    }
    .map_err(|error| format!("设置开始模式弹出窗口边界失败：{error}"))
}

pub(super) fn show_start_popup(hwnd: HWND, app: &mut App) {
    app.start_hide_delay_elapsed_ms = None;
    app.start_hide_requested = false;
    // Position the still-hidden popup first so the screen capture selects the
    // exact pixels underneath it, including composed and layered windows.
    if apply_start_window(hwnd, &app.settings, false).is_err() {
        crate::logging::event("start-window.show.failed", &[]);
        return;
    }
    app.refresh_metrics();
    crate::start_mode::begin_show();
    app.windows_search_pending = false;
    app.motion_surface_clean = false;
    // Pre-warm Direct2D, DirectComposition presenter, backdrop material, and icons
    // at t = 0 while hidden so cold working-set paging never eats into the timeline.
    app.begin_animation(AnimationKind::StartOpen, 260);
    render_current_frame(hwnd, app);
    // SAFETY: hwnd is live and is an owned top-level start popup.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        if SetForegroundWindow(hwnd).as_bool() {
            crate::start_mode::confirm_foreground();
        } else {
            let flash = windows::Win32::UI::WindowsAndMessaging::FLASHWINFO {
                cbSize: std::mem::size_of::<windows::Win32::UI::WindowsAndMessaging::FLASHWINFO>()
                    as u32,
                hwnd,
                dwFlags: windows::Win32::UI::WindowsAndMessaging::FLASHW_ALL
                    | windows::Win32::UI::WindowsAndMessaging::FLASHW_TIMERNOFG,
                uCount: 2,
                dwTimeout: 0,
            };
            let _ = windows::Win32::UI::WindowsAndMessaging::FlashWindowEx(&flash);
            crate::logging::event("start-window.foreground.failed", &[]);
        }
    }
    shadow::sync_shadow(
        hwnd,
        true,
        app.settings.window_shadow,
        app.settings.start_fullscreen,
        app.settings.panel_radius_dip,
    );
    // Start the entrance clock ONLY after ShowWindow/SetForegroundWindow/shadow finish.
    app.begin_animation(AnimationKind::StartOpen, 260);
    update_diagnostic_title(hwnd, app);
    sync_animation_timers(hwnd, app);
}

pub(super) fn hide_start_popup(hwnd: HWND, app: &mut App) {
    app.start_hide_delay_elapsed_ms = None;
    if !crate::start_mode::is_visible() {
        return;
    }
    if crate::start_mode::cancel_hide_for_refresh() {
        app.begin_animation(AnimationKind::StartOpen, 260);
    } else {
        shadow::hide_shadow();
        crate::start_mode::begin_hide();
        app.begin_animation(AnimationKind::StartClose, 190);
    }
    if !app.animation_active() {
        finish_start_exit_if_ready(hwnd, app);
    }
    sync_animation_timers(hwnd, app);
    // Preserve motion_surface_clean so StartClose immediately runs the GPU fast path.
    let was_clean = app.motion_surface_clean;
    invalidate(hwnd);
    app.motion_surface_clean = was_clean;
}

pub(super) fn toggle_start_popup(hwnd: HWND, app: &mut App) {
    if crate::start_mode::is_visible() && !crate::start_mode::is_exit_pending() {
        hide_start_popup(hwnd, app);
    } else {
        show_start_popup(hwnd, app);
    }
}

pub(super) fn finish_start_exit_if_ready(hwnd: HWND, app: &mut App) {
    if app.run_mode != bicktop_core::RunMode::Start {
        return;
    }
    if crate::start_mode::take_collapse_request()
        && crate::start_mode::is_visible()
        && !crate::start_mode::is_exit_pending()
    {
        hide_start_popup(hwnd, app);
    }
    if crate::start_mode::is_exit_pending() && !app.animation_active() {
        shadow::hide_shadow();
        // SAFETY: hwnd is the owned start popup and is still live.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        crate::start_mode::finish_hide();
        let _ = app.close_nav_panel();
        if app.windows_search_pending {
            app.windows_search_pending = false;
            crate::start_mode::launch_windows_start_search();
        }
        update_diagnostic_title(hwnd, app);
    }
}

pub(super) fn start_popup_hit_test(hwnd: HWND, lparam: LPARAM) -> LRESULT {
    let x = (lparam.0 & 0xffff) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
    let mut bounds = RECT::default();
    // SAFETY: bounds is a valid out pointer and hwnd is live.
    if unsafe { GetWindowRect(hwnd, &mut bounds) }.is_err() {
        return LRESULT(HTCLIENT as isize);
    }
    let grip = 10_i32;
    if x >= bounds.right - grip && y <= bounds.top + grip {
        LRESULT(HTTOPRIGHT as isize)
    } else if y <= bounds.top + grip {
        LRESULT(HTTOP as isize)
    } else if x >= bounds.right - grip {
        LRESULT(HTRIGHT as isize)
    } else {
        LRESULT(HTCLIENT as isize)
    }
}

pub(super) fn persist_start_popup_size(hwnd: HWND, app: &mut App) {
    let mut bounds = RECT::default();
    // SAFETY: bounds is a valid out pointer and hwnd is live.
    if unsafe { GetWindowRect(hwnd, &mut bounds) }.is_err() {
        return;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
    let width = (bounds.right - bounds.left) as f32 / scale;
    let height = (bounds.bottom - bounds.top) as f32 / scale;
    let (width, height) = bicktop_core::clamp_start_size(width, height);
    app.settings.start_width_dip = width;
    app.settings.start_height_dip = height;
    app.persist_settings();
}

pub(super) fn finalize_hosted_settings_change(hwnd: HWND, app: &mut App) {
    if let Err(error) =
        crate::startup_registry::sync_launch_on_startup(app.settings.launch_on_startup)
    {
        app.status_text = error;
        app.status_is_error = true;
    }
    if let Err(error) =
        crate::context_menu_registry::sync_context_menu(app.settings.context_menu_enabled)
    {
        app.status_text = error;
        app.status_is_error = true;
    }
    tray::sync_tray_visibility(hwnd, !app.settings.hide_tray_icon);
    taskbar_host::sync_taskbar_host(hwnd, &app.settings);
    if app.launch_mode_override.is_none() && app.run_mode != app.settings.run_mode {
        let _ = switch_run_mode(hwnd, app, app.settings.run_mode);
    } else if app.run_mode == bicktop_core::RunMode::Start {
        let _ = app.refresh_background(true);
        crate::start_mode::maintain(hwnd, &app.settings);
        shadow::sync_shadow(
            hwnd,
            crate::start_mode::is_visible() && !crate::start_mode::is_exit_pending(),
            app.settings.window_shadow,
            app.settings.start_fullscreen,
            app.settings.panel_radius_dip,
        );
    }
}

pub(super) fn switch_run_mode(
    hwnd: HWND,
    app: &mut App,
    requested: bicktop_core::RunMode,
) -> Result<(), String> {
    let previous = app.run_mode;
    if previous == requested {
        return Ok(());
    }
    // Strict order: input hooks/hotkeys, old HWND host, new host, wallpaper cache.
    crate::start_mode::deactivate();
    app.window_presenter = None;
    if app.bottom_mode {
        app.desktop.detach(hwnd);
        app.bottom_mode = false;
    }
    let result = match requested {
        bicktop_core::RunMode::Desktop => app
            .desktop
            .attach(hwnd)
            .map(|()| {
                app.bottom_mode = true;
            })
            .map_err(|error| format!("创建桌面宿主失败：{error}")),
        bicktop_core::RunMode::Start => {
            // SAFETY: hwnd is live and remains owned while its host is rebuilt.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            apply_start_window(hwnd, &app.settings, false)
                .and_then(|()| crate::start_mode::activate(hwnd, &app.settings))
        }
    };
    if let Err(error) = result {
        app.run_mode = previous;
        app.window_presenter = None;
        app.bottom_mode = false;
        let _ = match previous {
            bicktop_core::RunMode::Desktop => app.desktop.attach(hwnd).map(|()| {
                app.bottom_mode = true;
            }),
            bicktop_core::RunMode::Start => apply_start_window(hwnd, &app.settings, false)
                .and_then(|()| crate::start_mode::activate(hwnd, &app.settings)),
        };
        app.status_text = format!("切换运行模式失败，已回滚到 {}：{error}", previous.label());
        app.status_is_error = true;
        app.refresh_metrics();
        return Err(error);
    }
    app.run_mode = requested;
    app.wallpaper = crate::app::WallpaperCache::default();
    let _ = app.refresh_background(true);
    app.refresh_metrics();
    app.status_is_error = false;
    app.status_text.clear();
    update_diagnostic_title(hwnd, app);
    invalidate(hwnd);
    Ok(())
}
pub(super) fn maintain_embedded_mode(hwnd: HWND, app: &mut App) {
    if app.desktop.maintain(hwnd).is_err() {
        app.desktop.detach(hwnd);
        app.window_presenter = None;
        app.bottom_mode = false;
        crate::logging::event("desktop-host.changed", &[]);
        apply_windowed_window(hwnd);
        app.refresh_metrics();
        invalidate(hwnd);
    }
}

pub(super) fn paint_window(hwnd: HWND, app: &mut App) {
    // SAFETY: WM_PAINT owns the update region. BeginPaint and EndPaint are
    // kept paired on every path so the update region is always validated.
    let mut paint_struct = PAINTSTRUCT::default();
    // SAFETY: WM_PAINT supplies a live HWND and paint_struct is a valid out pointer.
    let _window_dc = unsafe { BeginPaint(hwnd, &mut paint_struct) };

    render_current_frame(hwnd, app);

    // SAFETY: Matches BeginPaint above.
    unsafe {
        let _ = EndPaint(hwnd, &paint_struct);
    }
}

pub(super) fn render_animation_frame(hwnd: HWND, app: &mut App) {
    let changed_async = app.poll_folder_results() > 0 || app.poll_icon_results() > 0;
    if changed_async {
        app.motion_surface_clean = false;
    }
    let width = app.width.max(1) as u32;
    let height = app.height.max(1) as u32;
    if app.motion_surface_clean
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
    let _ = app.poll_folder_results();
    let _ = app.poll_icon_results();
    sync_animation_timers(hwnd, app);
    if app.bottom_mode {
        if let Some(frame) = render::Frame::render_live(app, false) {
            if app.desktop.present_frame(&frame).is_err() {
                crate::logging::event("desktop-frame.present.failed", &[]);
            }
            frame.recycle();
        } else {
            crate::logging::event("frame.render.failed", &[]);
        }
        app.motion_surface_clean = false;
    } else {
        let width = app.width.max(1) as u32;
        let height = app.height.max(1) as u32;
        let gpu_window_motion = match ensure_window_presenter(hwnd, app, width, height) {
            Ok(()) => {
                app.uses_system_material()
                    && !render::frame_trace_enabled()
                    && app
                        .window_presenter
                        .as_ref()
                        .is_some_and(Presenter::supports_live_backdrop)
            }
            Err(_) => false,
        };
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
    update_diagnostic_title(hwnd, app);
}

fn ensure_window_presenter(
    hwnd: HWND,
    app: &mut App,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let strategy_mismatch = app
        .window_presenter
        .as_ref()
        .is_none_or(|presenter| app.uses_system_material() && !presenter.supports_live_backdrop());
    let mut needs_recreate = strategy_mismatch;
    if !needs_recreate
        && let Some(presenter) = app.window_presenter.as_mut()
        && !presenter.matches_dimensions(width, height)
        && presenter.resize(width, height).is_err()
    {
        needs_recreate = true;
    }
    if needs_recreate {
        app.window_presenter = None;
        let presenter = if app.run_mode == bicktop_core::RunMode::Start {
            Presenter::create_transparent(hwnd, width, height, system_material_parameters(app))
        } else {
            Presenter::create(hwnd, width, height)
        }
        .map_err(|error| format!("创建窗口呈现器失败：{error}"))?;
        app.window_presenter = Some(presenter);
    }
    Ok(())
}

pub(super) fn present_window_frame(
    hwnd: HWND,
    app: &mut App,
    frame: &render::Frame,
) -> Result<(), String> {
    ensure_window_presenter(hwnd, app, frame.width(), frame.height())?;

    if let (Some(presenter), Some((sigma, refraction, corner_radius_px))) = (
        app.window_presenter.as_ref(),
        system_material_parameters(app),
    ) {
        presenter.set_backdrop_material(sigma, refraction, corner_radius_px);
    }

    let first = app
        .window_presenter
        .as_ref()
        .expect("window presenter was created above")
        .present(frame);
    match first {
        Ok(()) => Ok(()),
        Err(PresentError::Other(error)) => {
            app.window_presenter = None;
            Err(format!("窗口呈现失败：{error}"))
        }
        Err(PresentError::DeviceLost) => {
            app.window_presenter = None;
            let presenter = if app.run_mode == bicktop_core::RunMode::Start {
                Presenter::create_transparent(
                    hwnd,
                    frame.width(),
                    frame.height(),
                    system_material_parameters(app),
                )
            } else {
                Presenter::create(hwnd, frame.width(), frame.height())
            }
            .map_err(|error| format!("图形设备丢失，重新创建窗口呈现器失败：{error}"))?;
            app.window_presenter = Some(presenter);
            match app
                .window_presenter
                .as_ref()
                .expect("retry window presenter was created above")
                .present(frame)
            {
                Ok(()) => Ok(()),
                Err(PresentError::DeviceLost) => {
                    app.window_presenter = None;
                    Err("图形设备丢失，窗口呈现重试仍失败".to_owned())
                }
                Err(PresentError::Other(error)) => {
                    app.window_presenter = None;
                    Err(format!("图形设备恢复后的窗口呈现失败：{error}"))
                }
            }
        }
    }
}

fn system_material_parameters(app: &App) -> Option<(f32, f32, f32)> {
    let scale = app.scale.max(0.75);
    app.uses_system_material()
        .then(|| match app.settings.background_effect {
            bicktop_core::BackgroundEffect::Liquid => (
                8.0 * scale,
                app.settings.refraction_strength.max(0.0),
                bicktop_core::DEFAULT_LIQUID_GLASS_RADIUS_DIP * scale,
            ),
            _ => {
                let radius = if app.settings.start_fullscreen {
                    0.0
                } else {
                    app.settings.panel_radius_dip.max(0.0) * scale
                };
                (app.settings.blur_sigma.max(0.0) * scale, 0.0, radius)
            }
        })
}

pub(super) fn sync_animation_timers(hwnd: HWND, app: &mut App) {
    let now = Instant::now();
    if app.needs_continuous_frames() {
        if SPARSE_TIMER_DEADLINE.get().is_some() {
            // SAFETY: The sparse timer belongs to this live window.
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_SPARSE) };
            SPARSE_TIMER_DEADLINE.set(None);
        }
        if !app.timer_animation_running {
            // SAFETY: hwnd is live for the duration of the message loop.
            let timer = unsafe { SetTimer(Some(hwnd), TIMER_ANIMATION, ANIMATION_FRAME_MS, None) };
            app.timer_animation_running = timer != 0;
            set_high_res_timer(app.timer_animation_running);
        }
        return;
    }

    let _ = app.catch_up_wall_clock(now);
    if app.timer_animation_running {
        // SAFETY: The animation timer belongs to this live window.
        let _ = unsafe { KillTimer(Some(hwnd), TIMER_ANIMATION) };
        app.timer_animation_running = false;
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

pub(super) fn schedule_settings_persist(hwnd: HWND) {
    // SAFETY: Reusing this timer id resets the debounce window on each drag.
    let _ = unsafe { SetTimer(Some(hwnd), TIMER_SETTINGS, SETTINGS_DEBOUNCE_MS, None) };
}

pub(super) fn schedule_tiles_persist(hwnd: HWND) {
    // SAFETY: Reusing this timer id keeps the latest tile mutation in the debounce window.
    let _ = unsafe { SetTimer(Some(hwnd), TIMER_TILES, TILES_DEBOUNCE_MS, None) };
}

pub(super) fn schedule_pending_persist(hwnd: HWND, app: &App) {
    if app.settings_pending {
        schedule_settings_persist(hwnd);
    }
    if app.tiles_pending {
        schedule_tiles_persist(hwnd);
    }
}

pub(super) fn consume_settings_open_request(hwnd: HWND, app: &mut App) {
    if !app.settings_open_requested {
        return;
    }
    app.settings_open_requested = false;
    if let Err(error) =
        crate::ui::settings_window::open_or_activate(hwnd, app.settings.clone(), app.store.clone())
    {
        app.status_text = format!("无法打开设置窗口：{error}");
        app.status_is_error = true;
    }
}

pub(super) fn consume_start_hide_request(hwnd: HWND, app: &mut App) {
    if app.start_hide_requested {
        app.start_hide_requested = false;
        if app.run_mode == bicktop_core::RunMode::Start && !app.import_mode {
            hide_start_popup(hwnd, app);
        }
    }
}

pub(super) fn consume_windows_search_request(hwnd: HWND, app: &mut App) {
    if !app.windows_search_pending {
        return;
    }
    if app.run_mode == bicktop_core::RunMode::Start {
        if crate::start_mode::is_visible() {
            if !crate::start_mode::is_exit_pending() {
                hide_start_popup(hwnd, app);
            }
            if !app.animation_active() && !crate::start_mode::is_visible() {
                app.windows_search_pending = false;
                crate::start_mode::launch_windows_start_search();
            }
        } else {
            app.windows_search_pending = false;
            crate::start_mode::launch_windows_start_search();
        }
    } else {
        app.windows_search_pending = false;
        crate::start_mode::launch_windows_start_search();
    }
}

pub(super) fn handle_copy_data(hwnd: HWND, app: &mut App, lparam: LPARAM) -> LRESULT {
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    if lparam.0 == 0 {
        return LRESULT(0);
    }
    // SAFETY: WM_COPYDATA guarantees lparam points to a valid COPYDATASTRUCT for the call.
    let cds = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
    if cds.dwData != crate::singleton::COPYDATA_ADD_TILE || cds.lpData.is_null() || cds.cbData == 0
    {
        return LRESULT(0);
    }
    // SAFETY: `lpData` stays valid for `cbData` bytes during synchronous WM_COPYDATA.
    let bytes = unsafe { std::slice::from_raw_parts(cds.lpData.cast::<u8>(), cds.cbData as usize) };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return LRESULT(0);
    };
    let path = std::path::PathBuf::from(text);
    let _ = app.import_dropped_paths(vec![path]);
    app.status_text = "已添加磁贴".to_owned();
    app.status_is_error = false;
    schedule_pending_persist(hwnd, app);
    sync_animation_timers(hwnd, app);
    invalidate(hwnd);
    LRESULT(1)
}

pub(super) fn invalidate(hwnd: HWND) {
    // SAFETY: Caller passes the live application window on the UI thread.
    if let Some(app) = unsafe { app_pointer(hwnd) } {
        // SAFETY: Pointer comes from HWND user data for the live UI thread.
        unsafe { (*app).motion_surface_clean = false };
    }
    // A no-redirection DirectComposition window has no reliable traditional
    // paint surface. Coalesce an explicit render request for that path; normal
    // windows keep the cheaper WM_PAINT route and avoid double frames.
    let no_redirection =
        unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
    if no_redirection {
        if !REDRAW_PENDING.swap(true, std::sync::atomic::Ordering::AcqRel)
            && unsafe { PostMessageW(Some(hwnd), WM_APP_REDRAW, WPARAM(0), LPARAM(0)) }.is_err()
        {
            REDRAW_PENDING.store(false, std::sync::atomic::Ordering::Release);
            // SAFETY: The live window still has a conventional fallback path.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        return;
    }
    // SAFETY: Invalidating a live window schedules WM_PAINT. The background is
    // painted by our double-buffered renderer, so erase is false.
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub(super) fn unpack_xy(lparam: LPARAM) -> (i32, i32) {
    let packed = lparam.0 as usize;
    let x = (packed & 0xffff) as u16 as i16 as i32;
    let y = ((packed >> 16) & 0xffff) as u16 as i16 as i32;
    (x, y)
}
