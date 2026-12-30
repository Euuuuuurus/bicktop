use super::*;

pub fn run() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let _ole = OleGuard::new();
    let mode_override = cli_run_mode()?;
    let singleton = crate::singleton::acquire(mode_override)?;
    let _singleton = match singleton {
        crate::singleton::SingletonResult::Forwarded => return Ok(()),
        crate::singleton::SingletonResult::Primary(guard) => guard,
    };
    let store = SettingsStore::new(settings_path());
    let loaded = match store.load() {
        Ok(loaded) => loaded,
        Err(error) => bicktop_core::LoadOutcome {
            settings: Settings::default(),
            recovered: true,
            warning: Some(format!("读取设置失败，已使用默认值：{error}")),
            field_errors: Vec::new(),
        },
    };
    let effective_mode = mode_override.unwrap_or(loaded.settings.run_mode);
    let requested_windowed = std::env::args().any(|argument| argument == "--windowed");
    let requested_embedded = !requested_windowed && effective_mode != bicktop_core::RunMode::Start;

    // Per-monitor v2 awareness is opt-in; handle unavailable contexts by
    // falling back to the manifest / system default rather than failing startup.
    // SAFETY: DPI awareness has no pointer preconditions; failure is handled by fallback.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let (arrow, hand, sizeall) = class_cursors();
    CURSORS.set(Some(CursorSet {
        arrow,
        hand,
        sizeall,
    }));

    // SAFETY: Requesting the current process module requires no pointer input.
    let instance_module = unsafe { GetModuleHandleW(None) }?;
    let instance = HINSTANCE(instance_module.0);
    let icon_size = unsafe { GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXICON) }
        .max(32) as u32;
    let icon_sm_size =
        unsafe { GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXSMICON) }.max(16)
            as u32;
    let app_icon = crate::logo::create_app_icon(icon_size).unwrap_or_default();
    let app_icon_sm = crate::logo::create_app_icon(icon_sm_size).unwrap_or_default();
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: app_icon,
        hCursor: arrow,
        hbrBackground: Default::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: WINDOW_CLASS,
        hIconSm: app_icon_sm,
    };
    // SAFETY: The class descriptor points at static UTF-16 strings and the
    // callback has the required extern "system" ABI.
    let atom = unsafe { RegisterClassExW(&class) };
    if atom == 0 {
        return Err(Box::new(Error::from_thread()));
    }

    let mut initial = Box::new(App::new(
        HWND::default(),
        store,
        loaded,
        requested_embedded,
        mode_override,
    ));
    if let Err(error) =
        crate::startup_registry::sync_launch_on_startup(initial.settings.launch_on_startup)
    {
        initial.status_text = error;
        initial.status_is_error = true;
    }
    if let Err(error) =
        crate::context_menu_registry::sync_context_menu(initial.settings.context_menu_scope)
    {
        initial.status_text = error;
        initial.status_is_error = true;
    }
    let app_pointer_raw = (&mut *initial) as *mut App;

    let (x, y, width, height) = initial_window_bounds(false);
    // Start hidden. Embedded mode is mounted into the desktop only after the
    // HWND, COM apartment, and D3D presentation path are ready, avoiding a
    // visible top-level flash.
    let starts_popup = initial.run_mode == bicktop_core::RunMode::Start;
    let style = if requested_embedded || starts_popup {
        WS_POPUP
    } else {
        WS_OVERLAPPEDWINDOW
    };
    let ex_style = if starts_popup {
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP
    } else if requested_embedded {
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
    } else {
        WINDOW_EX_STYLE(0)
    };

    // SAFETY: `initial` is boxed, stays at a stable address for the entire
    // message loop, and is passed to WM_CREATE through lpCreateParams.
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            WINDOW_CLASS,
            w!("Bicktop"),
            style,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance),
            Some(app_pointer_raw.cast::<c_void>()),
        )
    }?;
    _singleton.attach_window(hwnd)?;
    tray::sync_tray_visibility(hwnd, !initial.settings.hide_tray_icon);
    taskbar_host::sync_taskbar_host(hwnd, &initial.settings);
    if !initial.settings.onboarding_completed && !cfg!(test) {
        let _ = crate::ui::onboarding::open(hwnd, initial.settings.clone(), initial.store.clone());
    } else if !cfg!(test) && crate::updater::should_show_post_update_whats_new(&initial.settings) {
        let _ = crate::ui::update_dialog::open_whats_new(
            hwnd,
            initial.settings.clone(),
            initial.store.clone(),
            false,
        );
    } else if !cfg!(test)
        && initial.settings.onboarding_completed
        && !initial.settings.show_changelog_after_update
        && crate::updater::has_unseen_update_version(&initial.settings)
    {
        initial.settings.last_seen_version = crate::updater::CURRENT_VERSION.to_owned();
        crate::updater::clear_pending_changelog();
        let _ = initial.store.save(&initial.settings);
    }

    match RegisteredDropTarget::register(hwnd, Arc::clone(&initial.drop_region)) {
        Ok(target) => initial.drop_target = Some(target),
        Err(error) => {
            eprintln!("启用桌面文件拖入失败：{error}");
            initial.status_text =
                format!("{}  ·  无法启用桌面文件拖入：{error}", initial.status_text);
            initial.status_is_error = true;
        }
    }

    if starts_popup {
        // SAFETY: hwnd is live and starts hidden until the backup hotkey or Win hook summons it.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        let _ = initial.refresh_background(true);
        let _ = render::Frame::render(&initial);
        crate::start_mode::activate(hwnd, &initial.settings)?;
        initial.start_window_insets = apply_start_window(hwnd, &initial.settings, false)?;
        initial.refresh_metrics();
    } else if requested_embedded {
        if let Err(error) = initial.desktop.attach(hwnd) {
            eprintln!("嵌入桌面失败：{error}");
            initial.bottom_mode = false;
            initial.status_text = format!("无法嵌入桌面，已打开普通窗口：{error}");
            initial.status_is_error = true;
            apply_windowed_window(hwnd);
        } else {
            initial.refresh_metrics();
            let _ = initial.refresh_background(true);
        }
    } else {
        apply_windowed_window(hwnd);
    }

    if !starts_popup {
        initial.begin_animation(AnimationKind::Startup, 280);
    }
    sync_animation_timers(hwnd, &mut initial);

    // SAFETY: hwnd is live for the whole message loop. UpdateWindow flushes
    // the first paint; the timer repairs host/z-order state and device loss.
    unsafe {
        let _ = UpdateWindow(hwnd);
        let _ = SetTimer(Some(hwnd), TIMER_MAINTAIN_DESKTOP, 4000, None);
        let _ = SetTimer(Some(hwnd), TIMER_SETTINGS_WATCH, 250, None);
        if initial.settings.auto_check_updates && !cfg!(test) {
            let _ = SetTimer(Some(hwnd), TIMER_AUTO_UPDATE, 4500, None);
        }
    }

    let mut message = MSG::default();
    update_diagnostic_title(hwnd, &initial);
    // SAFETY: Hardware-VSync message loop. When idle or hidden it blocks in
    // GetMessageW at 0% CPU; while animating on a visible waitable swap chain
    // it wakes at the monitor's exact refresh rate with zero input latency.
    'msg_loop: loop {
        while unsafe {
            windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
                &mut message,
                None,
                0,
                0,
                windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
            )
        }
        .as_bool()
        {
            if message.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                break 'msg_loop;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if let Some(waitable) = waitable_vsync_handle(&initial) {
            let handles = [waitable];
            let waited = unsafe {
                windows::Win32::UI::WindowsAndMessaging::MsgWaitForMultipleObjectsEx(
                    Some(&handles),
                    50,
                    windows::Win32::UI::WindowsAndMessaging::QS_ALLINPUT,
                    windows::Win32::UI::WindowsAndMessaging::MWMO_INPUTAVAILABLE,
                )
            };
            if waited == windows::Win32::Foundation::WAIT_OBJECT_0
                || waited == windows::Win32::Foundation::WAIT_TIMEOUT
            {
                while unsafe {
                    windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
                        &mut message,
                        None,
                        0,
                        0,
                        windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
                    )
                }
                .as_bool()
                {
                    if message.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                        break 'msg_loop;
                    }
                    unsafe {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                if initial.needs_continuous_frames() {
                    tick_vsync_animation_frame(hwnd, &mut initial);
                }
            }
        } else {
            let res = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
            if res <= 0 {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    // Restore app state one last time while `initial` is still alive; the
    // window has already been destroyed by WM_CLOSE in normal shutdown.
    crate::start_mode::deactivate();
    drop(initial);
    let _ = APP_TITLE;
    Ok(())
}

fn cli_run_mode() -> Result<Option<bicktop_core::RunMode>, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(index) = args.iter().position(|argument| argument == "--mode") else {
        return Ok(None);
    };
    let value = args
        .get(index + 1)
        .ok_or_else(|| "参数 --mode 缺少值".to_owned())?;
    bicktop_core::RunMode::parse(value)
        .map(Some)
        .ok_or_else(|| format!("未知运行模式：{value}（可用值：desktop-terminal、desktop、start）"))
}
