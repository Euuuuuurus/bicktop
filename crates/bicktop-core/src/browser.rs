use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::tiles::{TileEntry, classify_path, sort_tiles};

/// Safety cap so an adversarial or enormous directory cannot stall the paint
/// loop or allocate unbounded memory.
pub const MAX_DIRECTORY_ENTRIES: usize = 10_000;

#[derive(Clone, Debug)]
pub struct DirectoryListing {
    pub path: PathBuf,
    pub parent: Option<PathBuf>,
    pub entries: Vec<TileEntry>,
    pub skipped: usize,
}

#[derive(Debug)]
pub enum BrowserError {
    NotFound(PathBuf),
    NotDirectory(PathBuf),
    Io { path: PathBuf, source: io::Error },
}

impl fmt::Display for BrowserError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(path) => write!(formatter, "目录不存在：{}", path.display()),
            Self::NotDirectory(path) => write!(formatter, "不是目录：{}", path.display()),
            Self::Io { path, source } => write!(formatter, "无法读取 {}：{source}", path.display()),
        }
    }
}

impl std::error::Error for BrowserError {}

/// Enumerate one directory into stable tile metadata. Hidden/system entries
/// and dotfiles are omitted by default; per-entry failures are counted rather
/// than aborting the whole listing.
pub fn list_directory(path: &Path) -> Result<DirectoryListing, BrowserError> {
    let metadata = fs::metadata(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            BrowserError::NotFound(path.to_path_buf())
        } else {
            BrowserError::Io {
                path: path.to_path_buf(),
                source: error,
            }
        }
    })?;
    if !metadata.is_dir() {
        return Err(BrowserError::NotDirectory(path.to_path_buf()));
    }

    let read_dir = fs::read_dir(path).map_err(|source| BrowserError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    let mut entries = Vec::new();
    let mut skipped = 0usize;
    for item in read_dir {
        if entries.len() >= MAX_DIRECTORY_ENTRIES {
            skipped += 1;
            continue;
        }

        let entry = match item {
            Ok(entry) => entry,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }

        let item_path = entry.path();
        let item_metadata = match fs::metadata(&item_path) {
            Ok(metadata) => metadata,
            Err(_) => {
                skipped += 1;
                continue;
            }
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

        let is_dir = item_metadata.is_dir();
        entries.push(TileEntry {
            kind: classify_path(&name, is_dir),
            name,
            path: item_path,
            size_bytes: (!is_dir).then_some(item_metadata.len()),
            modified: item_metadata.modified().ok(),
        });
    }

    sort_tiles(&mut entries);
    Ok(DirectoryListing {
        path: path.to_path_buf(),
        parent: path.parent().map(Path::to_path_buf),
        entries,
        skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "bicktop-browser-{label}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    #[test]
    fn lists_and_sorts_directories_before_files() {
        let directory = temp_dir("sort");
        fs::create_dir_all(directory.join("zeta")).expect("mkdir");
        fs::write(directory.join("file10.txt"), b"10").expect("write");
        fs::write(directory.join("file2.txt"), b"2").expect("write");
        fs::write(directory.join(".hidden"), b"x").expect("write");

        let listing = list_directory(&directory).expect("listing");
        let names: Vec<&str> = listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, vec!["zeta", "file2.txt", "file10.txt"]);
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn rejects_a_file_path() {
        let directory = temp_dir("file");
        let file = directory.join("plain.txt");
        fs::write(&file, b"x").expect("write");
        assert!(matches!(
            list_directory(&file),
            Err(BrowserError::NotDirectory(_))
        ));
        let _ = fs::remove_dir_all(directory);
    }
}
