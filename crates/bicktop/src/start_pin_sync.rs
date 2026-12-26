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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartMenuSyncReport {
    pub discovered: usize,
    pub added: usize,
    pub existing: usize,
}

const START_MENU_GROUP_ID: &str = "start-menu";
const START_MENU_GROUP_TITLE: &str = "开始菜单";
const MAX_SCAN_DEPTH: usize = 8;

/// Scans `%APPDATA%\Microsoft\Windows\Start Menu` recursively for `.lnk` and `.url` shortcuts.
pub fn scan_user_start_menu_shortcuts() -> Result<Vec<PathBuf>, String> {
    let appdata = std::env::var_os("APPDATA").ok_or_else(|| "找不到环境变量 APPDATA".to_owned())?;
    let root = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu");
    if !root.is_dir() {
        return Err(format!("开始菜单目录不存在：{}", root.display()));
    }
    scan_shortcuts_in_dir(&root)
}

/// Recursively collects `.lnk` and `.url` files inside `root`, skipping symlink directories.
pub fn scan_shortcuts_in_dir(root: &std::path::Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    collect_shortcuts(root, 0, &mut out)?;
    out.sort_by(|a, b| {
        let an = a.file_name().and_then(|s| s.to_str()).unwrap_or_default();
        let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or_default();
        bicktop_core::tiles::natural_name_cmp(an, bn).then_with(|| a.cmp(b))
    });
    Ok(out)
}

fn collect_shortcuts(
    dir: &std::path::Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if depth > MAX_SCAN_DEPTH {
        return Ok(());
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            if depth == 0 {
                return Err(format!("读取目录 {} 失败：{error}", dir.display()));
            }
            return Ok(());
        }
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() && !file_type.is_symlink() {
            let _ = collect_shortcuts(&path, depth + 1, out);
        } else if file_type.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("lnk") || ext.eq_ignore_ascii_case("url")
                })
        {
            out.push(path);
        }
    }
    Ok(())
}

/// Merges discovered Start Menu shortcuts into the `"start-menu"` group with deduplication.
pub fn merge_start_menu_shortcuts(
    board: &mut TileBoard,
    paths: &[PathBuf],
    default_size: bicktop_core::TileSize,
) -> StartMenuSyncReport {
    if !board.groups.iter().any(|g| g.id == START_MENU_GROUP_ID) {
        board.groups.push(bicktop_core::TileGroup {
            id: START_MENU_GROUP_ID.to_owned(),
            title: START_MENU_GROUP_TITLE.to_owned(),
            collapsed: false,
        });
    }
    let mut existing_targets: std::collections::HashSet<String> = board
        .tiles
        .iter()
        .map(|tile| normalize_target_key(&tile.target))
        .collect();
    let mut existing_ids: std::collections::HashSet<String> =
        board.tiles.iter().map(|tile| tile.id.clone()).collect();
    let mut report = StartMenuSyncReport {
        discovered: paths.len(),
        ..StartMenuSyncReport::default()
    };
    for path in paths {
        let target = path.to_string_lossy().into_owned();
        let key = normalize_target_key(&target);
        if key.is_empty() {
            continue;
        }
        if !existing_targets.insert(key) {
            report.existing += 1;
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"));
        let kind = if is_lnk {
            bicktop_core::TileSourceKind::Application
        } else {
            bicktop_core::TileSourceKind::File
        };
        let mut tile = bicktop_core::Tile::new(kind, target, default_size, START_MENU_GROUP_ID);
        tile.title_override = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::trim)
            .filter(|stem| !stem.is_empty())
            .map(str::to_owned);
        let base_id = tile.id.clone();
        let mut suffix = 2usize;
        while !existing_ids.insert(tile.id.clone()) {
            tile.id = format!("{base_id}-{suffix}");
            suffix += 1;
        }
        board.tiles.push(tile);
        report.added += 1;
    }
    report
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

    #[test]
    fn scans_shortcuts_recursively_and_merges_idempotently() {
        let dir = std::env::temp_dir().join(format!(
            "bicktop-start-menu-scan-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        let sub = dir.join("Programs").join("Dev");
        std::fs::create_dir_all(&sub).expect("mkdir");
        let lnk = sub.join("Editor.lnk");
        let url = dir.join("Programs").join("Docs.url");
        let txt = dir.join("Programs").join("Ignore.txt");
        std::fs::write(&lnk, b"").expect("write lnk");
        std::fs::write(&url, b"").expect("write url");
        std::fs::write(&txt, b"").expect("write txt");

        let found = scan_shortcuts_in_dir(&dir).expect("scan");
        assert_eq!(found.len(), 2);

        let mut board = TileBoard::default();
        let first = merge_start_menu_shortcuts(&mut board, &found, bicktop_core::TileSize::Medium);
        assert_eq!(first.discovered, 2);
        assert_eq!(first.added, 2);
        assert_eq!(first.existing, 0);
        assert!(board.groups.iter().any(|g| g.id == START_MENU_GROUP_ID));

        let second = merge_start_menu_shortcuts(&mut board, &found, bicktop_core::TileSize::Medium);
        assert_eq!(second.added, 0);
        assert_eq!(second.existing, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
