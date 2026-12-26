//! Non-invasive taskbar Start button host and taskbar appearance controller (Plan A).
//!
//! Zero DLL injection into `explorer.exe`:
//! - Hides the native `"Start"` Win32 child window when present so the real
//!   taskbar surface (including transparency/acrylic) shines straight through
//!   our transparent Direct2D layered overlay, and restores it cleanly on
//!   disable, switch to `NativeClickOnly`, or exit.
//! - Falls back to UI Automation (`StartButton`) or `TaskbarAl` on stock Win11
//!   XAML taskbars.
//! - Left-click summons Bicktop; right-click forwards native `Win+X`.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};

use bicktop_core::{Settings, TaskbarAppearance, TaskbarStartColorMode, TaskbarStartStyle};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HGDIOBJ,
    SelectObject,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumChildWindows, FindWindowW, GetClassNameW,
    GetWindowRect, HWND_TOPMOST, IsWindow, IsWindowVisible, KillTimer, PostMessageW,
    RegisterClassW, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetTimer,
    SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

use super::WM_APP_START_TOGGLE;
#[path = "taskbar_appearance.rs"]
mod taskbar_appearance;
#[path = "taskbar_backdrop.rs"]
pub(super) mod taskbar_backdrop;
#[path = "taskbar_tap.rs"]
mod taskbar_tap;
use super::taskbar_icon::{StartIconSpec, render_start_icon_bgra};
use taskbar_appearance::{
    apply_taskbar_appearance_policy, is_fullscreen_active, system_uses_light_taskbar,
    taskbar_is_left_aligned,
};
use taskbar_backdrop::{
    BackdropPatch, DetectedIconGeometry, build_seamless_backdrop, capture_screen_rect_bgra,
    detect_native_icon_geometry, fallback_icon_geometry, pill_bounds_for,
};

const OVERLAY_CLASS: PCWSTR = w!("Bicktop.TaskbarStartButton");
const WM_MOUSELEAVE_ID: u32 = 0x02A3;
pub(super) const TIMER_TASKBAR_HOST: usize = 7;
const TASKBAR_KEEPALIVE_MS: u32 = 250;

static FOUND_START_HWND: AtomicIsize = AtomicIsize::new(0);
static PREV_HIDDEN_START_HWND: AtomicIsize = AtomicIsize::new(0);

#[derive(Default)]
struct HostState {
    overlay: isize,
    main_hwnd: isize,
    hidden_start_hwnd: isize,
    overlay_visible: bool,
    hovered: bool,
    pressed: bool,
    tracking_leave: bool,
    last_rect: RECT,
    cached_tray_rect: RECT,
    cached_uia_rect: Option<RECT>,
    uia_poll_counter: u8,
    icon_geom: Option<DetectedIconGeometry>,
    cached_backdrop: Option<BackdropPatch>,
    last_spec: Option<StartIconSpec>,
    current_style: TaskbarStartStyle,
    current_color_mode: TaskbarStartColorMode,
    current_base_color: [u8; 3],
    current_accent: [u8; 3],
    current_light: bool,
    applied_appearance: TaskbarAppearance,
    class_registered: bool,
    timer_active: bool,
}

thread_local! {
    static HOST: RefCell<HostState> = RefCell::new(HostState::default());
}

fn resolve_icon_rgb(
    mode: TaskbarStartColorMode,
    base_color: [u8; 3],
    accent: [u8; 3],
    light_taskbar: bool,
    hovered: bool,
    pressed: bool,
) -> [u8; 3] {
    match mode {
        TaskbarStartColorMode::FollowTheme => accent,
        TaskbarStartColorMode::Custom => base_color,
        TaskbarStartColorMode::AutoMonochrome => {
            if hovered || pressed {
                accent
            } else if light_taskbar {
                [24, 26, 30]
            } else {
                [244, 246, 250]
            }
        }
    }
}

pub(super) fn sync_taskbar_host(main_hwnd: HWND, settings: &Settings) {
    let start_button_enabled = settings.taskbar_start_button_enabled;
    let appearance = settings.taskbar_appearance;
    let should_keepalive = start_button_enabled || appearance != TaskbarAppearance::System;
    sync_keepalive_timer(main_hwnd, should_keepalive);
    apply_taskbar_appearance(appearance);

    if !start_button_enabled || is_fullscreen_active() {
        taskbar_tap::sync_mouse_click_hook(false, main_hwnd, RECT::default());
        if let Some(tap) = taskbar_tap::find_tap_hwnd() {
            let _ = taskbar_tap::tap_restore(tap);
        }
        restore_hidden_start_hwnd();
        hide_overlay();
        return;
    }
    let Some((rect, tray_rect, start_child_hwnd)) = locate_start_button() else {
        taskbar_tap::sync_mouse_click_hook(false, main_hwnd, RECT::default());
        restore_hidden_start_hwnd();
        hide_overlay();
        return;
    };
    let mut rect = rect;
    if (rect.left - tray_rect.left).abs() <= 40 {
        rect.left = tray_rect.left;
        rect.top = tray_rect.top;
        rect.bottom = tray_rect.bottom;
    }
    let width = (rect.right - rect.left).max(1);
    let height = (rect.bottom - rect.top).max(1);
    if width < 16 || height < 16 {
        taskbar_tap::sync_mouse_click_hook(false, main_hwnd, RECT::default());
        restore_hidden_start_hwnd();
        hide_overlay();
        return;
    }

    let light = system_uses_light_taskbar();
    let accent = crate::render::resolved_accent_rgb(settings);
    let base_color = settings.taskbar_start_custom_color.channels();

    // Preferred path on Windows 11 XAML taskbars: true in-tree icon replacement
    // via bicktop_tap.dll + zero-overlay WH_MOUSE_LL click hook (zero flicker!).
    if start_child_hwnd == 0
        && let Some((tap_hwnd, hooked)) = taskbar_tap::ensure_tap_attached()
        && hooked
    {
        hide_overlay();
        let rgb = resolve_icon_rgb(
            settings.taskbar_start_color_mode,
            base_color,
            accent,
            light,
            false,
            false,
        );
        taskbar_tap::sync_tap_xaml(tap_hwnd, settings.taskbar_start_style, rgb);
        taskbar_tap::sync_mouse_click_hook(true, main_hwnd, rect);
        HOST.with(|s| s.borrow_mut().last_rect = rect);
        return;
    }
    taskbar_tap::sync_mouse_click_hook(false, main_hwnd, RECT::default());

    // Fallback: classic Win32 taskbar (hide native "Start" child) or overlay.
    let want_hide_native =
        settings.taskbar_start_style != TaskbarStartStyle::NativeClickOnly && start_child_hwnd != 0;
    let native_hidden = if want_hide_native {
        hide_native_start_hwnd(start_child_hwnd)
    } else {
        restore_hidden_start_hwnd();
        false
    };

    let overlay = ensure_overlay_window(main_hwnd);
    if overlay.0.is_null() {
        return;
    }

    let (rect_changed, had_geom, overlay_visible, hovered, pressed, prev_spec) = HOST.with(|s| {
        let h = s.borrow();
        (
            h.last_rect != rect,
            h.icon_geom.is_some(),
            h.overlay_visible,
            h.hovered,
            h.pressed,
            h.last_spec,
        )
    });

    let need_backdrop =
        !native_hidden && settings.taskbar_start_style != TaskbarStartStyle::NativeClickOnly;
    let (geom, backdrop_patch) = if need_backdrop {
        let need_detect = !had_geom || rect_changed;
        if need_detect {
            if overlay_visible {
                unsafe {
                    let _ = ShowWindow(overlay, SW_HIDE);
                }
                HOST.with(|s| s.borrow_mut().overlay_visible = false);
            }
            let screen = capture_screen_rect_bgra(rect);
            let detected = screen
                .as_deref()
                .map(|buf| {
                    detect_native_icon_geometry(buf, width as u32, height as u32, rect, tray_rect)
                })
                .unwrap_or_else(|| fallback_icon_geometry(rect, tray_rect));
            let pill = pill_bounds_for(detected, width as u32, height as u32);
            let patch = screen.as_deref().and_then(|buf| {
                build_seamless_backdrop(buf, width as u32, height as u32, detected, pill)
            });
            HOST.with(|s| {
                let mut h = s.borrow_mut();
                h.icon_geom = Some(detected);
                if patch.is_some() {
                    h.cached_backdrop = patch.clone();
                } else {
                    h.cached_backdrop = None;
                }
            });
            (detected, patch)
        } else {
            let existing_geom = HOST
                .with(|s| s.borrow().icon_geom)
                .unwrap_or_else(|| fallback_icon_geometry(rect, tray_rect));
            let patch = if !hovered && !pressed {
                let pill = pill_bounds_for(existing_geom, width as u32, height as u32);
                let fresh = capture_screen_rect_bgra(rect).and_then(|buf| {
                    build_seamless_backdrop(&buf, width as u32, height as u32, existing_geom, pill)
                });
                if let Some(p) = fresh {
                    HOST.with(|s| s.borrow_mut().cached_backdrop = Some(p.clone()));
                    Some(p)
                } else {
                    HOST.with(|s| s.borrow().cached_backdrop.clone())
                }
            } else {
                HOST.with(|s| s.borrow().cached_backdrop.clone())
            };
            (existing_geom, patch)
        }
    } else {
        HOST.with(|s| {
            let mut h = s.borrow_mut();
            h.cached_backdrop = None;
            h.icon_geom = None;
        });
        let classic = fallback_icon_geometry(rect, tray_rect);
        (classic, None)
    };

    let backdrop_sig = backdrop_patch.as_ref().map_or(0, |p| p.signature);
    let spec = StartIconSpec {
        width: width as u32,
        height: height as u32,
        style: settings.taskbar_start_style,
        color_rgb: resolve_icon_rgb(
            settings.taskbar_start_color_mode,
            base_color,
            accent,
            light,
            hovered,
            pressed,
        ),
        light_taskbar: light,
        hovered,
        pressed,
        icon_cx_10: (geom.cx * 10.0).round().clamp(0.0, u16::MAX as f32) as u16,
        icon_cy_10: (geom.cy * 10.0).round().clamp(0.0, u16::MAX as f32) as u16,
        icon_side_10: (geom.side * 10.0).round().clamp(0.0, u16::MAX as f32) as u16,
        backdrop_sig,
    };

    HOST.with(|slot| {
        let mut s = slot.borrow_mut();
        s.last_rect = rect;
        s.current_style = settings.taskbar_start_style;
        s.current_color_mode = settings.taskbar_start_color_mode;
        s.current_base_color = base_color;
        s.current_accent = accent;
        s.current_light = light;
    });

    if prev_spec != Some(spec) {
        HOST.with(|slot| slot.borrow_mut().last_spec = Some(spec));
        render_overlay(
            overlay,
            rect,
            spec,
            backdrop_patch.as_ref().map(|p| p.bgra.as_slice()),
        );
    }
    unsafe {
        let _ = SetWindowPos(
            overlay,
            Some(HWND_TOPMOST),
            rect.left,
            rect.top,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(overlay, SW_SHOWNOACTIVATE);
    }
    HOST.with(|s| s.borrow_mut().overlay_visible = true);
}

pub(super) fn destroy_taskbar_host() {
    taskbar_tap::sync_mouse_click_hook(false, HWND::default(), RECT::default());
    if let Some(tap) = taskbar_tap::find_tap_hwnd() {
        let _ = taskbar_tap::tap_restore(tap);
    }
    taskbar_tap::clear_cached_xaml();
    restore_hidden_start_hwnd();
    let (overlay, main_hwnd, timer_active) = HOST.with(|slot| {
        let mut state = slot.borrow_mut();
        let raw = state.overlay;
        let main = state.main_hwnd;
        let active = state.timer_active;
        state.overlay = 0;
        state.overlay_visible = false;
        state.hovered = false;
        state.pressed = false;
        state.tracking_leave = false;
        state.last_rect = RECT::default();
        state.cached_tray_rect = RECT::default();
        state.cached_uia_rect = None;
        state.uia_poll_counter = 0;
        state.icon_geom = None;
        state.cached_backdrop = None;
        state.last_spec = None;
        state.timer_active = false;
        (raw, main, active)
    });
    if timer_active && main_hwnd != 0 {
        unsafe {
            let _ = KillTimer(Some(HWND(main_hwnd as *mut c_void)), TIMER_TASKBAR_HOST);
        }
    }
    if overlay != 0 {
        unsafe {
            let _ = DestroyWindow(HWND(overlay as *mut c_void));
        }
    }
    apply_taskbar_appearance(TaskbarAppearance::System);
}

fn hide_native_start_hwnd(start_hwnd: isize) -> bool {
    let prev = HOST.with(|slot| slot.borrow().hidden_start_hwnd);
    if prev != 0 && prev != start_hwnd {
        restore_hidden_start_hwnd();
    }
    let hwnd = HWND(start_hwnd as *mut c_void);
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        HOST.with(|slot| slot.borrow_mut().hidden_start_hwnd = start_hwnd);
        return true;
    }
    false
}

fn restore_hidden_start_hwnd() {
    let raw = HOST.with(|slot| {
        let mut s = slot.borrow_mut();
        let h = s.hidden_start_hwnd;
        s.hidden_start_hwnd = 0;
        h
    });
    if raw != 0 {
        let hwnd = HWND(raw as *mut c_void);
        if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
        }
    }
}

fn sync_keepalive_timer(main_hwnd: HWND, active: bool) {
    if main_hwnd.0.is_null() {
        return;
    }
    let prev = HOST.with(|slot| {
        let mut state = slot.borrow_mut();
        state.main_hwnd = main_hwnd.0 as isize;
        let was = state.timer_active;
        state.timer_active = active;
        was
    });
    if active && !prev {
        unsafe {
            let _ = SetTimer(
                Some(main_hwnd),
                TIMER_TASKBAR_HOST,
                TASKBAR_KEEPALIVE_MS,
                None,
            );
        }
    } else if !active && prev {
        unsafe {
            let _ = KillTimer(Some(main_hwnd), TIMER_TASKBAR_HOST);
        }
    }
}

fn hide_overlay() {
    let overlay = HOST.with(|slot| {
        let mut s = slot.borrow_mut();
        s.overlay_visible = false;
        s.overlay
    });
    if overlay != 0 {
        unsafe {
            let _ = ShowWindow(HWND(overlay as *mut c_void), SW_HIDE);
        }
    }
}

fn ensure_overlay_window(main_hwnd: HWND) -> HWND {
    let existing = HOST.with(|slot| {
        let mut state = slot.borrow_mut();
        state.main_hwnd = main_hwnd.0 as isize;
        state.overlay
    });
    if existing != 0 {
        return HWND(existing as *mut c_void);
    }
    let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
        return HWND::default();
    };
    let hinst = HINSTANCE(module.0);
    let need_register = HOST.with(|slot| !slot.borrow().class_registered);
    if need_register {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinst,
            lpszClassName: OVERLAY_CLASS,
            ..WNDCLASSW::default()
        };
        unsafe { RegisterClassW(&wc) };
        HOST.with(|slot| slot.borrow_mut().class_registered = true);
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            OVERLAY_CLASS,
            w!(""),
            WS_POPUP,
            0,
            0,
            40,
            40,
            None,
            None,
            Some(hinst),
            None,
        )
    };
    match hwnd {
        Ok(hwnd) => {
            HOST.with(|slot| slot.borrow_mut().overlay = hwnd.0 as isize);
            hwnd
        }
        Err(_) => HWND::default(),
    }
}

fn repaint_from_state(hwnd: HWND) {
    let (rect, spec, backdrop) = HOST.with(|slot| {
        let mut s = slot.borrow_mut();
        let w = (s.last_rect.right - s.last_rect.left).max(1) as u32;
        let h = (s.last_rect.bottom - s.last_rect.top).max(1) as u32;
        let geom = s
            .icon_geom
            .unwrap_or_else(|| fallback_icon_geometry(s.last_rect, s.cached_tray_rect));
        let bg = s.cached_backdrop.as_ref().map(|p| p.bgra.clone());
        let bg_sig = s.cached_backdrop.as_ref().map_or(0, |p| p.signature);
        let spec = StartIconSpec {
            width: w,
            height: h,
            style: s.current_style,
            color_rgb: resolve_icon_rgb(
                s.current_color_mode,
                s.current_base_color,
                s.current_accent,
                s.current_light,
                s.hovered,
                s.pressed,
            ),
            light_taskbar: s.current_light,
            hovered: s.hovered,
            pressed: s.pressed,
            icon_cx_10: (geom.cx * 10.0).round().clamp(0.0, u16::MAX as f32) as u16,
            icon_cy_10: (geom.cy * 10.0).round().clamp(0.0, u16::MAX as f32) as u16,
            icon_side_10: (geom.side * 10.0).round().clamp(0.0, u16::MAX as f32) as u16,
            backdrop_sig: bg_sig,
        };
        s.last_spec = Some(spec);
        (s.last_rect, spec, bg)
    });
    render_overlay(hwnd, rect, spec, backdrop.as_deref());
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let need_paint = HOST.with(|slot| {
                let mut state = slot.borrow_mut();
                let was = state.hovered;
                state.hovered = true;
                if !state.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = unsafe { TrackMouseEvent(&mut tme) };
                    state.tracking_leave = true;
                }
                !was
            });
            if need_paint {
                repaint_from_state(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_ID => {
            HOST.with(|slot| {
                let mut state = slot.borrow_mut();
                state.hovered = false;
                state.pressed = false;
                state.tracking_leave = false;
            });
            repaint_from_state(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            HOST.with(|slot| slot.borrow_mut().pressed = true);
            repaint_from_state(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            HOST.with(|slot| slot.borrow_mut().pressed = false);
            repaint_from_state(hwnd);
            let main_hwnd = HOST.with(|slot| slot.borrow().main_hwnd);
            if main_hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(main_hwnd as *mut c_void)),
                        WM_APP_START_TOGGLE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            crate::start_mode::launch_windows_win_x();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn render_overlay(hwnd: HWND, rect: RECT, spec: StartIconSpec, backdrop: Option<&[u8]>) {
    let Ok(pixels) = render_start_icon_bgra(spec, backdrop) else {
        return;
    };
    let width = spec.width as i32;
    let height = spec.height as i32;
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let Ok(bitmap) =
        (unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) })
    else {
        unsafe {
            let _ = DeleteDC(dc);
        }
        return;
    };
    if !bits.is_null() {
        unsafe {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
        }
    }
    let prev = unsafe { SelectObject(dc, HGDIOBJ(bitmap.0)) };
    let dst = POINT {
        x: rect.left,
        y: rect.top,
    };
    let size = SIZE {
        cx: width,
        cy: height,
    };
    let src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        let _ = UpdateLayeredWindow(
            hwnd,
            None,
            Some(&dst),
            Some(&size),
            Some(dc),
            Some(&src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        let _ = SelectObject(dc, prev);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
    }
}

fn locate_start_button() -> Option<(RECT, RECT, isize)> {
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
    if tray.0.is_null() || !unsafe { IsWindowVisible(tray) }.as_bool() {
        return None;
    }
    let mut tray_rect = RECT::default();
    let _ = unsafe { GetWindowRect(tray, &mut tray_rect) };

    // 1. Classic Win32 child window ("Start") — only if visible (or hidden by us).
    // On Win11 XAML taskbars a legacy hidden dummy "Start" child still exists.
    let prev_hidden = HOST.with(|s| s.borrow().hidden_start_hwnd);
    PREV_HIDDEN_START_HWND.store(prev_hidden, Ordering::Release);
    FOUND_START_HWND.store(0, Ordering::Release);
    unsafe {
        let _ = EnumChildWindows(Some(tray), Some(find_start_child), LPARAM(0));
    }
    let found = FOUND_START_HWND.load(Ordering::Acquire);
    if found != 0 {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(HWND(found as *mut c_void), &mut rect) }.is_ok()
            && rect.right > rect.left
            && rect.bottom > rect.top
        {
            HOST.with(|s| s.borrow_mut().cached_tray_rect = tray_rect);
            return Some((rect, tray_rect, found));
        }
    }

    // 2. Windows 11 XAML taskbar UIA StartButton (cached and polled every ~2s).
    let (need_uia, cached) = HOST.with(|s| {
        let mut h = s.borrow_mut();
        let tray_moved = h.cached_tray_rect != tray_rect;
        if tray_moved {
            h.cached_tray_rect = tray_rect;
            h.cached_uia_rect = None;
            h.uia_poll_counter = 0;
        }
        let poll = tray_moved || h.cached_uia_rect.is_none() || h.uia_poll_counter == 0;
        h.uia_poll_counter = (h.uia_poll_counter + 1) % 8;
        (poll, h.cached_uia_rect)
    });
    let uia_rect = if need_uia {
        let fresh = locate_start_button_via_uia(tray);
        if let Some(r) = fresh {
            HOST.with(|s| s.borrow_mut().cached_uia_rect = Some(r));
        }
        fresh.or(cached)
    } else {
        cached
    };
    if let Some(rect) = uia_rect {
        return Some((rect, tray_rect, 0));
    }

    // 3. Alignment heuristic when TaskbarAl == 0 (left-aligned taskbar).
    if tray_rect.right > tray_rect.left && taskbar_is_left_aligned() {
        let h = (tray_rect.bottom - tray_rect.top).max(32);
        return Some((
            RECT {
                left: tray_rect.left,
                top: tray_rect.top,
                right: tray_rect.left + h,
                bottom: tray_rect.bottom,
            },
            tray_rect,
            0,
        ));
    }
    None
}

unsafe extern "system" fn find_start_child(hwnd: HWND, _lparam: LPARAM) -> BOOL {
    let mut buf = [0_u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len > 0 {
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if name.eq_ignore_ascii_case("Start") {
            let is_vis = unsafe { IsWindowVisible(hwnd) }.as_bool();
            let hidden_by_us = hwnd.0 as isize == PREV_HIDDEN_START_HWND.load(Ordering::Acquire);
            if is_vis || hidden_by_us {
                FOUND_START_HWND.store(hwnd.0 as isize, Ordering::Release);
                return BOOL(0);
            }
        }
    }
    BOOL(1)
}

fn locate_start_button_via_uia(tray: HWND) -> Option<RECT> {
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let element = unsafe { automation.ElementFromHandle(tray) }.ok()?;
    let cond = unsafe { automation.CreateTrueCondition() }.ok()?;
    let found = unsafe { element.FindAll(TreeScope_Descendants, &cond) }.ok()?;
    let count = unsafe { found.Length() }.ok()?;
    for i in 0..count.min(64) {
        let Ok(item) = (unsafe { found.GetElement(i) }) else {
            continue;
        };
        let auto_id = unsafe { item.CurrentAutomationId() }
            .map(|b| String::from_utf16_lossy(&b))
            .unwrap_or_default();
        let class_name = unsafe { item.CurrentClassName() }
            .map(|b| String::from_utf16_lossy(&b))
            .unwrap_or_default();
        if auto_id == "StartButton" || class_name.eq_ignore_ascii_case("Start") {
            let Ok(rect) = (unsafe { item.CurrentBoundingRectangle() }) else {
                continue;
            };
            if rect.right > rect.left && rect.bottom > rect.top {
                return Some(rect);
            }
        }
    }
    None
}

fn apply_taskbar_appearance(appearance: TaskbarAppearance) {
    let prev = HOST.with(|slot| slot.borrow().applied_appearance);
    if appearance == TaskbarAppearance::System && prev == TaskbarAppearance::System {
        return;
    }
    apply_taskbar_appearance_policy(appearance);
    HOST.with(|slot| slot.borrow_mut().applied_appearance = appearance);
}
