//! Read-only synchronization of the current user's and public Windows desktops.
//!
//! This module is the only place where P2 touches Shell/COM APIs. It never
//! writes, moves, or deletes desktop entries; `bicktop-core` owns all merging,
//! stable IDs, and persistence decisions.

use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use bicktop_core::tiles::natural_name_cmp;
use bicktop_core::{DesktopTileCandidate, TileSourceKind};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_PublicDesktop, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    SLGP_RAWPATH, SLR_NO_UI, SLR_NOSEARCH, SLR_NOTRACK, SLR_NOUPDATE,
};
use windows::core::{GUID, IUnknown, Interface, PCWSTR, PWSTR};

const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x0002_1401_0000_0000_c000_0000_0000_0046);
const SHORTCUT_PATH_CAPACITY: usize = 32_768;

struct CoTaskMemString(PWSTR);

impl Drop for CoTaskMemString {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: This wrapper only owns pointers returned by
            // SHGetKnownFolderPath, which must be released with CoTaskMemFree.
            unsafe {
                CoTaskMemFree(Some(self.0.0.cast_const().cast::<c_void>()));
            }
        }
    }
}

struct ComApartment {
    should_uninitialize: bool,
}

impl ComApartment {
    fn new() -> Self {
        // SAFETY: CoInitializeEx has no pointer preconditions. A positive
        // S_FALSE result still increments this thread's COM reference count.
        let should_uninitialize = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        Self {
            should_uninitialize,
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.should_uninitialize {
            // SAFETY: Matches the successful CoInitializeEx call in `new`.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Enumerate desktop entries from both Shell known folders in deterministic
/// folder-first/natural-name order.
///
/// The function resolves `.lnk` files through `IShellLinkW` with UI, update,
/// search, and tracking disabled. If decoding a shortcut fails, the shortcut
/// path itself is kept so the tile remains visible and never blocks startup.
pub fn scan_desktop_candidates() -> io::Result<Vec<DesktopTileCandidate>> {
    let _apartment = ComApartment::new();
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut root_errors = Vec::new();
    for (folder_id, label) in [
        (&FOLDERID_Desktop, "用户桌面"),
        (&FOLDERID_PublicDesktop, "公共桌面"),
    ] {
        match known_folder_path(folder_id) {
            Ok(path) => {
                if !roots.iter().any(|existing| same_path(existing, &path)) {
                    roots.push(path);
                }
            }
            Err(error) => root_errors.push(format!("{label}：{error}")),
        }
    }
    if roots.is_empty() {
        return Err(io::Error::other(format!(
            "无法定位桌面目录：{}",
            root_errors.join("；")
        )));
    }

    let mut candidates = Vec::new();
    let mut scan_errors = Vec::new();
    for root in &roots {
        if let Err(error) = scan_directory(root, &mut candidates) {
            scan_errors.push(format!("{}：{error}", root.display()));
        }
    }
    if candidates.is_empty() && scan_errors.len() == roots.len() {
        return Err(io::Error::other(format!(
            "无法读取桌面目录：{}",
            scan_errors.join("；")
        )));
    }
    sort_candidates(&mut candidates);
    Ok(candidates)
}

fn known_folder_path(folder_id: &GUID) -> io::Result<PathBuf> {
    // SAFETY: `folder_id` points to a valid static GUID and no access token is
    // requested. The returned PWSTR is immediately wrapped for deterministic
    // CoTaskMemFree cleanup.
    let raw = unsafe { SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None) }
        .map_err(|error| io::Error::other(error.to_string()))?;
    let owned = CoTaskMemString(raw);
    // SAFETY: `owned` contains the live NUL-terminated buffer returned above;
    // `to_string` only reads it and does not take ownership.
    let value = unsafe { owned.0.to_string() }
        .map_err(|error| io::Error::other(format!("桌面路径 UTF-16 无效：{error}")))?;
    Ok(PathBuf::from(value))
}

fn same_path(left: &Path, right: &Path) -> bool {
    left.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .eq_ignore_ascii_case(right.to_string_lossy().trim_end_matches(['\\', '/']))
}

fn scan_directory(root: &Path, output: &mut Vec<DesktopTileCandidate>) -> io::Result<()> {
    for entry in std::fs::read_dir(root)? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let source_path = entry.path();
        let source_name = entry.file_name().to_string_lossy().into_owned();
        if source_name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let is_shortcut = source_path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"));
        let resolved_shortcut = is_shortcut
            .then(|| resolve_shortcut(&source_path))
            .flatten()
            .filter(|path| !path.as_os_str().is_empty());
        let target_path = resolved_shortcut
            .as_deref()
            .unwrap_or(source_path.as_path());
        let kind = classify_desktop_target(target_path);
        let title_override = is_shortcut
            .then(|| shortcut_display_name(&source_path))
            .filter(|value| !value.is_empty());
        output.push(DesktopTileCandidate::new(
            target_path.to_string_lossy().into_owned(),
            kind,
            title_override,
        ));
    }
    Ok(())
}

fn shortcut_display_name(path: &Path) -> String {
    path.file_stem()
        .and_then(|value| value.to_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("")
        .to_owned()
}

fn resolve_shortcut(path: &Path) -> Option<PathBuf> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: The ShellLink coclass is registered by Windows and the returned
    // interface owns its COM lifetime. There is intentionally no outer object.
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&CLSID_SHELL_LINK, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }
            .ok()?;
    let persist: IPersistFile = link.cast().ok()?;
    // SAFETY: `wide` is a live NUL-terminated UTF-16 path and `persist` is a
    // live interface obtained from `link`.
    unsafe { persist.Load(PCWSTR(wide.as_ptr()), STGM_READ) }.ok()?;
    let resolve_flags = SLR_NO_UI | SLR_NOUPDATE | SLR_NOSEARCH | SLR_NOTRACK;
    // Resolve may fail for a stale or offline link. Its stored target below is
    // still preferable to dropping the shortcut from the tile board.
    // SAFETY: `link` is live and a null owner HWND suppresses any owner UI.
    let _ = unsafe { link.Resolve(HWND::default(), resolve_flags.0 as u32) };
    let mut buffer = vec![0_u16; SHORTCUT_PATH_CAPACITY];
    // SAFETY: `buffer` is writable for its full length, `pfd` may be null per
    // IShellLinkW::GetPath, and `link` remains live for this call.
    unsafe { link.GetPath(&mut buffer, null_mut(), SLGP_RAWPATH.0 as u32) }.ok()?;
    let length = buffer.iter().position(|unit| *unit == 0)?;
    (length > 0).then(|| PathBuf::from(OsString::from_wide(&buffer[..length])))
}

/// Classify a desktop target from filesystem metadata and its extension.
#[must_use]
pub fn classify_desktop_target(path: &Path) -> TileSourceKind {
    let is_directory = std::fs::metadata(path).is_ok_and(|metadata| metadata.is_dir());
    if is_directory {
        return TileSourceKind::Folder;
    }
    let target = path.to_string_lossy();
    if target
        .trim()
        .get(.."shell:appsfolder\\".len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("shell:appsfolder\\"))
    {
        return TileSourceKind::Application;
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some(
            "exe" | "com" | "msi" | "msc" | "bat" | "cmd" | "ps1" | "url" | "lnk" | "appref-ms",
        ) => TileSourceKind::Application,
        _ => TileSourceKind::File,
    }
}

/// Sort candidate tiles by folder first, then natural title/target order.
pub fn sort_candidates(candidates: &mut [DesktopTileCandidate]) {
    candidates.sort_by(|left, right| {
        let left_folder = left.kind == TileSourceKind::Folder;
        let right_folder = right.kind == TileSourceKind::Folder;
        right_folder
            .cmp(&left_folder)
            .then_with(|| natural_name_cmp(&candidate_title(left), &candidate_title(right)))
            .then_with(|| natural_name_cmp(&left.target, &right.target))
    });
}

fn candidate_title(candidate: &DesktopTileCandidate) -> String {
    if let Some(title) = candidate
        .title_override
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
    {
        return title.to_owned();
    }
    let path = Path::new(candidate.target.trim());
    if candidate.kind == TileSourceKind::Application {
        path.file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or(candidate.target.as_str())
            .to_owned()
    } else {
        path.file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(candidate.target.as_str())
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "bicktop-desktop-tiles-{label}-{}-{sequence}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn create_shortcut(link_path: &Path, target_path: &Path) {
        let _apartment = ComApartment::new();
        // SAFETY: ShellLink is a registered Windows coclass and the returned
        // interface owns its COM lifetime.
        let link: IShellLinkW =
            unsafe { CoCreateInstance(&CLSID_SHELL_LINK, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }
                .expect("create ShellLink instance");
        let target_wide: Vec<u16> = target_path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `target_wide` is a live NUL-terminated UTF-16 path and `link`
        // remains live for the call.
        unsafe { link.SetPath(PCWSTR(target_wide.as_ptr())) }.expect("set shortcut target");
        let persist: IPersistFile = link.cast().expect("query IPersistFile");
        let link_wide: Vec<u16> = link_path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `link_wide` is a live NUL-terminated UTF-16 path and `persist`
        // is obtained from the live ShellLink object above.
        unsafe { persist.Save(PCWSTR(link_wide.as_ptr()), true) }.expect("save .lnk file");
    }

    fn directory_snapshot(path: &Path) -> BTreeMap<OsString, Option<u64>> {
        std::fs::read_dir(path)
            .expect("read snapshot directory")
            .map(|entry| {
                let entry = entry.expect("read snapshot entry");
                let metadata = entry.metadata().ok().map(|metadata| metadata.len());
                (entry.file_name(), metadata)
            })
            .collect()
    }

    #[test]
    fn classify_desktop_target_distinguishes_folders_apps_and_files() {
        let temp = TempDir::new("classify");
        let folder = temp.path().join("Folder");
        std::fs::create_dir_all(&folder).expect("create folder");

        assert_eq!(classify_desktop_target(&folder), TileSourceKind::Folder);
        for name in [
            "app.exe",
            "legacy.com",
            "installer.msi",
            "console.msc",
            "launcher.bat",
            "script.cmd",
            "script.ps1",
            "website.url",
            "shortcut.lnk",
            "clickonce.appref-ms",
        ] {
            assert_eq!(
                classify_desktop_target(&temp.path().join(name)),
                TileSourceKind::Application,
                "{name}"
            );
        }
        assert_eq!(
            classify_desktop_target(Path::new(r"shell:AppsFolder\Contoso.App_123!App")),
            TileSourceKind::Application
        );
        assert_eq!(
            classify_desktop_target(&temp.path().join("notes.txt")),
            TileSourceKind::File
        );
        assert_eq!(
            classify_desktop_target(&temp.path().join("photo.png")),
            TileSourceKind::File
        );
    }

    #[test]
    fn sort_candidates_puts_folders_first_then_natural_order() {
        let mut candidates = vec![
            DesktopTileCandidate::new(r"C:\work\app10.exe", TileSourceKind::Application, None),
            DesktopTileCandidate::new(r"C:\work\item10", TileSourceKind::Folder, None),
            DesktopTileCandidate::new(r"C:\work\notes.txt", TileSourceKind::File, None),
            DesktopTileCandidate::new(r"C:\work\item2", TileSourceKind::Folder, None),
            DesktopTileCandidate::new(r"C:\work\app2.exe", TileSourceKind::Application, None),
            DesktopTileCandidate::new(
                r"C:\work\app1.exe",
                TileSourceKind::Application,
                Some("Zed".to_owned()),
            ),
            DesktopTileCandidate::new(
                r"shell:AppsFolder\Contoso.App!App",
                TileSourceKind::Application,
                Some("Beta".to_owned()),
            ),
        ];
        sort_candidates(&mut candidates);
        let titles: Vec<String> = candidates
            .iter()
            .map(|candidate| {
                candidate
                    .title_override
                    .clone()
                    .unwrap_or_else(|| candidate_title(candidate))
            })
            .collect();
        assert_eq!(
            titles,
            vec![
                "item2",
                "item10",
                "app2",
                "app10",
                "Beta",
                "notes.txt",
                "Zed",
            ]
        );
        assert_eq!(candidates[0].kind, TileSourceKind::Folder);
        assert_eq!(candidates[1].kind, TileSourceKind::Folder);
        assert_eq!(candidates[2].kind, TileSourceKind::Application);
    }

    #[test]
    fn scan_directory_is_read_only_ignores_desktop_ini_and_resolves_shortcuts() {
        let _apartment = ComApartment::new();
        let temp = TempDir::new("scan");
        let folder = temp.path().join("Projects");
        let note = temp.path().join("Notes.txt");
        let target = temp.path().join("Tool.exe");
        let shortcut = temp.path().join("Shortcut.lnk");
        let broken = temp.path().join("Broken.lnk");
        std::fs::create_dir_all(&folder).expect("create folder");
        std::fs::write(&note, b"hello").expect("write note");
        std::fs::write(&target, b"MZ").expect("write target");
        std::fs::write(temp.path().join("desktop.ini"), b"[.ShellClassInfo]").expect("write ini");
        std::fs::write(&broken, b"not a shell link").expect("write broken link");
        create_shortcut(&shortcut, &target);

        let before = directory_snapshot(temp.path());
        let mut scanned = Vec::new();
        scan_directory(temp.path(), &mut scanned).expect("scan temp desktop");
        sort_candidates(&mut scanned);
        let after = directory_snapshot(temp.path());

        assert_eq!(before, after, "scanning must not modify desktop entries");
        assert!(
            scanned
                .iter()
                .all(|candidate| !candidate.target.contains("desktop.ini")),
            "desktop.ini must be ignored"
        );
        assert_eq!(scanned.len(), 5);

        let folder_entry = scanned
            .iter()
            .find(|candidate| candidate.target == folder.to_string_lossy())
            .expect("folder candidate");
        assert_eq!(folder_entry.kind, TileSourceKind::Folder);

        let note_entry = scanned
            .iter()
            .find(|candidate| candidate.target == note.to_string_lossy())
            .expect("file candidate");
        assert_eq!(note_entry.kind, TileSourceKind::File);

        let resolved = scanned
            .iter()
            .find(|candidate| candidate.title_override.as_deref() == Some("Shortcut"))
            .expect("resolved shortcut candidate");
        assert_eq!(resolved.target, target.to_string_lossy());
        assert_eq!(resolved.kind, TileSourceKind::Application);

        let fallback = scanned
            .iter()
            .find(|candidate| candidate.title_override.as_deref() == Some("Broken"))
            .expect("fallback shortcut candidate");
        assert_eq!(fallback.target, broken.to_string_lossy());
        assert_eq!(fallback.kind, TileSourceKind::Application);
    }

    #[test]
    fn real_desktop_scan_is_read_only_and_deterministically_sorted() {
        let candidates = scan_desktop_candidates().expect("scan real desktops");
        let repeated = scan_desktop_candidates().expect("rescan real desktops");
        assert_eq!(candidates, repeated, "desktop scan must be deterministic");
        for candidate in &candidates {
            assert!(!candidate.target.is_empty());
            assert!(!candidate.target.contains('\0'));
            if let Some(title) = &candidate.title_override {
                assert!(!title.contains('\0'));
            }
        }
        let mut seen_non_folder = false;
        for pair in candidates.windows(2) {
            if pair[0].kind == TileSourceKind::Folder {
                assert!(
                    !seen_non_folder,
                    "folder tiles must precede non-folder tiles"
                );
            } else {
                seen_non_folder = true;
            }
            if pair[0].kind == TileSourceKind::Folder && pair[1].kind == TileSourceKind::Folder {
                assert!(
                    natural_name_cmp(&candidate_title(&pair[0]), &candidate_title(&pair[1]))
                        != std::cmp::Ordering::Greater,
                    "folders must be in natural order"
                );
            }
        }
    }
}
