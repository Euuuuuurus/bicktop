//! Execution handlers for system search contextual actions (`打开`, `以管理员身份运行`,
//! `打开文件位置`, `固定到开始屏幕`, `固定到任务栏`, `应用设置`, `打分并评价`, `共享`, `卸载`).

use std::path::Path;

use bicktop_core::{SysSearchAction, SysSearchItem, SysSearchKind, Tile, TileSourceKind};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegEnumKeyExW,
    RegOpenKeyExW, RegQueryValueExW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use crate::app::App;
use crate::app::copy_text_to_clipboard;

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn shell_execute_open(hwnd: HWND, target: &str, verb: PCWSTR, args: Option<&str>) -> bool {
    let target_w = wide_null(target);
    let args_w = args.map(wide_null);
    let params = args_w
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let hinst = unsafe {
        ShellExecuteW(
            Some(hwnd),
            verb,
            PCWSTR(target_w.as_ptr()),
            params,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (hinst.0 as isize) > 32 {
        return true;
    }
    if target.to_lowercase().starts_with("shell:") {
        let exp = wide_null("explorer.exe");
        let h2 = unsafe {
            ShellExecuteW(
                Some(hwnd),
                w!("open"),
                PCWSTR(exp.as_ptr()),
                PCWSTR(target_w.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        return (h2.0 as isize) > 32;
    }
    false
}

pub fn execute_system_search_action(app: &mut App, item: &SysSearchItem, action: SysSearchAction) {
    let hwnd = app.hwnd;
    match action {
        SysSearchAction::Open => {
            if item.kind == SysSearchKind::Calculator {
                copy_text_to_clipboard(hwnd, &item.target);
                app.status_text = format!("已复制结果：{}", item.target);
                app.status_is_error = false;
                return;
            }
            if shell_execute_open(hwnd, &item.target, w!("open"), None) {
                app.record_search_history(item.clone());
                let _ = app.close_nav_panel();
                if app.run_mode == bicktop_core::RunMode::Start {
                    crate::start_mode::request_collapse();
                }
            } else {
                app.status_text = format!("无法打开：{}", item.title);
                app.status_is_error = true;
            }
        }
        SysSearchAction::RunAsAdmin => {
            let ok = if item.target.to_lowercase().starts_with("shell:") {
                shell_execute_open(hwnd, &item.target, w!("runas"), None)
                    || shell_execute_open(hwnd, "explorer.exe", w!("runas"), Some(&item.target))
            } else {
                shell_execute_open(hwnd, &item.target, w!("runas"), None)
            };
            if ok {
                app.record_search_history(item.clone());
                let _ = app.close_nav_panel();
                if app.run_mode == bicktop_core::RunMode::Start {
                    crate::start_mode::request_collapse();
                }
            } else {
                app.status_text = format!("无法以管理员身份运行：{}", item.title);
                app.status_is_error = true;
            }
        }
        SysSearchAction::OpenFileLocation => {
            let loc = item.file_location.as_deref().unwrap_or(&item.target);
            if Path::new(loc).exists() {
                let arg = format!("/select,\"{loc}\"");
                let _ = shell_execute_open(hwnd, "explorer.exe", w!("open"), Some(&arg));
                let _ = app.close_nav_panel();
                if app.run_mode == bicktop_core::RunMode::Start {
                    crate::start_mode::request_collapse();
                }
            } else {
                app.status_text = "未找到文件所在位置".to_owned();
                app.status_is_error = true;
            }
        }
        SysSearchAction::PinToStart => {
            let already = app
                .tile_board
                .tiles
                .iter()
                .any(|t| t.target.eq_ignore_ascii_case(&item.target));
            if !already {
                let kind = match item.kind {
                    SysSearchKind::DesktopApp | SysSearchKind::UwpApp => {
                        TileSourceKind::Application
                    }
                    SysSearchKind::Folder => TileSourceKind::Folder,
                    _ => TileSourceKind::File,
                };
                let group_id = app
                    .tile_board
                    .groups
                    .first()
                    .map(|g| g.id.clone())
                    .unwrap_or_else(|| "default".to_owned());
                let mut tile =
                    Tile::new(kind, &item.target, app.settings.default_tile_size, group_id);
                tile.title_override = Some(item.title.clone());
                app.push_undo_snapshot();
                app.tile_board.tiles.push(tile);
                app.tiles_pending = true;
                app.refresh_list_model();
                app.sync_visible_icons();
                app.status_text = format!("已固定到 Bicktop：{}", item.title);
                app.status_is_error = false;
            }
        }
        SysSearchAction::UnpinFromStart => {
            let before = app.tile_board.tiles.len();
            app.push_undo_snapshot();
            app.tile_board
                .tiles
                .retain(|t| !t.target.eq_ignore_ascii_case(&item.target));
            if app.tile_board.tiles.len() != before {
                app.selection.retain_valid(app.tile_board.tiles.len());
                app.tiles_pending = true;
                app.refresh_list_model();
                app.status_text = format!("已取消固定：{}", item.title);
                app.status_is_error = false;
            }
        }
        SysSearchAction::PinToTaskbar => {
            if let Some(loc) = item.file_location.as_deref()
                && Path::new(loc).exists()
            {
                let arg = format!("/select,\"{loc}\"");
                let _ = shell_execute_open(hwnd, "explorer.exe", w!("open"), Some(&arg));
                app.status_text = "请在资源管理器右键 → 固定到任务栏".to_owned();
                app.status_is_error = false;
            } else {
                let _ = shell_execute_open(hwnd, "ms-settings:taskbar", w!("open"), None);
                app.status_text = "已打开任务栏设置".to_owned();
                app.status_is_error = false;
            }
        }
        SysSearchAction::AppSettings => {
            let _ = shell_execute_open(hwnd, "ms-settings:appsfeatures", w!("open"), None);
            let _ = app.close_nav_panel();
        }
        SysSearchAction::RateAndReview => {
            if let Some(pfn) = &item.package_family {
                let uri = format!("ms-windows-store://review/?PFN={pfn}");
                let _ = shell_execute_open(hwnd, &uri, w!("open"), None);
            } else {
                let _ = shell_execute_open(hwnd, "ms-windows-store://home", w!("open"), None);
            }
            let _ = app.close_nav_panel();
        }
        SysSearchAction::Share | SysSearchAction::CopyPath => {
            copy_text_to_clipboard(hwnd, &item.target);
            app.status_text = format!("已复制：{}", item.title);
            app.status_is_error = false;
        }
        SysSearchAction::Uninstall => {
            if let Some(cmd) = find_uninstall_command(&item.title) {
                let _ = launch_command_line(hwnd, &cmd);
                let _ = app.close_nav_panel();
            } else {
                let _ = shell_execute_open(hwnd, "ms-settings:appsfeatures", w!("open"), None);
                let _ = app.close_nav_panel();
            }
        }
    }
}

fn launch_command_line(hwnd: HWND, cmd: &str) -> bool {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return false;
    }
    let (exe, args) = if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            (&rest[..end], rest[end + 1..].trim())
        } else {
            (rest, "")
        }
    } else if let Some(sp) = trimmed.find(' ') {
        (&trimmed[..sp], trimmed[sp + 1..].trim())
    } else {
        (trimmed, "")
    };
    shell_execute_open(hwnd, exe, w!("open"), (!args.is_empty()).then_some(args))
}

fn find_uninstall_command(display_name: &str) -> Option<String> {
    let needle = display_name.trim().to_lowercase();
    if needle.is_empty() {
        return None;
    }
    let roots: &[(HKEY, PCWSTR)] = &[
        (
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        ),
        (
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        ),
        (
            HKEY_CURRENT_USER,
            w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        ),
    ];
    for &(root, subkey) in roots {
        let mut hkey = HKEY::default();
        if unsafe { RegOpenKeyExW(root, subkey, Some(0), KEY_READ, &mut hkey) }.is_err() {
            continue;
        }
        let mut index = 0_u32;
        loop {
            let mut name_buf = [0_u16; 256];
            let mut name_len = name_buf.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    hkey,
                    index,
                    Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            index += 1;
            if status.is_err() {
                break;
            }
            let mut entry_key = HKEY::default();
            if unsafe {
                RegOpenKeyExW(
                    hkey,
                    PCWSTR(name_buf.as_ptr()),
                    Some(0),
                    KEY_READ,
                    &mut entry_key,
                )
            }
            .is_err()
            {
                continue;
            }
            let found = read_reg_string(entry_key, w!("DisplayName"))
                .is_some_and(|dn| dn.trim().to_lowercase() == needle);
            let cmd = if found {
                read_reg_string(entry_key, w!("UninstallString"))
            } else {
                None
            };
            let _ = unsafe { RegCloseKey(entry_key) };
            if let Some(cmd) = cmd {
                let _ = unsafe { RegCloseKey(hkey) };
                return Some(cmd);
            }
        }
        let _ = unsafe { RegCloseKey(hkey) };
    }
    None
}

fn read_reg_string(hkey: HKEY, value_name: PCWSTR) -> Option<String> {
    let mut reg_type = REG_SZ;
    let mut size = 0_u32;
    if unsafe {
        RegQueryValueExW(
            hkey,
            value_name,
            None,
            Some(&mut reg_type),
            None,
            Some(&mut size),
        )
    }
    .is_err()
        || size == 0
    {
        return None;
    }
    let mut buf = vec![0_u16; (size as usize).div_ceil(2)];
    if unsafe {
        RegQueryValueExW(
            hkey,
            value_name,
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .is_err()
    {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]);
    (!text.is_empty()).then_some(text)
}
