//! Taskbar composition appearance and shell state helpers for `taskbar_host`.

use std::ffi::c_void;
use std::mem::size_of;

use bicktop_core::TaskbarAppearance;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowRect,
    IsWindowVisible,
};
use windows::core::{BOOL, PCWSTR, s, w};

const ACCENT_DISABLED: i32 = 0;
const ACCENT_ENABLE_TRANSPARENTGRADIENT: i32 = 2;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: i32 = 4;
const WCA_ACCENT_POLICY: i32 = 19;

#[repr(C)]
struct AccentPolicy {
    accent_state: i32,
    accent_flags: i32,
    gradient_color: u32,
    animation_id: i32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: i32,
    pv_data: *mut c_void,
    cb_data: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

pub(super) fn taskbar_is_left_aligned() -> bool {
    let mut value = 0_u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"),
            w!("TaskbarAl"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && value == 0
}

pub(super) fn system_uses_light_taskbar() -> bool {
    let mut value = 0_u32;
    let mut size = size_of::<u32>() as u32;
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

pub(super) fn system_uses_taskbar_transparency() -> bool {
    let mut value = 1_u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.is_err() || value != 0
}

pub(super) fn is_fullscreen_active() -> bool {
    if let Ok(state) = unsafe { SHQueryUserNotificationState() }
        && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_BUSY)
    {
        return true;
    }
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return false;
    }
    let mut cls = [0_u16; 64];
    let len = unsafe { GetClassNameW(fg, &mut cls) };
    if len > 0 {
        let name = String::from_utf16_lossy(&cls[..len as usize]);
        if matches!(
            name.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return false;
        }
    }
    let mut fg_rect = RECT::default();
    if unsafe { GetWindowRect(fg, &mut fg_rect) }.is_err() {
        return false;
    }
    let mon = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(mon, &mut info) }.as_bool() {
        return false;
    }
    let mr = info.rcMonitor;
    fg_rect.left <= mr.left
        && fg_rect.top <= mr.top
        && fg_rect.right >= mr.right
        && fg_rect.bottom >= mr.bottom
}

pub(super) fn apply_taskbar_appearance_policy(appearance: TaskbarAppearance) {
    let Ok(user32) = (unsafe { GetModuleHandleW(w!("user32.dll")) }) else {
        return;
    };
    let Some(proc_addr) = (unsafe { GetProcAddress(user32, s!("SetWindowCompositionAttribute")) })
    else {
        return;
    };
    // SAFETY: Matches Windows' documented SetWindowCompositionAttribute signature.
    let set_attr: SetWindowCompositionAttributeFn = unsafe { std::mem::transmute(proc_addr) };

    let mut policy = match appearance {
        TaskbarAppearance::System => AccentPolicy {
            accent_state: ACCENT_DISABLED,
            accent_flags: 0,
            gradient_color: 0,
            animation_id: 0,
        },
        TaskbarAppearance::Transparent => AccentPolicy {
            accent_state: ACCENT_ENABLE_TRANSPARENTGRADIENT,
            accent_flags: 2,
            gradient_color: 0x0000_0000,
            animation_id: 0,
        },
        TaskbarAppearance::Acrylic => AccentPolicy {
            accent_state: ACCENT_ENABLE_ACRYLICBLURBEHIND,
            accent_flags: 2,
            gradient_color: 0x6612_161C,
            animation_id: 0,
        },
    };
    let mut data = WindowCompositionAttribData {
        attrib: WCA_ACCENT_POLICY,
        pv_data: (&mut policy as *mut AccentPolicy).cast(),
        cb_data: size_of::<AccentPolicy>(),
    };

    if let Ok(tray) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }
        && !tray.0.is_null()
    {
        unsafe {
            let _ = set_attr(tray, &mut data);
        }
    }
    let ctx = (
        set_attr as usize,
        (&mut data as *mut WindowCompositionAttribData) as isize,
    );
    unsafe {
        let _ = EnumWindows(
            Some(apply_secondary_taskbar),
            LPARAM((&ctx as *const (usize, isize)) as isize),
        );
    }
}

unsafe extern "system" fn apply_secondary_taskbar(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut buf = [0_u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len > 0 {
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if name == "Shell_SecondaryTrayWnd" {
            let &(func_addr, data_addr) = unsafe { &*(lparam.0 as *const (usize, isize)) };
            let set_attr: SetWindowCompositionAttributeFn =
                unsafe { std::mem::transmute(func_addr) };
            unsafe {
                let _ = set_attr(hwnd, data_addr as *mut WindowCompositionAttribData);
            }
        }
    }
    BOOL(1)
}

pub(super) fn locate_taskbar_buttons_via_uia(tray: HWND) -> (Option<RECT>, Option<RECT>) {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants};

    let Ok(automation): Result<IUIAutomation, _> =
        (unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) })
    else {
        return (None, None);
    };
    let Ok(element) = (unsafe { automation.ElementFromHandle(tray) }) else {
        return (None, None);
    };
    let Ok(cond) = (unsafe { automation.CreateTrueCondition() }) else {
        return (None, None);
    };
    let Ok(found) = (unsafe { element.FindAll(TreeScope_Descendants, &cond) }) else {
        return (None, None);
    };
    let count = unsafe { found.Length() }.unwrap_or(0);
    let mut start_rect = None;
    let mut search_rect = None;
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
        if start_rect.is_none()
            && (auto_id == "StartButton" || class_name.eq_ignore_ascii_case("Start"))
        {
            if let Ok(rect) = unsafe { item.CurrentBoundingRectangle() }
                && rect.right > rect.left
                && rect.bottom > rect.top
            {
                start_rect = Some(rect);
            }
        } else if search_rect.is_none()
            && (auto_id == "SearchButton" || auto_id == "SearchBox")
            && let Ok(rect) = unsafe { item.CurrentBoundingRectangle() }
            && rect.right > rect.left
            && rect.bottom > rect.top
        {
            search_rect = Some(rect);
        }
        if start_rect.is_some() && search_rect.is_some() {
            break;
        }
    }
    (start_rect, search_rect)
}

unsafe extern "system" fn check_xaml_bridge_child(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let mut buf = [0_u16; 96];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len > 0
        && String::from_utf16_lossy(&buf[..len as usize])
            == "Windows.UI.Composition.DesktopWindowContentBridge"
    {
        unsafe { *(lparam.0 as *mut bool) = true };
        return BOOL(0);
    }
    BOOL(1)
}

pub(super) fn tray_has_xaml_bridge(tray: HWND) -> bool {
    let mut found = false;
    unsafe {
        let _ = EnumChildWindows(
            Some(tray),
            Some(check_xaml_bridge_child),
            LPARAM((&mut found as *mut bool) as isize),
        );
    }
    found
}

unsafe extern "system" fn find_start_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut buf = [0_u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len > 0 && String::from_utf16_lossy(&buf[..len as usize]).eq_ignore_ascii_case("Start") {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok()
            && (rect.right - rect.left) >= 16
            && (rect.bottom - rect.top) >= 16
        {
            unsafe { *(lparam.0 as *mut isize) = hwnd.0 as isize };
            return BOOL(0);
        }
    }
    BOOL(1)
}

pub(super) fn find_classic_start_child(tray: HWND) -> isize {
    if tray.0.is_null() || tray_has_xaml_bridge(tray) {
        return 0;
    }
    let mut found = 0_isize;
    unsafe {
        let _ = EnumChildWindows(
            Some(tray),
            Some(find_start_child_proc),
            LPARAM((&mut found as *mut isize) as isize),
        );
    }
    found
}
