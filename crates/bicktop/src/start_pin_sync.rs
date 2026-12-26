use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bicktop_core::{
    StartPinSyncReport, StartPinnedItem, TileBoard, TileBoardStore, TileLoadState,
    normalize_target_key, parse_start_layout, start_pin_stable_id, sync_start_pinned_tiles,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST,
    FileOpenDialog, IFileOpenDialog, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{IUnknown, PCWSTR};

const EXPORT_TIMEOUT: Duration = Duration::from_secs(5);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ERROR_CANCELLED_HRESULT: i32 = 0x8007_04C7_u32 as i32;

/// Runs `Export-StartLayout` in a hidden, timed PowerShell process, parses the
/// pinned list, and always deletes the temporary export file.
pub fn export_start_layout_items() -> Result<Vec<StartPinnedItem>, String> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let temporary_directory = local_app_data.join("Bicktop").join("temp");
    std::fs::create_dir_all(&temporary_directory)
        .map_err(|error| format!("创建开始布局临时目录失败：{error}"))?;
    let sequence = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    let export_path = temporary_directory.join(format!(
        "start-layout-{}-{sequence}.json",
        std::process::id()
    ));
    let escaped_path = export_path.to_string_lossy().replace('\'', "''");
    let script = format!("Export-StartLayout -Path '{escaped_path}'");
    let mut child = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("无法启动 Export-StartLayout：{error}"))?;
    let deadline = Instant::now() + EXPORT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&export_path);
                return Err("Export-StartLayout 超时（5 秒）".to_owned());
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&export_path);
                return Err(format!("等待 Export-StartLayout 失败：{error}"));
            }
        }
    };
    let output = child
        .wait_with_output()
        .map_err(|error| format!("读取 Export-StartLayout 输出失败：{error}"))?;
    let result = if !status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(format!(
            "Export-StartLayout 不可用{}",
            if stderr.is_empty() {
                format!("（退出码 {}）", status.code().unwrap_or(-1))
            } else {
                format!("：{stderr}")
            }
        ))
    } else {
        std::fs::read(&export_path)
            .map_err(|error| format!("读取开始布局导出失败：{error}"))
            .and_then(|bytes| parse_start_layout(&bytes))
    };
    let _ = std::fs::remove_file(&export_path);
    result
}

/// Converts manually selected Start Menu shortcuts into the same stable item
/// shape used by the Export-StartLayout path.
#[must_use]
pub fn manual_start_items(paths: &[PathBuf]) -> Vec<StartPinnedItem> {
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    for path in paths {
        let target = path.to_string_lossy().into_owned();
        let key = normalize_target_key(&target);
        let stable_id = start_pin_stable_id(&key);
        if key.is_empty() || !seen.insert(stable_id.clone()) {
            continue;
        }
        let title = path
            .file_stem()
            .and_then(|value| value.to_str())
            .map(str::to_owned);
        items.push(StartPinnedItem {
            stable_id,
            target,
            title,
        });
    }
    items
}

pub fn choose_start_menu_shortcuts(owner: HWND) -> Result<Vec<PathBuf>, String> {
    // SAFETY: The main window runs in an OLE apartment before this dialog.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }
            .map_err(|error| error.to_string())?;
    let filters = [COMDLG_FILTERSPEC {
        pszName: windows::core::w!("开始菜单程序"),
        pszSpec: windows::core::w!("*.lnk"),
    }];
    // SAFETY: Filter strings are static and the live dialog accepts options.
    unsafe {
        dialog
            .SetFileTypes(&filters)
            .and_then(|()| dialog.SetFileTypeIndex(1))
            .and_then(|()| {
                let options = dialog.GetOptions()?;
                dialog.SetOptions(
                    options
                        | FOS_ALLOWMULTISELECT
                        | FOS_FORCEFILESYSTEM
                        | FOS_FILEMUSTEXIST
                        | FOS_PATHMUSTEXIST,
                )
            })
            .map_err(|error| error.to_string())?;
    }
    if let Some(folder) = start_menu_programs_folder() {
        let wide = wide_null(&folder.to_string_lossy());
        // SAFETY: `wide` is NUL-terminated and COM is initialized.
        if let Ok(item) = unsafe {
            SHCreateItemFromParsingName::<_, _, windows::Win32::UI::Shell::IShellItem>(
                PCWSTR(wide.as_ptr()),
                None::<&windows::Win32::System::Com::IBindCtx>,
            )
        } {
            // SAFETY: Both shell items are live and owned by this thread.
            let _ = unsafe { dialog.SetFolder(&item) };
        }
    }
    match unsafe { dialog.Show(Some(owner)) } {
        Ok(()) => {}
        Err(error) if error.code().0 == ERROR_CANCELLED_HRESULT => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    }
    let results = unsafe { dialog.GetResults() }.map_err(|error| error.to_string())?;
    let count = unsafe { results.GetCount() }.map_err(|error| error.to_string())?;
    let mut paths = Vec::with_capacity(count as usize);
    for index in 0..count {
        let item = unsafe { results.GetItemAt(index) }.map_err(|error| error.to_string())?;
        let raw =
            unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(|error| error.to_string())?;
        let value = unsafe { raw.to_string() }.map_err(|error| error.to_string());
        // SAFETY: GetDisplayName allocates with CoTaskMemAlloc.
        unsafe { CoTaskMemFree(Some(raw.0.cast::<c_void>())) };
        paths.push(PathBuf::from(value?));
    }
    Ok(paths)
}

fn start_menu_programs_folder() -> Option<PathBuf> {
    for variable in ["APPDATA", "ProgramData"] {
        if let Some(root) = std::env::var_os(variable) {
            let candidate = PathBuf::from(root)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
    }
    None
}

fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn merge_exported_items(
    board: &mut TileBoard,
    items: &[StartPinnedItem],
) -> StartPinSyncReport {
    sync_start_pinned_tiles(board, items)
}

pub(crate) fn run_cli_from_args() -> Option<Result<(), String>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|argument| argument == "--sync-start-pins") {
        return None;
    }
    Some(run_sync_cli())
}

fn run_sync_cli() -> Result<(), String> {
    let store = TileBoardStore::new(crate::app::tiles_path());
    let outcome = store.load().map_err(|error| error.to_string())?;
    if outcome.state == TileLoadState::Corrupt {
        return Err("tiles.json 处于损坏保护状态，拒绝覆盖".to_owned());
    }
    let items = export_start_layout_items()?;
    let mut board = outcome.board;
    let report = merge_exported_items(&mut board, &items);
    board.sanitize();
    store.save(&board).map_err(|error| error.to_string())?;
    println!("start_pins={}", items.len());
    println!("start_pins_added={}", report.added);
    println!("start_pins_existing={}", report.existing);
    println!("start_pins_marked_missing={}", report.marked_missing);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_shortcuts_use_stable_deduplicated_ids() {
        let first = PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Tool.lnk");
        let duplicate =
            PathBuf::from(r"c:/programdata/microsoft/windows/start menu/programs/TOOL.LNK");
        let items = manual_start_items(&[first, duplicate]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title.as_deref(), Some("Tool"));
        assert!(!items[0].stable_id.is_empty());
    }
}
