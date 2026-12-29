//! In-process `explorer.exe` shell hotkey and `SC_TASKLIST` interceptor.
//!
//! When an elevated window (such as Task Manager) has focus, Windows UIPI skips
//! Bicktop's Medium-integrity `WH_KEYBOARD_LL` hook and delivers `WM_HOTKEY`
//! (`id = 1` Win key, `id = 2` Ctrl+Esc) directly to
//! `ApplicationManager_ImmersiveShellWindow` inside `explorer.exe`, or sends
//! `WM_SYSCOMMAND(SC_TASKLIST)` to `Shell_TrayWnd`.
//!
//! Because `bicktop_tap.dll` lives inside `explorer.exe` (same integrity level),
//! a targeted `WH_GETMESSAGE` hook on `ApplicationManager_ImmersiveShellWindow`
//! plus a `SetWindowSubclass` on `Shell_TrayWnd` unconditionally suppresses the
//! native Win11 Start menu and forwards `AllowSetForegroundWindow` + toggle/search
//! messages directly to `bicktop.exe`.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, GetExitCodeProcess, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EnumWindows, FindWindowW, GetClassNameW, GetWindowThreadProcessId, HHOOK, MSG,
    PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_GETMESSAGE, WM_APP, WM_HOTKEY,
    WM_NULL, WM_SYSCOMMAND,
};
use windows::core::{BOOL, PCWSTR, w};

const WM_APP_START_TOGGLE: u32 = WM_APP + 8;
const WM_APP_OPEN_SEARCH: u32 = WM_APP + 13;
const SC_TASKLIST_MASK: usize = 0xFFF0;
const SC_TASKLIST: usize = 0xF130;
const PM_REMOVE_FLAG: usize = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_WIN: u32 = 0x0008;
const VK_ESCAPE_CODE: u32 = 0x1B;
const VK_LWIN_CODE: u32 = 0x5B;
const VK_RWIN_CODE: u32 = 0x5C;
const VK_Q_CODE: u32 = 0x51;
const VK_S_CODE: u32 = 0x53;
const TRAY_SUBCLASS_ID: usize = 0xB1C7_0001;
const DEDUP_WINDOW_MS: u64 = 90;
const STILL_ACTIVE_CODE: u32 = 259;

static INTERCEPT_WIN: AtomicBool = AtomicBool::new(false);
static INTERCEPT_SEARCH: AtomicBool = AtomicBool::new(false);
static OWNER_PID: AtomicU32 = AtomicU32::new(0);
static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static IMMERSIVE_HOOK: AtomicIsize = AtomicIsize::new(0);
static TRAY_SUBCLASSED_HWND: AtomicIsize = AtomicIsize::new(0);
static SECONDARY_TRAYS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
static LAST_TOGGLE_TICK: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_TICK: AtomicU64 = AtomicU64::new(0);

#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(
        hwnd: HWND,
        pfn_subclass: Option<
            unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT,
        >,
        id_subclass: usize,
        ref_data: usize,
    ) -> i32;
    fn RemoveWindowSubclass(
        hwnd: HWND,
        pfn_subclass: Option<
            unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT,
        >,
        id_subclass: usize,
    ) -> i32;
    fn DefSubclassProc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn AllowSetForegroundWindow(process_id: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount64() -> u64;
}

fn dispatch_to_bicktop(msg_id: u32, last_tick: &AtomicU64) {
    let target = TARGET_HWND.load(Ordering::Acquire);
    let pid = OWNER_PID.load(Ordering::Acquire);
    if target == 0 || pid == 0 {
        return;
    }
    let now = unsafe { GetTickCount64() };
    let prev = last_tick.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < DEDUP_WINDOW_MS {
        return;
    }
    last_tick.store(now, Ordering::Relaxed);
    unsafe {
        let _ = AllowSetForegroundWindow(pid);
        let _ = PostMessageW(
            Some(HWND(target as *mut c_void)),
            msg_id,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

pub(crate) fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let Ok(proc_handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return false;
    };
    let mut exit_code = 0_u32;
    let ok = unsafe { GetExitCodeProcess(proc_handle, &mut exit_code) }.is_ok();
    unsafe {
        let _ = CloseHandle(proc_handle);
    }
    ok && exit_code == STILL_ACTIVE_CODE
}

pub(crate) fn set_target(owner_pid: u32, target_hwnd: isize) {
    if owner_pid != 0 {
        OWNER_PID.store(owner_pid, Ordering::Release);
    }
    if target_hwnd != 0 {
        TARGET_HWND.store(target_hwnd, Ordering::Release);
    }
}

pub(crate) fn trigger_start_toggle() {
    dispatch_to_bicktop(WM_APP_START_TOGGLE, &LAST_TOGGLE_TICK);
}

fn is_win_or_ctrl_esc_hotkey(wparam: usize, lparam: isize) -> bool {
    let mods = (lparam as u32) & 0xFFFF;
    let vk = ((lparam as u32) >> 16) & 0xFFFF;
    wparam == 1
        || wparam == 2
        || (mods == MOD_WIN && vk == 0)
        || ((mods == 0 || mods == MOD_WIN) && (vk == VK_LWIN_CODE || vk == VK_RWIN_CODE))
        || (mods == MOD_CONTROL && vk == VK_ESCAPE_CODE)
}

unsafe extern "system" fn enum_secondary_trays_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut buf = [0_u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len > 0 {
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if name == "Shell_SecondaryTrayWnd" {
            let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
            out.push(hwnd);
        }
    }
    BOOL(1)
}

/// Returns `(immersive_hook_active, tray_subclass_active)`.
pub(crate) fn status_bits() -> isize {
    let mut bits = 0_isize;
    if IMMERSIVE_HOOK.load(Ordering::Acquire) != 0 {
        bits |= 1 << 1;
    }
    if TRAY_SUBCLASSED_HWND.load(Ordering::Acquire) != 0 {
        bits |= 1 << 2;
    }
    bits
}

pub(crate) fn set_intercept(
    dll_hinst: HINSTANCE,
    owner_pid: u32,
    target_hwnd: isize,
    intercept_win: bool,
    intercept_search: bool,
) {
    OWNER_PID.store(owner_pid, Ordering::Release);
    TARGET_HWND.store(target_hwnd, Ordering::Release);
    INTERCEPT_WIN.store(intercept_win, Ordering::Release);
    INTERCEPT_SEARCH.store(intercept_search, Ordering::Release);

    if !intercept_win && !intercept_search {
        remove_hooks();
        return;
    }

    let self_pid = unsafe { GetCurrentProcessId() };
    let self_tid = unsafe { GetCurrentThreadId() };

    if IMMERSIVE_HOOK.load(Ordering::Acquire) == 0
        && let Ok(hwnd) = unsafe {
            FindWindowW(
                w!("ApplicationManager_ImmersiveShellWindow"),
                PCWSTR::null(),
            )
        }
        && !hwnd.0.is_null()
    {
        let mut pid = 0_u32;
        let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == self_pid
            && tid != 0
            && let Ok(hook) = unsafe {
                SetWindowsHookExW(
                    WH_GETMESSAGE,
                    Some(immersive_getmsg_proc),
                    Some(dll_hinst),
                    tid,
                )
            }
        {
            IMMERSIVE_HOOK.store(hook.0 as isize, Ordering::Release);
        }
    }

    if TRAY_SUBCLASSED_HWND.load(Ordering::Acquire) == 0
        && let Ok(tray) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }
        && !tray.0.is_null()
    {
        let mut pid = 0_u32;
        let tid = unsafe { GetWindowThreadProcessId(tray, Some(&mut pid)) };
        if pid == self_pid
            && tid == self_tid
            && unsafe { SetWindowSubclass(tray, Some(tray_subclass_proc), TRAY_SUBCLASS_ID, 0) }
                != 0
        {
            TRAY_SUBCLASSED_HWND.store(tray.0 as isize, Ordering::Release);
        }
    }

    let mut secondary = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_secondary_trays_proc),
            LPARAM((&mut secondary as *mut Vec<HWND>) as isize),
        );
    }
    if let Ok(mut list) = SECONDARY_TRAYS.lock() {
        for hwnd in secondary {
            let mut pid = 0_u32;
            let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            let raw = hwnd.0 as isize;
            if pid == self_pid
                && tid == self_tid
                && !list.contains(&raw)
                && unsafe { SetWindowSubclass(hwnd, Some(tray_subclass_proc), TRAY_SUBCLASS_ID, 0) }
                    != 0
            {
                list.push(raw);
            }
        }
    }
}

pub(crate) fn remove_hooks() {
    INTERCEPT_WIN.store(false, Ordering::Release);
    INTERCEPT_SEARCH.store(false, Ordering::Release);
    OWNER_PID.store(0, Ordering::Release);
    TARGET_HWND.store(0, Ordering::Release);

    let hook = IMMERSIVE_HOOK.swap(0, Ordering::AcqRel);
    if hook != 0 {
        let _ = unsafe { UnhookWindowsHookEx(HHOOK(hook as *mut c_void)) };
    }
    let tray = TRAY_SUBCLASSED_HWND.swap(0, Ordering::AcqRel);
    if tray != 0 {
        let _ = unsafe {
            RemoveWindowSubclass(
                HWND(tray as *mut c_void),
                Some(tray_subclass_proc),
                TRAY_SUBCLASS_ID,
            )
        };
    }
    if let Ok(mut list) = SECONDARY_TRAYS.lock() {
        for raw in list.drain(..) {
            let _ = unsafe {
                RemoveWindowSubclass(
                    HWND(raw as *mut c_void),
                    Some(tray_subclass_proc),
                    TRAY_SUBCLASS_ID,
                )
            };
        }
    }
}

unsafe extern "system" fn immersive_getmsg_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && lparam.0 != 0 {
        let intercept_win = INTERCEPT_WIN.load(Ordering::Acquire);
        let intercept_search = INTERCEPT_SEARCH.load(Ordering::Acquire);
        if intercept_win || intercept_search {
            let msg = unsafe { &mut *(lparam.0 as *mut MSG) };
            let removed = (wparam.0 & PM_REMOVE_FLAG) != 0;
            if msg.message == WM_HOTKEY {
                let mods = (msg.lParam.0 as u32) & 0xFFFF;
                let vk = ((msg.lParam.0 as u32) >> 16) & 0xFFFF;
                let is_win_or_ctrl_esc =
                    intercept_win && is_win_or_ctrl_esc_hotkey(msg.wParam.0, msg.lParam.0);
                let is_win_search =
                    intercept_search && mods == MOD_WIN && (vk == VK_S_CODE || vk == VK_Q_CODE);
                if is_win_or_ctrl_esc {
                    msg.message = WM_NULL;
                    if removed {
                        dispatch_to_bicktop(WM_APP_START_TOGGLE, &LAST_TOGGLE_TICK);
                    }
                } else if is_win_search {
                    msg.message = WM_NULL;
                    if removed {
                        dispatch_to_bicktop(WM_APP_OPEN_SEARCH, &LAST_SEARCH_TICK);
                    }
                }
            } else if intercept_win
                && msg.message == WM_SYSCOMMAND
                && (msg.wParam.0 & SC_TASKLIST_MASK) == SC_TASKLIST
            {
                msg.message = WM_NULL;
                if removed {
                    dispatch_to_bicktop(WM_APP_START_TOGGLE, &LAST_TOGGLE_TICK);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn tray_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id_subclass: usize,
    _ref_data: usize,
) -> LRESULT {
    if INTERCEPT_WIN.load(Ordering::Acquire) {
        if msg == WM_SYSCOMMAND && (wparam.0 & SC_TASKLIST_MASK) == SC_TASKLIST {
            dispatch_to_bicktop(WM_APP_START_TOGGLE, &LAST_TOGGLE_TICK);
            return LRESULT(0);
        }
        if msg == WM_HOTKEY && is_win_or_ctrl_esc_hotkey(wparam.0, lparam.0) {
            dispatch_to_bicktop(WM_APP_START_TOGGLE, &LAST_TOGGLE_TICK);
            return LRESULT(0);
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
