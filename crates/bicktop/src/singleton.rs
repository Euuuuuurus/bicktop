use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;

use bicktop_core::RunMode;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::System::DataExchange::{COPYDATASTRUCT, GlobalAddAtomW, GlobalDeleteAtom};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetPropW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetPropW,
    WM_APP, WM_COPYDATA,
};
use windows::core::{BOOL, PCWSTR};

const DEFAULT_MUTEX_NAME: &str = "Local\\Bicktop.Singleton";
const MUTEX_ENV: &str = "BICKTOP_SINGLETON_NAME";
const FORWARD_SUMMON: u32 = 4;
pub const COPYDATA_ADD_TILE: usize = 0x4254_0001;
static FORWARD_WINDOW: AtomicIsize = AtomicIsize::new(0);

pub struct SingletonGuard {
    handle: HANDLE,
    property: u16,
}

impl SingletonGuard {
    pub fn attach_window(&self, window: HWND) -> Result<(), String> {
        // SAFETY: The global atom identifies this singleton and the primary HWND is live.
        let marker = HANDLE(std::ptr::dangling_mut::<core::ffi::c_void>());
        let key = PCWSTR(self.property as usize as *const u16);
        unsafe { SetPropW(window, key, Some(marker)) }
            .map_err(|error| format!("注册单实例转发目标失败：{error}"))
    }
}

impl Drop for SingletonGuard {
    fn drop(&mut self) {
        // SAFETY: The guard owns exactly one handle returned by CreateMutexW.
        let _ = unsafe { CloseHandle(self.handle) };
        // SAFETY: The guard owns one reference to the atom created by GlobalAddAtomW.
        let _ = unsafe { GlobalDeleteAtom(self.property) };
    }
}

pub enum SingletonResult {
    Primary(SingletonGuard),
    Forwarded,
}

pub fn acquire(mode_override: Option<RunMode>) -> Result<SingletonResult, String> {
    let name = std::env::var(MUTEX_ENV).unwrap_or_else(|_| DEFAULT_MUTEX_NAME.to_owned());
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: The wide name is NUL-terminated. A global atom is visible in every process.
    let property = unsafe { GlobalAddAtomW(PCWSTR(wide.as_ptr())) };
    if property == 0 {
        return Err("注册单实例窗口属性失败".to_owned());
    }
    // SAFETY: The wide name is live and NUL-terminated for the duration of the call.
    let mutex = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
        .map_err(|error| format!("创建单实例互斥体失败：{error}"))?;
    // SAFETY: GetLastError reports the result of the immediately preceding Win32 call.
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if !already_running {
        return Ok(SingletonResult::Primary(SingletonGuard {
            handle: mutex,
            property,
        }));
    }
    // SAFETY: This process owns the duplicate mutex handle and no longer needs it.
    let _ = unsafe { CloseHandle(mutex) };
    // SAFETY: This process no longer needs its temporary atom reference after forwarding.
    let _ = unsafe { GlobalDeleteAtom(property) };
    forward_to_primary(&wide, mode_override)?;
    Ok(SingletonResult::Forwarded)
}

pub fn forward_add_tile(path: &Path) -> bool {
    let name = std::env::var(MUTEX_ENV).unwrap_or_else(|_| DEFAULT_MUTEX_NAME.to_owned());
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: wide is NUL-terminated for the duration of the call.
    let property = unsafe { GlobalAddAtomW(PCWSTR(wide.as_ptr())) };
    if property == 0 {
        return false;
    }
    let delivered = match locate_primary_window(property) {
        Ok(window) if !window.0.is_null() => {
            let text = path.to_string_lossy();
            let bytes = text.as_bytes();
            let payload = COPYDATASTRUCT {
                dwData: COPYDATA_ADD_TILE,
                cbData: bytes.len() as u32,
                lpData: bytes.as_ptr().cast_mut().cast::<c_void>(),
            };
            // SAFETY: Synchronous WM_COPYDATA sends a read-only UTF-8 slice to the live primary HWND.
            let mut result: usize = 0;
            let sent = unsafe {
                SendMessageTimeoutW(
                    window,
                    WM_COPYDATA,
                    WPARAM(0),
                    LPARAM((&payload as *const COPYDATASTRUCT) as isize),
                    SMTO_ABORTIFHUNG,
                    1500,
                    Some(&mut result),
                )
            };
            sent.0 != 0 && result != 0
        }
        _ => false,
    };
    // SAFETY: Releases the temporary atom reference acquired above.
    let _ = unsafe { GlobalDeleteAtom(property) };
    delivered
}

fn forward_to_primary(name: &[u16], mode_override: Option<RunMode>) -> Result<(), String> {
    let command = mode_override.map_or(FORWARD_SUMMON, |mode| match mode {
        RunMode::Desktop => 2,
        RunMode::Start => 3,
    });
    // SAFETY: The mutex name remains NUL-terminated in the caller-owned slice.
    let property = unsafe { GlobalAddAtomW(PCWSTR(name.as_ptr())) };
    if property == 0 {
        return Err("注册单实例转发属性失败".to_owned());
    }
    for _ in 0..75 {
        // SAFETY: The global atom identifies the singleton and the returned HWND is borrowed.
        let window = locate_primary_window(property);
        if let Ok(window) = window
            && !window.0.is_null()
        {
            // SAFETY: The primary instance owns the discovered window. Only scalar command data
            // crosses the process boundary, and the timeout prevents a hung peer blocking startup.
            unsafe {
                let result = SendMessageTimeoutW(
                    window,
                    WM_APP,
                    WPARAM(command as usize),
                    Default::default(),
                    SMTO_ABORTIFHUNG,
                    1500,
                    None,
                );
                if result.0 == 0 {
                    return Err("向已运行实例转发参数超时或失败".to_owned());
                }
            };
            // SAFETY: This process owns the temporary atom reference created above.
            let _ = unsafe { GlobalDeleteAtom(property) };
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: This process owns the temporary atom reference created above.
    let _ = unsafe { GlobalDeleteAtom(property) };
    Err("已有 Bicktop 实例运行，但无法定位其窗口".to_owned())
}

fn locate_primary_window(property: u16) -> Result<HWND, windows::core::Error> {
    FORWARD_WINDOW.store(0, Ordering::Release);
    // Explorer mode changes make the shell HWND a child, so enumerate both levels.
    // SAFETY: The global atom identifies this singleton and callbacks store a live HWND.
    let _ = unsafe { EnumWindows(Some(find_top_window), LPARAM(property as usize as isize)) };
    let value = FORWARD_WINDOW.load(Ordering::Acquire);
    if value == 0 {
        Err(windows::core::Error::from_thread())
    } else {
        Ok(HWND(value as *mut _))
    }
}

unsafe extern "system" fn find_top_window(hwnd: HWND, key: LPARAM) -> BOOL {
    // SAFETY: The property key is kept alive by the synchronous enumeration caller.
    if unsafe { window_owns_singleton(hwnd, key) } {
        FORWARD_WINDOW.store(hwnd.0 as isize, Ordering::Release);
        return BOOL(0);
    }
    // SAFETY: hwnd is a live top-level window supplied by EnumWindows.
    unsafe {
        let _ = EnumChildWindows(Some(hwnd), Some(find_child_window), key);
    }
    BOOL(i32::from(FORWARD_WINDOW.load(Ordering::Acquire) == 0))
}

unsafe extern "system" fn find_child_window(hwnd: HWND, key: LPARAM) -> BOOL {
    // SAFETY: The property key is kept alive by the synchronous enumeration caller.
    if unsafe { window_owns_singleton(hwnd, key) } {
        FORWARD_WINDOW.store(hwnd.0 as isize, Ordering::Release);
        return BOOL(0);
    }
    BOOL(1)
}

unsafe fn window_owns_singleton(hwnd: HWND, key: LPARAM) -> bool {
    // SAFETY: The enumeration caller obtained this numeric global atom.
    let property = unsafe { GetPropW(hwnd, PCWSTR(key.0 as *const u16)) };
    !property.0.is_null()
}
