use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW,
    RegSetValueExW,
};
use windows::core::{PCWSTR, w};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_KEY_ENV: &str = "BICKTOP_RUN_KEY_OVERRIDE";
const VALUE_NAME: PCWSTR = w!("Bicktop");
static LAST_STATE: OnceLock<Mutex<Option<(String, bool)>>> = OnceLock::new();

pub fn sync_launch_on_startup(enabled: bool) -> Result<(), String> {
    let subkey = std::env::var(RUN_KEY_ENV).unwrap_or_else(|_| RUN_KEY.to_owned());
    let state = LAST_STATE.get_or_init(|| Mutex::new(None));
    if state.lock().map_err(|error| error.to_string())?.as_ref() == Some(&(subkey.clone(), enabled))
    {
        return Ok(());
    }
    let subkey_wide: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let mut key = HKEY::default();
    // SAFETY: The subkey is live NUL-terminated UTF-16 and key is a valid out pointer.
    let result = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_wide.as_ptr()),
            None,
            PCWSTR::null(),
            Default::default(),
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
    };
    if result != ERROR_SUCCESS {
        return Err(format!("打开开机启动注册表键失败：{}", result.0));
    }
    let operation = if enabled {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let command = format!("\"{}\"", executable.display());
        let wide: Vec<u16> = OsStr::new(&command)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * size_of::<u16>())
        };
        // SAFETY: The UTF-16 buffer includes its terminator and remains live through the call.
        let status = unsafe { RegSetValueExW(key, VALUE_NAME, None, REG_SZ, Some(bytes)) };
        (status == ERROR_SUCCESS)
            .then_some(())
            .ok_or_else(|| format!("写入开机启动注册表值失败：{}", status.0))
    } else {
        // SAFETY: key is open with write access and VALUE_NAME is static.
        let status = unsafe { RegDeleteValueW(key, VALUE_NAME) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("删除开机启动注册表值失败：{}", status.0))
        }
    };
    // SAFETY: key was opened successfully above and is closed exactly once.
    let _ = unsafe { RegCloseKey(key) };
    operation?;
    *state.lock().map_err(|error| error.to_string())? = Some((subkey, enabled));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{
        KEY_QUERY_VALUE, KEY_READ, RegDeleteKeyW, RegOpenKeyExW, RegQueryValueExW,
    };

    #[test]
    fn startup_registry_round_trips_an_isolated_test_key() {
        let suffix = format!("Software\\Bicktop\\Tests\\Run-{}", std::process::id());
        // SAFETY: Test modules serialize environment access and the key is scoped below HKCU.
        unsafe { std::env::set_var(RUN_KEY_ENV, &suffix) };
        sync_launch_on_startup(true).expect("enable isolated startup");
        let wide: Vec<u16> = suffix.encode_utf16().chain(std::iter::once(0)).collect();
        let mut key = HKEY::default();
        // SAFETY: wide is NUL-terminated and key is a valid out pointer.
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide.as_ptr()),
                None,
                KEY_QUERY_VALUE,
                &mut key,
            )
        };
        assert_eq!(opened, ERROR_SUCCESS);
        let mut byte_count = 0_u32;
        // SAFETY: The first query obtains the required byte length.
        let queried =
            unsafe { RegQueryValueExW(key, VALUE_NAME, None, None, None, Some(&mut byte_count)) };
        assert_eq!(queried, ERROR_SUCCESS);
        assert!(byte_count > 2);
        // SAFETY: key was opened above.
        let _ = unsafe { RegCloseKey(key) };
        sync_launch_on_startup(false).expect("disable isolated startup");
        // SAFETY: Reads a test-only key below HKCU and uses the expected access mask.
        let read = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide.as_ptr()),
                None,
                KEY_READ,
                &mut key,
            )
        };
        assert_eq!(read, ERROR_SUCCESS);
        let missing =
            unsafe { RegQueryValueExW(key, VALUE_NAME, None, None, None, Some(&mut byte_count)) };
        assert_eq!(missing, ERROR_FILE_NOT_FOUND);
        let _ = unsafe { RegCloseKey(key) };
        // SAFETY: Removes only the empty, process-specific key created by this test.
        let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())) };
        // SAFETY: Environment mutation is confined to this serialized test process.
        unsafe { std::env::remove_var(RUN_KEY_ENV) };
    }
}
