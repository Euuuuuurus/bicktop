//! Client for `bicktop_tap.dll`: true native Windows 11 XAML Start button replacement
//! and zero-overlay `WH_MOUSE_LL` left-click interception.
//!
//! When active on Windows 11:
//! - No `WS_EX_TOPMOST` overlay window exists above the taskbar, eliminating 100%
//!   of Z-order flashes when clicking the taskbar.
//! - The native `StartButton`'s `AnimatedVisualPlayer#Icon` is collapsed directly
//!   inside `explorer.exe`'s XAML visual tree and replaced by our crisp vector XAML.
//! - Win11's native frosted hover pill, animation, transparency, and right-click
//!   Win+X menu remain completely untouched.

use std::ffi::c_void;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use bicktop_core::TaskbarStartStyle;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, FindWindowExW, FindWindowW, GA_ROOT, GetAncestor, GetClassNameW,
    GetWindowThreadProcessId, HHOOK, HWND_MESSAGE, MSLLHOOKSTRUCT, PostMessageW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WM_COPYDATA,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WindowFromPoint,
};
use windows::core::{GUID, HRESULT, PCWSTR, s, w};

use super::super::{WM_APP_OPEN_SEARCH, WM_APP_START_TOGGLE};

const CLSID_BICKTOP_TAP: GUID = GUID::from_u128(0x7B51_F2A8_4C3E_49E1_B8C2_9A4E_1D60_F311);
const CTRL_CLASS: PCWSTR = w!("Bicktop.TaskbarTapCtrl.v7");
const CMD_APPLY_XAML: usize = 1;
const CMD_RESTORE: usize = 2;
const CMD_PING: usize = 3;
const CMD_SET_SHELL_INTERCEPT: usize = 4;
#[allow(dead_code)]
const CMD_PING_SHELL: usize = 5;
const PING_READY_NO_SLOT: isize = 0xB1C7;
const PING_READY_HOOKED: isize = 0xB1C8;
const ATTACH_RETRY_COOLDOWN: Duration = Duration::from_secs(10);

type InitXamlDiagExFn =
    unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;

static HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);
static HOOK_ENABLED: AtomicBool = AtomicBool::new(false);
static HOOK_MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static START_DOWN_SWALLOWED: AtomicBool = AtomicBool::new(false);
static SEARCH_DOWN_SWALLOWED: AtomicBool = AtomicBool::new(false);
static START_RECT_L: AtomicI32 = AtomicI32::new(0);
static START_RECT_T: AtomicI32 = AtomicI32::new(0);
static START_RECT_R: AtomicI32 = AtomicI32::new(0);
static START_RECT_B: AtomicI32 = AtomicI32::new(0);
static SEARCH_RECT_L: AtomicI32 = AtomicI32::new(0);
static SEARCH_RECT_T: AtomicI32 = AtomicI32::new(0);
static SEARCH_RECT_R: AtomicI32 = AtomicI32::new(0);
static SEARCH_RECT_B: AtomicI32 = AtomicI32::new(0);

std::thread_local! {
    static LAST_ATTACH_FAIL: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    static LAST_APPLIED_XAML: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static LAST_SHELL_INTERCEPT: std::cell::Cell<Option<(isize, bool, bool)>> = const { std::cell::Cell::new(None) };
}

fn hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// Generates crisp vector XAML sized for the native Win11 StartButton panel.
/// Returns `None` for `NativeClickOnly` (leave native Start icon untouched).
pub(crate) fn build_start_icon_xaml(style: TaskbarStartStyle, rgb: [u8; 3]) -> Option<String> {
    let hex = hex_rgb(rgb);
    let body = match style {
        TaskbarStartStyle::NativeClickOnly => return None,
        TaskbarStartStyle::Win10Perspective => format!(
            // Shifted -0.9 left to align optical center of mass inside the 24x24 box.
            "<Path Fill=\"{hex}\" Data=\"M0,3.6 L9.3,2.1 L9.3,11.35 L0,11.35 Z M10.5,1.9 L22.2,0 L22.2,11.35 L10.5,11.35 Z M0,12.65 L9.3,12.65 L9.3,21.9 L0,20.4 Z M10.5,12.65 L22.2,12.65 L22.2,24 L10.5,22.1 Z\"/>"
        ),
        TaskbarStartStyle::Win11Default => {
            "<Canvas.Resources>\
               <LinearGradientBrush x:Key=\"Win11Grad\" StartPoint=\"0,0\" EndPoint=\"1,1\">\
                 <GradientStop Color=\"#50E6FF\" Offset=\"0.0\"/>\
                 <GradientStop Color=\"#18A0F0\" Offset=\"0.55\"/>\
                 <GradientStop Color=\"#006ECE\" Offset=\"1.0\"/>\
               </LinearGradientBrush>\
             </Canvas.Resources>\
             <Rectangle Canvas.Left=\"0\" Canvas.Top=\"0\" Width=\"10.8\" Height=\"10.8\" RadiusX=\"1.4\" RadiusY=\"1.4\" Fill=\"{StaticResource Win11Grad}\"/>\
             <Rectangle Canvas.Left=\"13.2\" Canvas.Top=\"0\" Width=\"10.8\" Height=\"10.8\" RadiusX=\"1.4\" RadiusY=\"1.4\" Fill=\"{StaticResource Win11Grad}\"/>\
             <Rectangle Canvas.Left=\"0\" Canvas.Top=\"13.2\" Width=\"10.8\" Height=\"10.8\" RadiusX=\"1.4\" RadiusY=\"1.4\" Fill=\"{StaticResource Win11Grad}\"/>\
             <Rectangle Canvas.Left=\"13.2\" Canvas.Top=\"13.2\" Width=\"10.8\" Height=\"10.8\" RadiusX=\"1.4\" RadiusY=\"1.4\" Fill=\"{StaticResource Win11Grad}\"/>"
                .to_owned()
        }
        TaskbarStartStyle::Win11SharpWhite => format!(
            "<Rectangle Canvas.Left=\"0\" Canvas.Top=\"0\" Width=\"10.8\" Height=\"10.8\" Fill=\"{hex}\"/>\
             <Rectangle Canvas.Left=\"13.2\" Canvas.Top=\"0\" Width=\"10.8\" Height=\"10.8\" Fill=\"{hex}\"/>\
             <Rectangle Canvas.Left=\"0\" Canvas.Top=\"13.2\" Width=\"10.8\" Height=\"10.8\" Fill=\"{hex}\"/>\
             <Rectangle Canvas.Left=\"13.2\" Canvas.Top=\"13.2\" Width=\"10.8\" Height=\"10.8\" Fill=\"{hex}\"/>"
        ),
        TaskbarStartStyle::BicktopLogo => {
            let (_stroke, rects) = crate::logo::logo_rects_px(24);
            let mut buf = String::new();
            for [x0, y0, x1, y1] in rects {
                let l = x0 as f32;
                let t = y0 as f32;
                let w = (x1 - x0) as f32;
                let h = (y1 - y0) as f32;
                buf.push_str(&format!(
                    "<Rectangle Canvas.Left=\"{l:.2}\" Canvas.Top=\"{t:.2}\" Width=\"{w:.2}\" Height=\"{h:.2}\" Fill=\"{hex}\"/>"
                ));
            }
            buf
        }
    };
    Some(format!(
        "<Canvas xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\" Width=\"24\" Height=\"24\" HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\" IsHitTestVisible=\"False\">{body}</Canvas>"
    ))
}

pub(crate) fn find_tap_hwnd() -> Option<HWND> {
    let hwnd =
        unsafe { FindWindowExW(Some(HWND_MESSAGE), None, CTRL_CLASS, PCWSTR::null()) }.ok()?;
    if hwnd.0.is_null() { None } else { Some(hwnd) }
}

fn send_tap_cmd(hwnd: HWND, cmd: usize, payload: &[u8]) -> Option<isize> {
    let cds = COPYDATASTRUCT {
        dwData: cmd,
        cbData: payload.len() as u32,
        lpData: if payload.is_empty() {
            std::ptr::null_mut()
        } else {
            payload.as_ptr().cast_mut().cast()
        },
    };
    let mut result = 0_usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&cds as *const COPYDATASTRUCT) as isize),
            SMTO_ABORTIFHUNG,
            500,
            Some(&mut result),
        )
    };
    if ok.0 != 0 {
        Some(result as isize)
    } else {
        None
    }
}

/// Returns `(tap_hwnd, hooked_start_button)` when `bicktop_tap.dll` is alive inside `explorer.exe`.
pub(crate) fn tap_ping(hwnd: HWND) -> Option<bool> {
    match send_tap_cmd(hwnd, CMD_PING, &[]) {
        Some(PING_READY_HOOKED) => Some(true),
        Some(PING_READY_NO_SLOT) => Some(false),
        _ => None,
    }
}

pub(crate) fn tap_apply_xaml(hwnd: HWND, xaml: &str) -> bool {
    let mut payload = Vec::with_capacity(4 + xaml.len());
    payload.extend_from_slice(&std::process::id().to_le_bytes());
    payload.extend_from_slice(xaml.as_bytes());
    send_tap_cmd(hwnd, CMD_APPLY_XAML, &payload) == Some(1)
}

pub(crate) fn tap_restore(hwnd: HWND) -> bool {
    LAST_APPLIED_XAML.with(|slot| *slot.borrow_mut() = None);
    send_tap_cmd(hwnd, CMD_RESTORE, &[]) == Some(1)
}

pub(crate) fn sync_tap_xaml(hwnd: HWND, style: TaskbarStartStyle, rgb: [u8; 3]) {
    let desired = build_start_icon_xaml(style, rgb);
    let unchanged = LAST_APPLIED_XAML.with(|slot| *slot.borrow() == desired);
    if unchanged {
        return;
    }
    match desired {
        Some(xaml) => {
            if tap_apply_xaml(hwnd, &xaml) {
                LAST_APPLIED_XAML.with(|slot| *slot.borrow_mut() = Some(xaml));
            }
        }
        None => {
            let _ = tap_restore(hwnd);
        }
    }
}

pub(crate) fn sync_shell_intercept(
    tap_hwnd: HWND,
    main_hwnd: HWND,
    intercept_win: bool,
    intercept_search: bool,
) {
    let key = (main_hwnd.0 as isize, intercept_win, intercept_search);
    if LAST_SHELL_INTERCEPT.with(|c| c.get() == Some(key)) {
        return;
    }
    let mut payload = [0_u8; 14];
    payload[0..4].copy_from_slice(&std::process::id().to_le_bytes());
    payload[4..12].copy_from_slice(&(main_hwnd.0 as isize as i64).to_le_bytes());
    payload[12] = u8::from(intercept_win);
    payload[13] = u8::from(intercept_search);
    if send_tap_cmd(tap_hwnd, CMD_SET_SHELL_INTERCEPT, &payload) == Some(1) {
        LAST_SHELL_INTERCEPT.with(|c| c.set(Some(key)));
    }
}

pub(crate) fn clear_cached_xaml() {
    LAST_APPLIED_XAML.with(|slot| *slot.borrow_mut() = None);
    LAST_SHELL_INTERCEPT.with(|slot| slot.set(None));
}

fn staged_tap_dll_path() -> Option<PathBuf> {
    let src = std::env::current_exe()
        .ok()?
        .parent()?
        .join("bicktop_tap.dll");
    if !src.is_file() {
        return None;
    }
    let bytes = fs::read(&src).ok()?;
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in &bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    let staged = std::env::temp_dir().join(format!("bicktop_tap_{hash:016x}.dll"));
    if !staged.is_file() {
        fs::write(&staged, &bytes).ok()?;
    }
    Some(staged)
}

fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Ensures `bicktop_tap.dll` is loaded into `explorer.exe` and hooked to `StartButton`.
/// Returns `Some((hwnd, has_hooked_slot))` if TAP is active.
pub(crate) fn ensure_tap_attached() -> Option<(HWND, bool)> {
    if let Some(hwnd) = find_tap_hwnd()
        && let Some(hooked) = tap_ping(hwnd)
    {
        return Some((hwnd, hooked));
    }

    if let Some(last_fail) = LAST_ATTACH_FAIL.with(|c| c.get())
        && last_fail.elapsed() < ATTACH_RETRY_COOLDOWN
    {
        return None;
    }

    let Some(dll_path) = staged_tap_dll_path() else {
        LAST_ATTACH_FAIL.with(|c| c.set(Some(Instant::now())));
        return None;
    };
    let tray = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
    if tray.0.is_null() {
        return None;
    }
    let mut explorer_pid = 0_u32;
    let _ = unsafe { GetWindowThreadProcessId(tray, Some(&mut explorer_pid)) };
    if explorer_pid == 0 {
        return None;
    }

    let xaml_mod = unsafe { LoadLibraryW(w!("Windows.UI.Xaml.dll")) }.ok()?;
    let proc_addr = unsafe { GetProcAddress(xaml_mod, s!("InitializeXamlDiagnosticsEx")) }?;
    // SAFETY: Signature matches Windows SDK `xamlOM.h`.
    let init_fn: InitXamlDiagExFn = unsafe { std::mem::transmute(proc_addr) };

    let dll_wide = to_wide_null(&dll_path.to_string_lossy());
    let err_not_found = HRESULT(0x8007_0490_u32 as i32);
    let init_fn_addr = init_fn as usize;
    let mut consecutive_not_found = 0_u32;
    for idx in 1..=16_u32 {
        let ep = to_wide_null(&format!("VisualDiagConnection{idx}"));
        let dll_copy = dll_wide.clone();
        // Windows.UI.Xaml caches per-thread XAML diagnostics init state; run each
        // connection attempt on a fresh thread and pass null for optional strings.
        let hr = std::thread::spawn(move || {
            // SAFETY: Function pointer came from Windows.UI.Xaml.dll::InitializeXamlDiagnosticsEx.
            let f: InitXamlDiagExFn = unsafe { std::mem::transmute(init_fn_addr) };
            unsafe {
                f(
                    PCWSTR(ep.as_ptr()),
                    explorer_pid,
                    PCWSTR::null(),
                    PCWSTR(dll_copy.as_ptr()),
                    CLSID_BICKTOP_TAP,
                    PCWSTR::null(),
                )
            }
        })
        .join()
        .unwrap_or(HRESULT(-1));

        if hr == err_not_found {
            consecutive_not_found += 1;
            if consecutive_not_found >= 4 {
                break;
            }
            continue;
        }
        consecutive_not_found = 0;
        if hr.is_err() {
            continue;
        }
        for _ in 0..30 {
            if let Some(hwnd) = find_tap_hwnd()
                && tap_ping(hwnd) == Some(true)
            {
                LAST_ATTACH_FAIL.with(|c| c.set(None));
                return Some((hwnd, true));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    LAST_ATTACH_FAIL.with(|c| c.set(Some(Instant::now())));
    None
}

// ---------------------------------------------------------------------------
// Zero-overlay WH_MOUSE_LL left-click interceptor for StartButton
// ---------------------------------------------------------------------------

pub(crate) fn sync_mouse_click_hook(
    enabled: bool,
    main_hwnd: HWND,
    start_rect: RECT,
    search_rect: Option<RECT>,
) {
    START_RECT_L.store(start_rect.left, Ordering::Relaxed);
    START_RECT_T.store(start_rect.top, Ordering::Relaxed);
    START_RECT_R.store(start_rect.right, Ordering::Relaxed);
    START_RECT_B.store(start_rect.bottom, Ordering::Relaxed);
    if let Some(sr) = search_rect {
        SEARCH_RECT_L.store(sr.left, Ordering::Relaxed);
        SEARCH_RECT_T.store(sr.top, Ordering::Relaxed);
        SEARCH_RECT_R.store(sr.right, Ordering::Relaxed);
        SEARCH_RECT_B.store(sr.bottom, Ordering::Relaxed);
    } else {
        SEARCH_RECT_L.store(0, Ordering::Relaxed);
        SEARCH_RECT_T.store(0, Ordering::Relaxed);
        SEARCH_RECT_R.store(0, Ordering::Relaxed);
        SEARCH_RECT_B.store(0, Ordering::Relaxed);
    }
    HOOK_MAIN_HWND.store(main_hwnd.0 as isize, Ordering::Release);
    HOOK_ENABLED.store(enabled, Ordering::Release);

    let existing = HOOK_HANDLE.load(Ordering::Acquire);
    if enabled && existing == 0 {
        let hmod = unsafe { GetModuleHandleW(None) }.ok();
        if let Ok(hook) = unsafe {
            SetWindowsHookExW(
                WH_MOUSE_LL,
                Some(low_level_mouse_proc),
                hmod.map(Into::into),
                0,
            )
        } {
            HOOK_HANDLE.store(hook.0 as isize, Ordering::Release);
        }
    } else if !enabled && existing != 0 {
        START_DOWN_SWALLOWED.store(false, Ordering::Release);
        SEARCH_DOWN_SWALLOWED.store(false, Ordering::Release);
        let prev = HOOK_HANDLE.swap(0, Ordering::AcqRel);
        if prev != 0 {
            let _ = unsafe { UnhookWindowsHookEx(HHOOK(prev as *mut c_void)) };
        }
    }
}

fn point_on_taskbar(pt: POINT) -> bool {
    let hit = unsafe { WindowFromPoint(pt) };
    if hit.0.is_null() {
        return false;
    }
    let root = unsafe { GetAncestor(hit, GA_ROOT) };
    if root.0.is_null() {
        return false;
    }
    let mut buf = [0_u16; 64];
    let len = unsafe { GetClassNameW(root, &mut buf) };
    if len <= 0 {
        return false;
    }
    let name = String::from_utf16_lossy(&buf[..len as usize]);
    name == "Shell_TrayWnd" || name == "Shell_SecondaryTrayWnd"
}

unsafe extern "system" fn low_level_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && HOOK_ENABLED.load(Ordering::Acquire) {
        let msg = wparam.0 as u32;
        if msg == WM_LBUTTONDOWN || msg == WM_LBUTTONUP {
            let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            let pt = info.pt;
            if msg == WM_LBUTTONDOWN {
                let in_start = pt.x >= START_RECT_L.load(Ordering::Relaxed)
                    && pt.x < START_RECT_R.load(Ordering::Relaxed)
                    && pt.y >= START_RECT_T.load(Ordering::Relaxed)
                    && pt.y < START_RECT_B.load(Ordering::Relaxed);
                let sr_r = SEARCH_RECT_R.load(Ordering::Relaxed);
                let in_search = sr_r > SEARCH_RECT_L.load(Ordering::Relaxed)
                    && pt.x >= SEARCH_RECT_L.load(Ordering::Relaxed)
                    && pt.x < sr_r
                    && pt.y >= SEARCH_RECT_T.load(Ordering::Relaxed)
                    && pt.y < SEARCH_RECT_B.load(Ordering::Relaxed);
                if (in_start || in_search) && point_on_taskbar(pt) {
                    if in_start {
                        START_DOWN_SWALLOWED.store(true, Ordering::Release);
                    } else {
                        SEARCH_DOWN_SWALLOWED.store(true, Ordering::Release);
                    }
                    return LRESULT(1);
                }
            } else if START_DOWN_SWALLOWED.swap(false, Ordering::AcqRel) {
                let main = HOOK_MAIN_HWND.load(Ordering::Acquire);
                if main != 0 {
                    let _ = unsafe {
                        PostMessageW(
                            Some(HWND(main as *mut c_void)),
                            WM_APP_START_TOGGLE,
                            WPARAM(0),
                            LPARAM(0),
                        )
                    };
                }
                return LRESULT(1);
            } else if SEARCH_DOWN_SWALLOWED.swap(false, Ordering::AcqRel) {
                let main = HOOK_MAIN_HWND.load(Ordering::Acquire);
                if main != 0 {
                    let _ = unsafe {
                        PostMessageW(
                            Some(HWND(main as *mut c_void)),
                            WM_APP_OPEN_SEARCH,
                            WPARAM(0),
                            LPARAM(0),
                        )
                    };
                }
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_xaml_for_every_custom_style() {
        assert!(build_start_icon_xaml(TaskbarStartStyle::NativeClickOnly, [255, 0, 0]).is_none());
        let w10 = build_start_icon_xaml(TaskbarStartStyle::Win10Perspective, [0xF7, 0x63, 0x0C])
            .expect("win10 xaml");
        assert!(w10.contains("#F7630C"));
        assert!(w10.contains("<Path"));
        assert!(w10.contains("IsHitTestVisible=\"False\""));

        let w11 =
            build_start_icon_xaml(TaskbarStartStyle::Win11Default, [0, 0, 0]).expect("win11 xaml");
        assert!(w11.contains("LinearGradientBrush"));

        let sharp = build_start_icon_xaml(TaskbarStartStyle::Win11SharpWhite, [255, 255, 255])
            .expect("sharp xaml");
        assert!(sharp.contains("#FFFFFF"));

        let logo = build_start_icon_xaml(TaskbarStartStyle::BicktopLogo, [0xF7, 0x63, 0x0C])
            .expect("logo xaml");
        assert!(logo.contains("<Rectangle"));
        assert!(logo.contains("Canvas.Left=\"0.00\""));
        assert!(logo.contains("Canvas.Top=\"0.00\""));
    }
}
