//! Per-user Explorer right-click context menu registration ("添加至 Bicktop").
//!
//! Writes strictly under `HKCU\Software\Classes` so enabling or disabling the
//! menu item never requires administrator privileges.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use bicktop_core::ContextMenuScope;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW,
    RegSetValueExW,
};
use windows::core::{PCWSTR, w};

const DEFAULT_CLASSES_PREFIX: &str = r"Software\Classes";
const PREFIX_ENV: &str = "BICKTOP_CONTEXT_MENU_KEY_PREFIX";
const MENU_VERB_KEY: &str = "BicktopAdd";
const MENU_LABEL: &str = "导入至 Bicktop";
const ALL_ROOTS: [&str; 5] = ["*", "Directory", "lnkfile", "exefile", "InternetShortcut"];
const APP_SHORTCUT_ROOTS: [&str; 3] = ["lnkfile", "exefile", "InternetShortcut"];

static LAST_STATE: OnceLock<Mutex<Option<(String, String, ContextMenuScope)>>> = OnceLock::new();

pub fn sync_context_menu(scope: ContextMenuScope) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| format!("无法获取当前程序路径：{error}"))?;
    sync_context_menu_for_exe(scope, &exe)
}

pub fn sync_context_menu_for_exe(scope: ContextMenuScope, exe: &Path) -> Result<(), String> {
    let prefix = std::env::var(PREFIX_ENV).unwrap_or_else(|_| DEFAULT_CLASSES_PREFIX.to_owned());
    let exe_str = exe.to_string_lossy().into_owned();
    let state = LAST_STATE.get_or_init(|| Mutex::new(None));
    if state.lock().map_err(|error| error.to_string())?.as_ref()
        == Some(&(prefix.clone(), exe_str.clone(), scope))
    {
        return Ok(());
    }

    for root in ALL_ROOTS {
        let shell_path = format!(r"{prefix}\{root}\shell");
        let enable = match scope {
            ContextMenuScope::Off => false,
            ContextMenuScope::AppsAndShortcuts => APP_SHORTCUT_ROOTS.contains(&root),
            ContextMenuScope::AllFiles => true,
        };
        if enable {
            register_verb(&shell_path, exe)?;
        } else {
            unregister_verb(&shell_path)?;
        }
    }

    *state.lock().map_err(|error| error.to_string())? = Some((prefix, exe_str, scope));
    Ok(())
}

fn register_verb(shell_path: &str, exe: &Path) -> Result<(), String> {
    let verb_path = format!(r"{shell_path}\{MENU_VERB_KEY}");
    let verb_key = create_key(&verb_path)?;
    let write_verb = (|| {
        set_reg_sz(verb_key, PCWSTR::null(), MENU_LABEL)?;
        set_reg_sz(verb_key, w!("MUIVerb"), MENU_LABEL)?;
        let icon = format!("\"{}\",0", exe.display());
        set_reg_sz(verb_key, w!("Icon"), &icon)
    })();
    // SAFETY: verb_key was opened by create_key and is closed once.
    let _ = unsafe { RegCloseKey(verb_key) };
    write_verb?;

    let command_path = format!(r"{verb_path}\command");
    let command_key = create_key(&command_path)?;
    let command = format!("\"{}\" --add-tile \"%1\"", exe.display());
    let write_cmd = set_reg_sz(command_key, PCWSTR::null(), &command);
    // SAFETY: command_key was opened by create_key and is closed once.
    let _ = unsafe { RegCloseKey(command_key) };
    write_cmd
}

fn unregister_verb(shell_path: &str) -> Result<(), String> {
    let verb_path = format!(r"{shell_path}\{MENU_VERB_KEY}");
    let wide = wide_null(&verb_path);
    // SAFETY: wide is NUL-terminated and targets only HKCU\...\BicktopAdd.
    let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())) };
    if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("删除资源管理器右键菜单失败：{}", status.0))
    }
}

fn create_key(subkey: &str) -> Result<HKEY, String> {
    let wide = wide_null(subkey);
    let mut key = HKEY::default();
    // SAFETY: wide is NUL-terminated and key is a valid output handle pointer.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide.as_ptr()),
            None,
            PCWSTR::null(),
            Default::default(),
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(key)
    } else {
        Err(format!(
            "创建右键菜单注册表键失败（{subkey}）：{}",
            status.0
        ))
    }
}

fn set_reg_sz(key: HKEY, name: PCWSTR, value: &str) -> Result<(), String> {
    let wide: Vec<u16> = OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: wide contains the trailing NUL and stays alive across the call.
    let bytes = unsafe {
        std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * size_of::<u16>())
    };
    let status = unsafe { RegSetValueExW(key, name, None, REG_SZ, Some(bytes)) };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("写入右键菜单注册表值失败：{}", status.0))
    }
}

fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{KEY_READ, RegOpenKeyExW, RegQueryValueExW};

    fn query_string(subkey: &str, name: PCWSTR) -> Option<String> {
        let wide = wide_null(subkey);
        let mut key = HKEY::default();
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide.as_ptr()),
                None,
                KEY_READ,
                &mut key,
            )
        };
        if opened != ERROR_SUCCESS {
            return None;
        }
        let mut bytes = 0_u32;
        let queried = unsafe { RegQueryValueExW(key, name, None, None, None, Some(&mut bytes)) };
        if queried != ERROR_SUCCESS || bytes < 2 {
            let _ = unsafe { RegCloseKey(key) };
            return None;
        }
        let mut buffer = vec![0_u8; bytes as usize];
        let queried = unsafe {
            RegQueryValueExW(
                key,
                name,
                None,
                None,
                Some(buffer.as_mut_ptr()),
                Some(&mut bytes),
            )
        };
        let _ = unsafe { RegCloseKey(key) };
        if queried != ERROR_SUCCESS {
            return None;
        }
        let units: Vec<u16> = buffer
            .as_chunks::<2>()
            .0
            .iter()
            .map(|chunk| u16::from_le_bytes(*chunk))
            .collect();
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }

    #[test]
    fn context_menu_registry_round_trips_isolated_prefix() {
        let prefix = format!(r"Software\Bicktop\Tests\ContextMenu-{}", std::process::id());
        // SAFETY: Isolated HKCU prefix unique to this test process.
        unsafe { std::env::set_var(PREFIX_ENV, &prefix) };
        let fake_exe = Path::new(r"C:\Apps\Bicktop\bicktop.exe");

        sync_context_menu_for_exe(ContextMenuScope::AppsAndShortcuts, fake_exe)
            .expect("register shortcuts context menu");
        for root in APP_SHORTCUT_ROOTS {
            let verb = format!(r"{prefix}\{root}\shell\{MENU_VERB_KEY}");
            let cmd = format!(r"{verb}\command");
            assert_eq!(
                query_string(&verb, w!("MUIVerb")).as_deref(),
                Some(MENU_LABEL)
            );
            assert_eq!(
                query_string(&cmd, PCWSTR::null()).as_deref(),
                Some("\"C:\\Apps\\Bicktop\\bicktop.exe\" --add-tile \"%1\"")
            );
        }
        assert!(
            query_string(
                &format!(r"{prefix}\*\shell\{MENU_VERB_KEY}"),
                PCWSTR::null()
            )
            .is_none()
        );

        sync_context_menu_for_exe(ContextMenuScope::AllFiles, fake_exe)
            .expect("register all files context menu");
        for root in ALL_ROOTS {
            let verb = format!(r"{prefix}\{root}\shell\{MENU_VERB_KEY}");
            assert_eq!(
                query_string(&verb, w!("MUIVerb")).as_deref(),
                Some(MENU_LABEL)
            );
        }

        sync_context_menu_for_exe(ContextMenuScope::Off, fake_exe)
            .expect("unregister context menu");
        for root in ALL_ROOTS {
            let verb = format!(r"{prefix}\{root}\shell\{MENU_VERB_KEY}");
            assert!(query_string(&verb, PCWSTR::null()).is_none());
        }

        let wide = wide_null(&prefix);
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())) };
        unsafe { std::env::remove_var(PREFIX_ENV) };
    }
}
