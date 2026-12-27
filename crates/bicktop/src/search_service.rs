//! Low-priority, low-memory background system search indexer.
//!
//! Phase 1 (20-40 ms): enumerates `FOLDERID_AppsFolder` (both Win32 and UWP apps)
//!   plus Start Menu `.lnk` shortcuts so `打开文件位置` resolves cleanly.
//! Phase 2 (bounded background walk): indexes `%APPDATA%\Microsoft\Windows\Recent`
//!   `.lnk` targets and user folders (`Desktop`, `Documents`, `Downloads`,
//!   `Pictures`, `OneDrive`, `Music`, `Videos`) up to depth 5 / 40,000 entries.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bicktop_core::{RecentSearchHistory, SysSearchItem, SysSearchKind, builtin_settings_items};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellLinkW, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{PCWSTR, PWSTR};

use crate::window::WM_APP_SEARCH_INDEX_READY;

const MAX_FILE_ENTRIES: usize = 40_000;
const MAX_WALK_DEPTH: usize = 5;

const PHOTO_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "ico", "tif", "tiff", "heic", "avif", "svg",
];

const DOC_EXTS: &[&str] = &[
    "txt", "md", "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "csv", "json", "toml", "yaml",
    "yml", "xml", "html", "htm", "css", "js", "ts", "py", "rs", "c", "cpp", "h", "cs", "java",
    "go", "ps1", "bat", "cmd", "sh", "ini", "log", "rtf", "odt", "zip", "7z", "rar", "mp3", "wav",
    "flac", "mp4", "mkv", "mov", "avi", "qm",
];

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "$recycle.bin",
    "system volume information",
    "appdata",
    "__pycache__",
    ".cargo",
    ".rustup",
    ".cache",
];

pub struct SearchService {
    catalog: Arc<RwLock<Vec<SysSearchItem>>>,
    rx: Receiver<Vec<SysSearchItem>>,
    hwnd: isize,
    started: bool,
}

impl SearchService {
    #[must_use]
    pub fn new() -> Self {
        let (_tx, rx) = mpsc::channel();
        Self {
            catalog: Arc::new(RwLock::new(builtin_settings_items())),
            rx,
            hwnd: 0,
            started: false,
        }
    }

    pub fn start(&mut self, hwnd: HWND) {
        self.hwnd = hwnd.0 as isize;
        if self.started || hwnd.0.is_null() {
            return;
        }
        self.started = true;
        let (tx, rx) = mpsc::channel();
        self.rx = rx;
        let notify_hwnd = hwnd.0 as isize;
        let _ = std::thread::Builder::new()
            .name("bicktop-search-index".to_owned())
            .spawn(move || {
                // Keep indexing strictly below normal priority so UI stays 60fps.
                unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                }

                // Phase 1: Settings + Apps (instant)
                let mut items = builtin_settings_items();
                let start_links = collect_start_menu_links();
                let apps = enumerate_apps_folder(&start_links);
                let mut seen_targets: HashSet<String> =
                    items.iter().map(|i| i.target.to_lowercase()).collect();
                for app in apps {
                    if seen_targets.insert(app.target.to_lowercase()) {
                        items.push(app);
                    }
                }
                let _ = tx.send(items.clone());
                if notify_hwnd != 0 {
                    let _ = unsafe {
                        PostMessageW(
                            Some(HWND(notify_hwnd as *mut _)),
                            WM_APP_SEARCH_INDEX_READY,
                            WPARAM(1),
                            LPARAM(0),
                        )
                    };
                }

                // Phase 2: Recent shortcuts + bounded user folders
                std::thread::sleep(Duration::from_millis(80));
                let mut file_items = collect_recent_items(&mut seen_targets);
                collect_user_folder_items(&mut file_items, &mut seen_targets);
                items.extend(file_items);
                let _ = tx.send(items);
                if notify_hwnd != 0 {
                    let _ = unsafe {
                        PostMessageW(
                            Some(HWND(notify_hwnd as *mut _)),
                            WM_APP_SEARCH_INDEX_READY,
                            WPARAM(2),
                            LPARAM(0),
                        )
                    };
                }

                unsafe { CoUninitialize() };
            });
    }

    pub fn poll_updates(&self) -> bool {
        let mut latest = None;
        while let Ok(batch) = self.rx.try_recv() {
            latest = Some(batch);
        }
        if let Some(items) = latest {
            if let Ok(mut guard) = self.catalog.write() {
                *guard = items;
            }
            true
        } else {
            false
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> Vec<SysSearchItem> {
        self.catalog.read().map(|g| g.clone()).unwrap_or_default()
    }
}

impl Default for SearchService {
    fn default() -> Self {
        Self::new()
    }
}

pub fn search_history_path() -> PathBuf {
    crate::config_dir::active_config_dir().join("search_history.json")
}

#[must_use]
pub fn load_search_history() -> RecentSearchHistory {
    RecentSearchHistory::load(&search_history_path())
}

pub fn save_search_history(history: &RecentSearchHistory) {
    let _ = history.save(&search_history_path());
}

fn collect_start_menu_links() -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let mut roots = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push(PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    if let Some(prog) = std::env::var_os("ProgramData") {
        roots.push(PathBuf::from(prog).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    for root in roots {
        walk_links(&root, 0, &mut map);
    }
    map
}

fn walk_links(dir: &Path, depth: usize, out: &mut HashMap<String, PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_links(&path, depth + 1, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            out.entry(stem.to_lowercase()).or_insert(path);
        }
    }
}

fn pwstr_to_string_and_free(pwstr: PWSTR) -> Option<String> {
    if pwstr.is_null() {
        return None;
    }
    let text = unsafe { pwstr.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(pwstr.0.cast())) };
    text
}

fn enumerate_apps_folder(start_links: &HashMap<String, PathBuf>) -> Vec<SysSearchItem> {
    let mut apps = Vec::new();
    let Ok(folder): Result<IShellItem, _> =
        (unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) })
    else {
        return apps;
    };
    let Ok(enumerator): Result<IEnumShellItems, _> =
        (unsafe { folder.BindToHandler(None, &BHID_EnumItems) })
    else {
        return apps;
    };
    let mut batch: [Option<IShellItem>; 16] = Default::default();
    let mut fetched = 0_u32;
    while unsafe { enumerator.Next(&mut batch, Some(&mut fetched)) }.is_ok() && fetched > 0 {
        for slot in batch.iter_mut().take(fetched as usize) {
            let Some(item) = slot.take() else {
                continue;
            };
            let Some(title) = (unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) })
                .ok()
                .and_then(pwstr_to_string_and_free)
            else {
                continue;
            };
            let Some(parsing) = (unsafe { item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) })
                .ok()
                .and_then(pwstr_to_string_and_free)
            else {
                continue;
            };
            if title.trim().is_empty() || parsing.trim().is_empty() {
                continue;
            }
            let lnk_path = start_links.get(&title.to_lowercase());
            let parsing_path = Path::new(&parsing);
            let is_fs_path = parsing_path.is_absolute() && parsing_path.exists();
            let (kind, target, file_location, package_family) = if is_fs_path {
                (
                    SysSearchKind::DesktopApp,
                    parsing.clone(),
                    Some(parsing.clone()),
                    None,
                )
            } else if let Some(lnk) = lnk_path {
                (
                    SysSearchKind::DesktopApp,
                    lnk.to_string_lossy().into_owned(),
                    Some(lnk.to_string_lossy().into_owned()),
                    None,
                )
            } else {
                let pfn = parsing
                    .split('!')
                    .next()
                    .and_then(|prefix| prefix.contains('_').then(|| prefix.to_owned()));
                (
                    SysSearchKind::UwpApp,
                    format!("shell:AppsFolder\\{parsing}"),
                    None,
                    pfn,
                )
            };
            let modified_ms = file_location
                .as_deref()
                .and_then(|p| fs::metadata(p).ok())
                .map(|m| file_modified_ms(&m))
                .unwrap_or(0);
            apps.push(SysSearchItem {
                id: format!("app:{parsing}"),
                title,
                subtitle: "应用".to_owned(),
                target,
                kind,
                keywords: parsing,
                package_family,
                file_location,
                modified_ms,
                size_bytes: None,
            });
        }
    }
    apps
}

fn resolve_lnk_target(path: &Path) -> Option<PathBuf> {
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let persist: IPersistFile = windows_core::Interface::cast(&link).ok()?;
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe { persist.Load(PCWSTR(wide.as_ptr()), STGM_READ) }.ok()?;
    let mut buf = [0_u16; 520];
    if unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), 0) }.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    let resolved = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    resolved.exists().then_some(resolved)
}

fn collect_recent_items(seen_targets: &mut HashSet<String>) -> Vec<SysSearchItem> {
    let mut out = Vec::new();
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return out;
    };
    let recent_dir = PathBuf::from(appdata).join("Microsoft\\Windows\\Recent");
    let Ok(rd) = fs::read_dir(&recent_dir) else {
        return out;
    };
    for entry in rd.flatten().take(120) {
        let path = entry.path();
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            continue;
        }
        let Some(target_path) = resolve_lnk_target(&path) else {
            continue;
        };
        if let Some(item) = classify_fs_entry(&target_path, seen_targets) {
            out.push(item);
        }
    }
    out
}

fn collect_user_folder_items(out: &mut Vec<SysSearchItem>, seen_targets: &mut HashSet<String>) {
    let mut roots = Vec::new();
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let base = PathBuf::from(profile);
        for sub in [
            "Desktop",
            "Documents",
            "Downloads",
            "Pictures",
            "OneDrive",
            "Music",
            "Videos",
        ] {
            let dir = base.join(sub);
            if dir.is_dir() {
                roots.push(dir);
            }
        }
    }
    let mut count = out.len();
    for root in roots {
        if count >= MAX_FILE_ENTRIES {
            break;
        }
        walk_user_dir(&root, 0, &mut count, out, seen_targets);
    }
}

fn walk_user_dir(
    dir: &Path,
    depth: usize,
    count: &mut usize,
    out: &mut Vec<SysSearchItem>,
    seen_targets: &mut HashSet<String>,
) {
    if depth > MAX_WALK_DEPTH || *count >= MAX_FILE_ENTRIES {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if *count >= MAX_FILE_ENTRIES {
            break;
        }
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let is_dir = entry.file_type().ok().is_some_and(|t| t.is_dir());
        if is_dir {
            let lower = name.to_lowercase();
            if SKIP_DIRS.contains(&lower.as_str()) {
                continue;
            }
            if let Some(item) = classify_fs_entry(&path, seen_targets) {
                out.push(item);
                *count += 1;
            }
            walk_user_dir(&path, depth + 1, count, out, seen_targets);
        } else if let Some(item) = classify_fs_entry(&path, seen_targets) {
            out.push(item);
            *count += 1;
        }
    }
}

fn classify_fs_entry(path: &Path, seen_targets: &mut HashSet<String>) -> Option<SysSearchItem> {
    let target = path.to_string_lossy().into_owned();
    let key = target.to_lowercase();
    if !seen_targets.insert(key) {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    let title = path.file_name()?.to_string_lossy().into_owned();
    let modified_ms = file_modified_ms(&meta);
    if meta.is_dir() {
        let parent_hint = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        let subtitle = if parent_hint.is_empty() {
            "文件夹".to_owned()
        } else {
            format!("文件夹 · {parent_hint}")
        };
        return Some(SysSearchItem {
            id: format!("dir:{target}"),
            title,
            subtitle,
            target: target.clone(),
            kind: SysSearchKind::Folder,
            keywords: String::new(),
            package_family: None,
            file_location: Some(target),
            modified_ms,
            size_bytes: None,
        });
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let kind = if PHOTO_EXTS.contains(&ext.as_str()) {
        SysSearchKind::Photo
    } else if DOC_EXTS.contains(&ext.as_str()) {
        SysSearchKind::Document
    } else {
        return None;
    };
    let parent_hint = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let subtitle = if parent_hint.is_empty() {
        format!("{} · {}", ext.to_uppercase(), kind.type_label())
    } else {
        format!("{} 文件 · {}", ext.to_uppercase(), parent_hint)
    };
    Some(SysSearchItem {
        id: format!("file:{target}"),
        title,
        subtitle,
        target: target.clone(),
        kind,
        keywords: String::new(),
        package_family: None,
        file_location: Some(target),
        modified_ms,
        size_bytes: Some(meta.len()),
    })
}

fn file_modified_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t: SystemTime| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}
