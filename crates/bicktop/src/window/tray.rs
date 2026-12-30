use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, HICON, MF_SEPARATOR,
    MF_STRING, PostMessageW, RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_CLOSE, WM_CONTEXTMENU,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
};
use windows::core::{PCWSTR, w};

use crate::app::App;

use super::{
    WM_APP_TRAY, consume_settings_open_request, show_start_popup, switch_run_mode,
    toggle_start_popup,
};

const TRAY_ICON_ID: u32 = 1;
const CMD_TOGGLE_START: u32 = 1;
const CMD_SWITCH_MODE: u32 = 2;
const CMD_SETTINGS: u32 = 3;
const CMD_OPEN_CONFIG: u32 = 4;
const CMD_EXIT: u32 = 5;
const CMD_ONBOARDING: u32 = 6;
const CMD_CHECK_UPDATES: u32 = 7;

struct TrayState {
    installed: bool,
    desired_visible: bool,
    icon: HICON,
    light_taskbar: bool,
    icon_size: u32,
    taskbar_created_msg: u32,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            installed: false,
            desired_visible: true,
            icon: HICON::default(),
            light_taskbar: false,
            icon_size: 16,
            taskbar_created_msg: 0,
        }
    }
}

thread_local! {
    static TRAY: RefCell<TrayState> = RefCell::new(TrayState::default());
}

fn system_uses_light_taskbar() -> bool {
    let mut value = 0_u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: Output buffer matches RRF_RT_REG_DWORD and all strings are static.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && value != 0
}

fn tray_icon_size(hwnd: HWND) -> u32 {
    // SAFETY: Queries standard system small-icon metric and window/system DPI.
    let base = unsafe { windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(SM_CXSMICON) }
        .max(16) as u32;
    let win_dpi = unsafe { GetDpiForWindow(hwnd) };
    let sys_dpi = unsafe { GetDpiForSystem() }.max(96);
    if win_dpi == 0 || win_dpi == sys_dpi {
        base
    } else {
        ((base as f32 * win_dpi as f32 / sys_dpi as f32).round() as u32).clamp(16, 64)
    }
}

fn make_notify_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: icon,
        ..NOTIFYICONDATAW::default()
    };
    let tip: Vec<u16> = "Bicktop".encode_utf16().chain(std::iter::once(0)).collect();
    data.szTip[..tip.len()].copy_from_slice(&tip);
    data
}

pub(super) fn taskbar_created_message() -> u32 {
    TRAY.with(|slot| slot.borrow().taskbar_created_msg)
}

pub(super) fn init_tray(hwnd: HWND) {
    let msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let light = system_uses_light_taskbar();
    let size = tray_icon_size(hwnd);
    let Ok(icon) = crate::logo::create_tray_icon(size, light) else {
        return;
    };
    let nid = make_notify_data(hwnd, icon);
    // SAFETY: nid is fully initialized and hwnd is live on this UI thread.
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool();
    TRAY.with(|slot| {
        let mut state = slot.borrow_mut();
        if !state.icon.0.is_null() {
            unsafe {
                let _ = DestroyIcon(state.icon);
            }
        }
        state.installed = added;
        state.icon = icon;
        state.light_taskbar = light;
        state.icon_size = size;
        state.taskbar_created_msg = msg;
    });
}

pub(super) fn sync_tray_visibility(hwnd: HWND, visible: bool) {
    let installed = TRAY.with(|slot| {
        let mut s = slot.borrow_mut();
        s.desired_visible = visible;
        s.installed
    });
    if visible && !installed {
        init_tray(hwnd);
    } else if !visible && installed {
        remove_tray(hwnd);
    }
}

pub(super) fn reinstall_tray(hwnd: HWND) {
    if !TRAY.with(|slot| slot.borrow().desired_visible) {
        return;
    }
    refresh_tray_inner(hwnd, true);
}

pub(super) fn refresh_tray_icon(hwnd: HWND) {
    if !TRAY.with(|slot| slot.borrow().desired_visible) {
        return;
    }
    refresh_tray_inner(hwnd, false);
}

fn refresh_tray_inner(hwnd: HWND, force_readd: bool) {
    let light = system_uses_light_taskbar();
    let size = tray_icon_size(hwnd);
    let (installed, prev_light, prev_size, prev_icon) = TRAY.with(|slot| {
        let s = slot.borrow();
        (s.installed, s.light_taskbar, s.icon_size, s.icon)
    });
    if !force_readd && installed && prev_light == light && prev_size == size {
        return;
    }
    let next_icon = if prev_light == light && prev_size == size && !prev_icon.0.is_null() {
        prev_icon
    } else {
        match crate::logo::create_tray_icon(size, light) {
            Ok(icon) => icon,
            Err(_) => return,
        }
    };
    let nid = make_notify_data(hwnd, next_icon);
    let op = if force_readd || !installed {
        NIM_ADD
    } else {
        NIM_MODIFY
    };
    let ok = unsafe { Shell_NotifyIconW(op, &nid) }.as_bool();
    TRAY.with(|slot| {
        let mut state = slot.borrow_mut();
        if next_icon != prev_icon && !prev_icon.0.is_null() {
            unsafe {
                let _ = DestroyIcon(prev_icon);
            }
        }
        state.installed = ok || state.installed;
        state.icon = next_icon;
        state.light_taskbar = light;
        state.icon_size = size;
    });
}

pub(super) fn remove_tray(hwnd: HWND) {
    let (installed, icon) = TRAY.with(|slot| {
        let mut state = slot.borrow_mut();
        let out = (state.installed, state.icon);
        state.installed = false;
        state.icon = HICON::default();
        out
    });
    if installed {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            ..NOTIFYICONDATAW::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
    if !icon.0.is_null() {
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
}

pub(super) fn handle_tray_message(hwnd: HWND, app: &mut App, lparam: LPARAM) {
    let event = (lparam.0 & 0xffff) as u32;
    match event {
        WM_LBUTTONUP => {
            if app.run_mode == bicktop_core::RunMode::Start {
                toggle_start_popup(hwnd, app);
            } else {
                app.settings_open_requested = true;
                consume_settings_open_request(hwnd, app);
            }
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => {
            show_tray_menu(hwnd, app);
        }
        _ => {}
    }
}

fn show_tray_menu(hwnd: HWND, app: &mut App) {
    let is_start = app.run_mode == bicktop_core::RunMode::Start;
    // SAFETY: Creating, showing, and destroying a transient popup menu on the UI thread.
    let cmd = unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let first_label = if is_start {
            w!("显示 / 隐藏开始菜单")
        } else {
            w!("切换到开始菜单模式")
        };
        let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE_START as usize, first_label);
        if is_start {
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                CMD_SWITCH_MODE as usize,
                w!("切换至替换桌面模式"),
            );
        }
        let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS as usize, w!("设置..."));
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_ONBOARDING as usize,
            w!("初次配置与教程..."),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_CHECK_UPDATES as usize,
            w!("检查更新..."),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_OPEN_CONFIG as usize,
            w!("打开配置目录"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT as usize, w!("退出 Bicktop"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let selected = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        selected.0 as u32
    };

    match cmd {
        CMD_TOGGLE_START => {
            if is_start {
                toggle_start_popup(hwnd, app);
            } else if switch_run_mode(hwnd, app, bicktop_core::RunMode::Start).is_ok() {
                app.settings.run_mode = bicktop_core::RunMode::Start;
                app.persist_settings();
                show_start_popup(hwnd, app);
            }
        }
        CMD_SWITCH_MODE => {
            let next = if is_start {
                bicktop_core::RunMode::Desktop
            } else {
                bicktop_core::RunMode::Start
            };
            if switch_run_mode(hwnd, app, next).is_ok() {
                app.settings.run_mode = next;
                app.persist_settings();
            }
        }
        CMD_SETTINGS => {
            app.settings_open_requested = true;
            consume_settings_open_request(hwnd, app);
        }
        CMD_ONBOARDING => {
            let _ = crate::ui::onboarding::open(hwnd, app.settings.clone(), app.store.clone());
        }
        CMD_CHECK_UPDATES => {
            crate::updater::start_check_async(hwnd, true);
        }
        CMD_OPEN_CONFIG => {
            let dir = crate::config_dir::active_config_dir();
            let wide: Vec<u16> = dir
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            unsafe {
                let _ = ShellExecuteW(
                    Some(hwnd),
                    w!("open"),
                    PCWSTR(wide.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                );
            }
        }
        CMD_EXIT => unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        },
        _ => {}
    }
}
