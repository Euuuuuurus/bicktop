use std::cmp::Ordering;
use std::path::PathBuf;
use std::time::SystemTime;

/// Stable semantic category used by the tile renderer and launcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileKind {
    Directory,
    Application,
    Document,
    Image,
    Archive,
    Code,
    Other,
}

impl TileKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Directory => "文件夹",
            Self::Application => "应用",
            Self::Document => "文档",
            Self::Image => "图片",
            Self::Archive => "压缩包",
            Self::Code => "代码",
            Self::Other => "文件",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileEntry {
    pub name: String,
    pub path: PathBuf,
    pub kind: TileKind,
    pub size_bytes: Option<u64>,
    pub modified: Option<SystemTime>,
}

impl TileEntry {
    #[must_use]
    pub fn subtitle(&self) -> String {
        match (self.kind, self.size_bytes) {
            (TileKind::Directory, _) => self.kind.label().to_owned(),
            (kind, Some(size)) => format!("{} · {}", kind.label(), format_bytes(size)),
            (kind, None) => kind.label().to_owned(),
        }
    }
}

/// Classify a path name using only its extension and directory bit.
#[must_use]
pub fn classify_path(name: &str, is_dir: bool) -> TileKind {
    if is_dir {
        return TileKind::Directory;
    }

    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some("exe" | "com" | "msi" | "lnk" | "url" | "bat" | "cmd" | "ps1") => {
            TileKind::Application
        }
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "tif" | "tiff") => {
            TileKind::Image
        }
        Some("zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst") => TileKind::Archive,
        Some(
            "rs" | "c" | "h" | "cpp" | "hpp" | "cs" | "go" | "py" | "js" | "ts" | "tsx" | "jsx"
            | "json" | "toml" | "yaml" | "yml" | "xml" | "html" | "css" | "md" | "zig" | "psm1",
        ) => TileKind::Code,
        Some(
            "txt" | "rtf" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "csv"
            | "log",
        ) => TileKind::Document,
        _ => TileKind::Other,
    }
}

/// Human-readable file size with one decimal for larger units.
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Case-insensitive natural ordering: `file2` sorts before `file10`.
#[must_use]
pub fn natural_name_cmp(left: &str, right: &str) -> Ordering {
    let left_chars: Vec<char> = left.chars().collect();
    let right_chars: Vec<char> = right.chars().collect();
    let mut li = 0usize;
    let mut ri = 0usize;

    while li < left_chars.len() && ri < right_chars.len() {
        let lc = left_chars[li];
        let rc = right_chars[ri];

        if lc.is_ascii_digit() && rc.is_ascii_digit() {
            let l_start = li;
            let r_start = ri;
            while li < left_chars.len() && left_chars[li].is_ascii_digit() {
                li += 1;
            }
            while ri < right_chars.len() && right_chars[ri].is_ascii_digit() {
                ri += 1;
            }

            let l_digits: String = left_chars[l_start..li]
                .iter()
                .copied()
                .skip_while(|c| *c == '0')
                .collect();
            let r_digits: String = right_chars[r_start..ri]
                .iter()
                .copied()
                .skip_while(|c| *c == '0')
                .collect();
            let l_digits = if l_digits.is_empty() {
                "0"
            } else {
                l_digits.as_str()
            };
            let r_digits = if r_digits.is_empty() {
                "0"
            } else {
                r_digits.as_str()
            };

            let ordering = l_digits
                .len()
                .cmp(&r_digits.len())
                .then_with(|| l_digits.cmp(r_digits))
                .then_with(|| (li - l_start).cmp(&(ri - r_start)));
            if ordering != Ordering::Equal {
                return ordering;
            }
            continue;
        }

        let l_lower = lc.to_lowercase().next().unwrap_or(lc);
        let r_lower = rc.to_lowercase().next().unwrap_or(rc);
        let ordering = l_lower.cmp(&r_lower);
        if ordering != Ordering::Equal {
            return ordering;
        }
        li += 1;
        ri += 1;
    }

    left_chars.len().cmp(&right_chars.len())
}

/// Sort directories first, then by natural case-insensitive name.
pub fn sort_tiles(entries: &mut [TileEntry]) {
    entries.sort_by(|left, right| {
        let left_dir = left.kind == TileKind::Directory;
        let right_dir = right.kind == TileKind::Directory;
        right_dir
            .cmp(&left_dir)
            .then_with(|| natural_name_cmp(&left.name, &right.name))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_handles_numbers() {
        assert_eq!(natural_name_cmp("file2", "file10"), Ordering::Less);
        assert_eq!(natural_name_cmp("File02", "file2"), Ordering::Greater);
        assert_eq!(natural_name_cmp("alpha", "beta"), Ordering::Less);
    }

    #[test]
    fn directories_sort_before_files() {
        let mut entries = vec![
            TileEntry {
                name: "a.txt".into(),
                path: PathBuf::from("a.txt"),
                kind: TileKind::Document,
                size_bytes: Some(10),
                modified: None,
            },
            TileEntry {
                name: "z-folder".into(),
                path: PathBuf::from("z-folder"),
                kind: TileKind::Directory,
                size_bytes: None,
                modified: None,
            },
        ];
        sort_tiles(&mut entries);
        assert_eq!(entries[0].kind, TileKind::Directory);
    }

    #[test]
    fn known_extensions_are_classified() {
        assert_eq!(classify_path("Cargo.rs", false), TileKind::Code);
        assert_eq!(classify_path("photo.JPG", false), TileKind::Image);
        assert_eq!(classify_path("tool.exe", false), TileKind::Application);
        assert_eq!(classify_path("no-extension", false), TileKind::Other);
    }

    #[test]
    fn byte_formatting_is_readable() {
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
    }
}
