//! Core install and uninstall routines for `bicktop-setup.exe`.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use bicktop_core::{Settings, SettingsStore};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{Interface, PCWSTR, w};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PORTABLE_MARKER: &str = "bicktop.portable";
const CUSTOM_CONFIG_PATH_MARKER: &str = "bicktop.configpath";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Bicktop";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const CONTEXT_MENU_LABEL: &str = "导入至 Bicktop";
const EMBEDDED_BICKTOP_EXE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/embedded_bicktop.bin"));
const EMBEDDED_TAP_DLL: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/embedded_bicktop_tap.bin"));

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigMode {
    AppData,
    Portable,
    Custom,
}

#[derive(Clone, Debug)]
pub struct InstallOptions {
    pub install_dir: PathBuf,
    pub config_mode: ConfigMode,
    pub custom_config_dir: PathBuf,
    pub context_menu_enabled: bool,
    pub launch_on_startup: bool,
    pub create_start_shortcut: bool,
    pub launch_after_install: bool,
}

#[must_use]
pub fn default_install_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("Programs")
        .join("Bicktop")
}

#[must_use]
pub fn default_appdata_config_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("Bicktop")
}

#[must_use]
pub fn start_menu_shortcut_path() -> Option<PathBuf> {
    env::var_os("APPDATA").map(|appdata| {
        PathBuf::from(appdata)
            .join(r"Microsoft\Windows\Start Menu\Programs")
            .join("Bicktop.lnk")
    })
}

pub fn perform_install(options: &InstallOptions) -> Result<PathBuf, String> {
    let install_dir = &options.install_dir;
    if install_dir.as_os_str().is_empty() {
        return Err("安装目录不能为空".to_owned());
    }
    let config_dir = match options.config_mode {
        ConfigMode::AppData => default_appdata_config_dir(),
        ConfigMode::Portable => install_dir.clone(),
        ConfigMode::Custom => {
            if options.custom_config_dir.as_os_str().is_empty() {
                return Err("请选择或输入自定义配置文件目录".to_owned());
            }
            options.custom_config_dir.clone()
        }
    };

    // 1. Terminate any running bicktop.exe instance before overwriting binary.
    stop_running_bicktop();

    // 2. Create install directory and write bicktop.exe + uninstaller copy.
    fs::create_dir_all(install_dir)
        .map_err(|error| format!("无法创建安装目录 {}：{error}", install_dir.display()))?;
    let exe_path = install_dir.join("bicktop.exe");
    write_bicktop_binary(&exe_path)?;
    let _ = write_tap_dll(&install_dir.join("bicktop_tap.dll"));

    let uninstaller_path = install_dir.join("bicktop-uninstall.exe");
    if let Ok(self_exe) = env::current_exe()
        && self_exe != uninstaller_path
    {
        fs::copy(&self_exe, &uninstaller_path)
            .map_err(|error| format!("复制卸载程序失败：{error}"))?;
    }

    // 3. Configure storage marker files inside install_dir.
    let portable_marker = install_dir.join(PORTABLE_MARKER);
    let custom_marker = install_dir.join(CUSTOM_CONFIG_PATH_MARKER);
    match options.config_mode {
        ConfigMode::AppData => {
            let _ = fs::remove_file(&portable_marker);
            let _ = fs::remove_file(&custom_marker);
        }
        ConfigMode::Portable => {
            let _ = fs::remove_file(&custom_marker);
            fs::write(&portable_marker, b"portable\n")
                .map_err(|error| format!("写入便携模式标记失败：{error}"))?;
        }
        ConfigMode::Custom => {
            let _ = fs::remove_file(&portable_marker);
            fs::write(&custom_marker, format!("{}\n", config_dir.display()))
                .map_err(|error| format!("写入自定义配置目录标记失败：{error}"))?;
        }
    }

    // 4. Create config directory and save initial settings.json.
    fs::create_dir_all(&config_dir)
        .map_err(|error| format!("无法创建配置文件目录 {}：{error}", config_dir.display()))?;
    let settings_path = config_dir.join("settings.json");
    let is_fresh_config = !settings_path.exists();
    let store = SettingsStore::new(settings_path);
    let mut settings = store
        .load()
        .map(|outcome| outcome.settings)
        .unwrap_or_else(|_| Settings::default());
    if is_fresh_config {
        settings.onboarding_completed = false;
    }
    settings.launch_on_startup = options.launch_on_startup;
    settings.context_menu_enabled = options.context_menu_enabled;
    settings.sanitize();
    store
        .save(&settings)
        .map_err(|error| format!("保存默认设置失败：{error}"))?;

    // 5. Register or unregister Explorer context menu & startup entry.
    sync_context_menu(options.context_menu_enabled, &exe_path)?;
    sync_startup_run(options.launch_on_startup, &exe_path)?;

    // 6. Start Menu shortcut.
    if options.create_start_shortcut
        && let Some(shortcut) = start_menu_shortcut_path()
    {
        if let Some(parent) = shortcut.parent() {
            let _ = fs::create_dir_all(parent);
        }
        create_shortcut(&shortcut, &exe_path, install_dir, "Bicktop")?;
    }

    // 7. Register Uninstall entry in HKCU.
    register_uninstall_entry(install_dir, &exe_path, &uninstaller_path)?;

    // 8. Optionally launch Bicktop.
    if options.launch_after_install {
        let _ = Command::new(&exe_path).current_dir(install_dir).spawn();
    }

    Ok(exe_path)
}

/// Silently replaces binaries in an existing installation while preserving
/// all marker files, settings.json, tiles.json, and user data, then relaunches.
pub fn perform_silent_update(install_dir_override: Option<PathBuf>) -> Result<PathBuf, String> {
    let install_dir = install_dir_override
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| query_hkcu_string(UNINSTALL_KEY, w!("InstallLocation")).map(PathBuf::from))
        .unwrap_or_else(default_install_dir);
    fs::create_dir_all(&install_dir)
        .map_err(|error| format!("无法创建安装目录 {}：{error}", install_dir.display()))?;

    stop_running_bicktop();

    let exe_path = install_dir.join("bicktop.exe");
    let mut last_err = String::new();
    let mut wrote = false;
    for _ in 0..10 {
        match write_bicktop_binary(&exe_path) {
            Ok(()) => {
                wrote = true;
                break;
            }
            Err(err) => {
                last_err = err;
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
    }
    if !wrote {
        return Err(last_err);
    }

    let _ = write_tap_dll(&install_dir.join("bicktop_tap.dll"));

    let uninstaller_path = install_dir.join("bicktop-uninstall.exe");
    if let Ok(self_exe) = env::current_exe()
        && self_exe != uninstaller_path
    {
        let _ = fs::copy(&self_exe, &uninstaller_path);
    }

    if query_hkcu_string(UNINSTALL_KEY, w!("InstallLocation")).is_some()
        && let Ok(key) = create_hkcu_key(UNINSTALL_KEY)
    {
        let _ = set_reg_sz(key, w!("DisplayVersion"), env!("CARGO_PKG_VERSION"));
        let _ = unsafe { RegCloseKey(key) };
    }

    let _ = Command::new(&exe_path).current_dir(&install_dir).spawn();
    Ok(exe_path)
}

pub fn perform_uninstall(delete_config: bool) -> Result<(), String> {
    stop_running_bicktop();

    let install_dir = query_hkcu_string(UNINSTALL_KEY, w!("InstallLocation"))
        .map(PathBuf::from)
        .or_else(|| {
            env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf))
        });

    let config_dir = install_dir
        .as_deref()
        .map(resolve_installed_config_dir)
        .unwrap_or_else(default_appdata_config_dir);

    let dummy_exe = Path::new("bicktop.exe");
    let _ = sync_context_menu(false, dummy_exe);
    let _ = sync_startup_run(false, dummy_exe);
    restore_system_taskbar_appearance();

    if let Some(shortcut) = start_menu_shortcut_path() {
        let _ = fs::remove_file(shortcut);
    }

    delete_hkcu_tree(UNINSTALL_KEY);

    if let Some(dir) = install_dir {
        let _ = fs::remove_file(dir.join("bicktop.exe"));
        let _ = fs::remove_file(dir.join("bicktop_tap.dll"));
        let _ = fs::remove_file(dir.join(PORTABLE_MARKER));
        let _ = fs::remove_file(dir.join(CUSTOM_CONFIG_PATH_MARKER));
        if delete_config && config_dir != dir {
            let _ = fs::remove_dir_all(&config_dir);
        } else if delete_config {
            let _ = fs::remove_file(dir.join("settings.json"));
            let _ = fs::remove_file(dir.join("tiles.json"));
            let _ = fs::remove_dir_all(dir.join("icons"));
            let _ = fs::remove_dir_all(dir.join("backgrounds"));
            let _ = fs::remove_dir_all(dir.join("logs"));
        }
        // Schedule self-deletion of bicktop-uninstall.exe and empty install directory.
        if let Ok(self_exe) = env::current_exe() {
            let cmd = format!(
                "ping 127.0.0.1 -n 2 > nul & del /f /q \"{}\" & rmdir \"{}\"",
                self_exe.display(),
                dir.display()
            );
            let _ = Command::new("cmd.exe")
                .args(["/C", &cmd])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    } else if delete_config {
        let _ = fs::remove_dir_all(&config_dir);
    }

    Ok(())
}

fn resolve_installed_config_dir(install_dir: &Path) -> PathBuf {
    let custom = install_dir.join(CUSTOM_CONFIG_PATH_MARKER);
    if custom.is_file()
        && let Ok(raw) = fs::read_to_string(custom)
    {
        let trimmed = raw.trim().trim_start_matches('\u{feff}');
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if install_dir.join(PORTABLE_MARKER).is_file() {
        return install_dir.to_path_buf();
    }
    default_appdata_config_dir()
}

fn write_bicktop_binary(dest: &Path) -> Result<(), String> {
    if !EMBEDDED_BICKTOP_EXE.is_empty() {
        return fs::write(dest, EMBEDDED_BICKTOP_EXE)
            .map_err(|error| format!("写入 bicktop.exe 失败：{error}"));
    }
    // Fallback for unbundled builds: look for sibling bicktop.exe.
    let sibling = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("bicktop.exe")));
    if let Some(src) = sibling
        && src.is_file()
    {
        fs::copy(&src, dest).map_err(|error| format!("复制 bicktop.exe 失败：{error}"))?;
        return Ok(());
    }
    Err("安装包内未嵌入 bicktop.exe，且同目录未找到 bicktop.exe".to_owned())
}

fn write_tap_dll(dest: &Path) -> Result<(), String> {
    if !EMBEDDED_TAP_DLL.is_empty() {
        return fs::write(dest, EMBEDDED_TAP_DLL)
            .map_err(|error| format!("写入 bicktop_tap.dll 失败：{error}"));
    }
    let sibling = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("bicktop_tap.dll")));
    if let Some(src) = sibling
        && src.is_file()
    {
        fs::copy(&src, dest).map_err(|error| format!("复制 bicktop_tap.dll 失败：{error}"))?;
    }
    Ok(())
}

fn stop_running_bicktop() {
    // Try graceful shutdown first so Bicktop's WM_DESTROY can remove the overlay
    // and restore the native taskbar appearance cleanly.
    let _ = Command::new("taskkill.exe")
        .args(["/IM", "bicktop.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    std::thread::sleep(std::time::Duration::from_millis(400));
    let _ = Command::new("taskkill.exe")
        .args(["/IM", "bicktop.exe", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

fn restore_system_taskbar_appearance() {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, HWND_MESSAGE, SMTO_ABORTIFHUNG,
        SendMessageTimeoutW, WM_COPYDATA,
    };
    use windows::core::{BOOL, s};

    // Tell any resident bicktop_tap.dll inside explorer.exe to restore the native Start icon.
    if let Ok(tap) = unsafe {
        FindWindowExW(
            Some(HWND_MESSAGE),
            None,
            w!("Bicktop.TaskbarTapCtrl.v3"),
            PCWSTR::null(),
        )
    } && !tap.0.is_null()
    {
        let cds = COPYDATASTRUCT {
            dwData: 2, // CMD_RESTORE
            cbData: 0,
            lpData: std::ptr::null_mut(),
        };
        let mut ignored = 0_usize;
        unsafe {
            let _ = SendMessageTimeoutW(
                tap,
                WM_COPYDATA,
                WPARAM(0),
                LPARAM((&cds as *const COPYDATASTRUCT) as isize),
                SMTO_ABORTIFHUNG,
                500,
                Some(&mut ignored),
            );
        }
    }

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

    let Ok(user32) = (unsafe { GetModuleHandleW(w!("user32.dll")) }) else {
        return;
    };
    let Some(proc_addr) = (unsafe { GetProcAddress(user32, s!("SetWindowCompositionAttribute")) })
    else {
        return;
    };
    // SAFETY: Matches Windows' documented SetWindowCompositionAttribute signature.
    let set_attr: SetWindowCompositionAttributeFn = unsafe { std::mem::transmute(proc_addr) };
    let mut policy = AccentPolicy {
        accent_state: 0, // ACCENT_DISABLED
        accent_flags: 0,
        gradient_color: 0,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: 19, // WCA_ACCENT_POLICY
        pv_data: (&mut policy as *mut AccentPolicy).cast(),
        cb_data: std::mem::size_of::<AccentPolicy>(),
    };
    if let Ok(tray) = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }
        && !tray.0.is_null()
    {
        unsafe {
            let _ = set_attr(tray, &mut data);
            // Also restore the native Start child button in case Bicktop was force-killed.
            use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, SW_SHOW, ShowWindow};
            unsafe extern "system" fn show_start(hwnd: HWND, _lparam: LPARAM) -> BOOL {
                let mut buf = [0_u16; 64];
                let len = unsafe { GetClassNameW(hwnd, &mut buf) };
                if len > 0
                    && String::from_utf16_lossy(&buf[..len as usize]).eq_ignore_ascii_case("Start")
                {
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                }
                BOOL(1)
            }
            let _ = EnumChildWindows(Some(tray), Some(show_start), LPARAM(0));
        }
    }
    let ctx = (
        set_attr as usize,
        (&mut data as *mut WindowCompositionAttribData) as isize,
    );
    unsafe extern "system" fn restore_secondary(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let mut buf = [0_u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut buf) };
        if len > 0 && String::from_utf16_lossy(&buf[..len as usize]) == "Shell_SecondaryTrayWnd" {
            let &(fn_addr, data_addr) = unsafe { &*(lparam.0 as *const (usize, isize)) };
            let set_attr: SetWindowCompositionAttributeFn = unsafe { std::mem::transmute(fn_addr) };
            unsafe {
                let _ = set_attr(hwnd, data_addr as *mut WindowCompositionAttribData);
            }
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(
            Some(restore_secondary),
            LPARAM((&ctx as *const (usize, isize)) as isize),
        );
    }
}

fn sync_context_menu(enabled: bool, exe: &Path) -> Result<(), String> {
    for root in ["*", "Directory"] {
        let verb = format!(r"Software\Classes\{root}\shell\BicktopAdd");
        if enabled {
            let key = create_hkcu_key(&verb)?;
            let write = (|| {
                set_reg_sz(key, PCWSTR::null(), CONTEXT_MENU_LABEL)?;
                set_reg_sz(key, w!("MUIVerb"), CONTEXT_MENU_LABEL)?;
                let icon = format!("\"{}\",0", exe.display());
                set_reg_sz(key, w!("Icon"), &icon)
            })();
            let _ = unsafe { RegCloseKey(key) };
            write?;

            let cmd_path = format!(r"{verb}\command");
            let cmd_key = create_hkcu_key(&cmd_path)?;
            let cmd = format!("\"{}\" --add-tile \"%1\"", exe.display());
            let write_cmd = set_reg_sz(cmd_key, PCWSTR::null(), &cmd);
            let _ = unsafe { RegCloseKey(cmd_key) };
            write_cmd?;
        } else {
            delete_hkcu_tree(&verb);
        }
    }
    Ok(())
}

fn sync_startup_run(enabled: bool, exe: &Path) -> Result<(), String> {
    let key = create_hkcu_key(RUN_KEY)?;
    let result = if enabled {
        let cmd = format!("\"{}\"", exe.display());
        set_reg_sz(key, w!("Bicktop"), &cmd)
    } else {
        let _ = unsafe { RegDeleteValueW(key, w!("Bicktop")) };
        Ok(())
    };
    let _ = unsafe { RegCloseKey(key) };
    result
}

fn register_uninstall_entry(
    install_dir: &Path,
    exe_path: &Path,
    uninstaller_path: &Path,
) -> Result<(), String> {
    let key = create_hkcu_key(UNINSTALL_KEY)?;
    let uninstall_cmd = format!("\"{}\" --uninstall", uninstaller_path.display());
    let display_icon = format!("\"{}\",0", exe_path.display());
    let write = (|| {
        set_reg_sz(key, w!("DisplayName"), "Bicktop")?;
        set_reg_sz(key, w!("DisplayVersion"), env!("CARGO_PKG_VERSION"))?;
        set_reg_sz(key, w!("Publisher"), "Bicktop")?;
        set_reg_sz(key, w!("InstallLocation"), &install_dir.to_string_lossy())?;
        set_reg_sz(key, w!("DisplayIcon"), &display_icon)?;
        set_reg_sz(key, w!("UninstallString"), &uninstall_cmd)?;
        set_reg_dword(key, w!("NoModify"), 1)?;
        set_reg_dword(key, w!("NoRepair"), 1)
    })();
    let _ = unsafe { RegCloseKey(key) };
    write
}

fn create_shortcut(
    shortcut_path: &Path,
    target_exe: &Path,
    working_dir: &Path,
    description: &str,
) -> Result<(), String> {
    // SAFETY: Initialize COM for this apartment; balance with CoUninitialize.
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let need_uninit = com_hr.is_ok();
    let result = (|| {
        let link: IShellLinkW = unsafe {
            CoCreateInstance(
                &ShellLink,
                None::<&windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
        }
        .map_err(|error| format!("创建快捷方式对象失败：{error}"))?;
        let target_w = wide_null(&target_exe.to_string_lossy());
        let work_w = wide_null(&working_dir.to_string_lossy());
        let desc_w = wide_null(description);
        let save_w = wide_null(&shortcut_path.to_string_lossy());
        unsafe {
            link.SetPath(PCWSTR(target_w.as_ptr()))
                .map_err(|e| format!("设置快捷方式目标失败：{e}"))?;
            link.SetWorkingDirectory(PCWSTR(work_w.as_ptr()))
                .map_err(|e| format!("设置快捷方式工作目录失败：{e}"))?;
            link.SetDescription(PCWSTR(desc_w.as_ptr()))
                .map_err(|e| format!("设置快捷方式描述失败：{e}"))?;
            link.SetIconLocation(PCWSTR(target_w.as_ptr()), 0)
                .map_err(|e| format!("设置快捷方式图标失败：{e}"))?;
        }
        let persist: IPersistFile = link
            .cast()
            .map_err(|error| format!("获取 IPersistFile 失败：{error}"))?;
        unsafe { persist.Save(PCWSTR(save_w.as_ptr()), true) }
            .map_err(|error| format!("保存快捷方式失败：{error}"))
    })();
    if need_uninit {
        unsafe { CoUninitialize() };
    }
    result
}

fn create_hkcu_key(subkey: &str) -> Result<HKEY, String> {
    let wide = wide_null(subkey);
    let mut key = HKEY::default();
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
        Err(format!("打开注册表键失败（{subkey}）：{}", status.0))
    }
}

fn delete_hkcu_tree(subkey: &str) {
    let wide = wide_null(subkey);
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())) };
}

fn query_hkcu_string(subkey: &str, name: PCWSTR) -> Option<String> {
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
    let status = unsafe { RegQueryValueExW(key, name, None, None, None, Some(&mut bytes)) };
    if status != ERROR_SUCCESS || bytes < 2 {
        let _ = unsafe { RegCloseKey(key) };
        return None;
    }
    let mut buffer = vec![0_u8; bytes as usize];
    let status = unsafe {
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
    if status != ERROR_SUCCESS {
        return None;
    }
    let units: Vec<u16> = buffer
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect();
    let len = units.iter().position(|&ch| ch == 0).unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..len]))
}

fn set_reg_sz(key: HKEY, name: PCWSTR, value: &str) -> Result<(), String> {
    let wide: Vec<u16> = OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let bytes = unsafe {
        std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * size_of::<u16>())
    };
    let status = unsafe { RegSetValueExW(key, name, None, REG_SZ, Some(bytes)) };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("写入注册表字符串值失败：{}", status.0))
    }
}

fn set_reg_dword(key: HKEY, name: PCWSTR, value: u32) -> Result<(), String> {
    let bytes = value.to_le_bytes();
    let status = unsafe { RegSetValueExW(key, name, None, REG_DWORD, Some(&bytes)) };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("写入注册表数值失败：{}", status.0))
    }
}

pub fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
