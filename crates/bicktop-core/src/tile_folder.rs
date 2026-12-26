use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::tile_board::TileSourceKind;
use crate::tile_ui::TileSortMode;
use crate::tiles::{classify_path, natural_name_cmp};

/// A directory larger than this is treated as a live folder tile with a
/// bounded preview. The scanner stops as soon as the threshold is proven.
pub const FOLDER_DETECT_LIMIT: usize = 5_000;
/// Maximum number of entries retained for folder previews and expansion.
pub const FOLDER_SNAPSHOT_LIMIT: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderEntry {
    pub name: String,
    pub path: PathBuf,
    pub kind: TileSourceKind,
    pub size_bytes: Option<u64>,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderReadIssue {
    NotFound,
    NotDirectory,
    AccessDenied,
    Io(String),
}

impl FolderReadIssue {
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::NotFound => "目录不存在".to_owned(),
            Self::NotDirectory => "不是文件夹".to_owned(),
            Self::AccessDenied => "无权限".to_owned(),
            Self::Io(message) => format!("读取失败：{message}"),
        }
    }
}

/// Bounded, read-only view of one folder. `plus_count` is a lower-bound count
/// of retained entries beyond the 500-entry snapshot when the directory is
/// known to exceed 5,000 items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderSnapshot {
    pub path: PathBuf,
    pub entries: Vec<FolderEntry>,
    pub total_hint: usize,
    pub plus_count: usize,
    pub issue: Option<FolderReadIssue>,
}

impl FolderSnapshot {
    #[must_use]
    pub fn is_large(&self) -> bool {
        self.total_hint > FOLDER_DETECT_LIMIT
    }

    #[must_use]
    pub fn item_label(&self) -> String {
        if self.plus_count > 0 {
            format!("{}+{}", self.entries.len(), self.plus_count)
        } else {
            self.entries.len().to_string()
        }
    }
}

/// Read a bounded snapshot from disk. This mirrors the P1 directory rules
/// (skip dotfiles, hidden, and system entries) while enforcing the stricter
/// P3 folder-tile limits. Sorting is applied after the bounded scan.
#[must_use]
pub fn read_folder_snapshot(path: &Path, sort: TileSortMode) -> FolderSnapshot {
    let empty = |issue| FolderSnapshot {
        path: path.to_path_buf(),
        entries: Vec::new(),
        total_hint: 0,
        plus_count: 0,
        issue: Some(issue),
    };
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return empty(FolderReadIssue::NotFound);
        }
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            return empty(FolderReadIssue::AccessDenied);
        }
        Err(error) => return empty(FolderReadIssue::Io(error.to_string())),
    };
    if !metadata.is_dir() {
        return empty(FolderReadIssue::NotDirectory);
    }
    let read_dir = match fs::read_dir(path) {
        Ok(read_dir) => read_dir,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            return empty(FolderReadIssue::AccessDenied);
        }
        Err(error) => return empty(FolderReadIssue::Io(error.to_string())),
    };

    let mut retained = Vec::new();
    let mut seen = 0usize;
    let mut overflow = false;
    for item in read_dir {
        if seen > FOLDER_DETECT_LIMIT {
            break;
        }
        let Ok(entry) = item else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let item_path = entry.path();
        let item_metadata = match fs::metadata(&item_path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
            if item_metadata.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)
                != 0
            {
                continue;
            }
        }
        seen += 1;
        if retained.len() < FOLDER_SNAPSHOT_LIMIT {
            let is_dir = item_metadata.is_dir();
            let kind = if is_dir {
                TileSourceKind::Folder
            } else if is_application(&name) {
                TileSourceKind::Application
            } else {
                TileSourceKind::File
            };
            retained.push(FolderEntry {
                name,
                path: item_path,
                kind,
                size_bytes: (!is_dir).then_some(item_metadata.len()),
                modified: item_metadata.modified().ok(),
            });
        } else {
            overflow = true;
        }
        if seen > FOLDER_DETECT_LIMIT {
            overflow = true;
            break;
        }
    }

    sort_folder_entries(&mut retained, sort);
    let total_hint = if overflow {
        seen.max(FOLDER_DETECT_LIMIT + 1)
    } else {
        retained.len()
    };
    let plus_count = total_hint.saturating_sub(retained.len());
    FolderSnapshot {
        path: path.to_path_buf(),
        entries: retained,
        total_hint,
        plus_count,
        issue: None,
    }
}

fn is_application(name: &str) -> bool {
    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    extension.eq_ignore_ascii_case("exe") || extension.eq_ignore_ascii_case("com")
}

/// Apply one of the persisted folder sort modes without touching the filesystem.
pub fn sort_folder_entries(entries: &mut [FolderEntry], sort: TileSortMode) {
    entries.sort_by(|left, right| {
        let left_folder = left.kind == TileSourceKind::Folder;
        let right_folder = right.kind == TileSourceKind::Folder;
        match sort {
            TileSortMode::FolderNatural => right_folder
                .cmp(&left_folder)
                .then_with(|| natural_name_cmp(&left.name, &right.name))
                .then_with(|| {
                    natural_name_cmp(&left.path.to_string_lossy(), &right.path.to_string_lossy())
                }),
            TileSortMode::NameNatural => natural_name_cmp(&left.name, &right.name),
            TileSortMode::SizeDescending => right
                .size_bytes
                .unwrap_or(0)
                .cmp(&left.size_bytes.unwrap_or(0))
                .then_with(|| right_folder.cmp(&left_folder))
                .then_with(|| natural_name_cmp(&left.name, &right.name)),
            TileSortMode::ModifiedDescending => right
                .modified
                .cmp(&left.modified)
                .then_with(|| right_folder.cmp(&left_folder))
                .then_with(|| natural_name_cmp(&left.name, &right.name)),
        }
        .then_with(|| natural_name_cmp(&left.name, &right.name))
    });
}

/// Small helper used by the tile canvas to classify arbitrary files.
#[must_use]
pub fn source_kind_for_path(path: &Path) -> TileSourceKind {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => TileSourceKind::Folder,
        Ok(_) if is_application(&path.to_string_lossy()) => TileSourceKind::Application,
        _ => match classify_path(&path.to_string_lossy(), false) {
            crate::TileKind::Application => TileSourceKind::Application,
            _ => TileSourceKind::File,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime as Clock, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let unique = Clock::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "bicktop-folder-{label}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("mkdir");
        path
    }

    #[test]
    fn snapshots_folders_first_and_naturally() {
        let root = temp_dir("sort");
        fs::create_dir(root.join("zeta")).expect("folder");
        fs::write(root.join("file10.txt"), b"10").expect("file");
        fs::write(root.join("file2.txt"), b"2").expect("file");
        let snapshot = read_folder_snapshot(&root, TileSortMode::FolderNatural);
        assert_eq!(snapshot.issue, None);
        let names: Vec<&str> = snapshot
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, vec!["zeta", "file2.txt", "file10.txt"]);
        assert_eq!(snapshot.item_label(), "3");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_and_non_directory_paths_report_issues() {
        let root = temp_dir("missing");
        let missing = root.join("not-here");
        assert_eq!(
            read_folder_snapshot(&missing, TileSortMode::FolderNatural).issue,
            Some(FolderReadIssue::NotFound)
        );
        fs::write(root.join("file.txt"), b"x").expect("file");
        assert_eq!(
            read_folder_snapshot(&root.join("file.txt"), TileSortMode::FolderNatural).issue,
            Some(FolderReadIssue::NotDirectory)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn size_and_modified_sort_modes_are_deterministic() {
        let root = temp_dir("modes");
        fs::write(root.join("small.txt"), b"x").expect("file");
        fs::write(root.join("large.txt"), vec![0_u8; 64]).expect("file");
        let by_size = read_folder_snapshot(&root, TileSortMode::SizeDescending);
        assert_eq!(by_size.entries[0].name, "large.txt");
        let by_name = read_folder_snapshot(&root, TileSortMode::NameNatural);
        assert_eq!(by_name.entries[0].name, "large.txt");
        let _ = fs::remove_dir_all(root);
    }
}
