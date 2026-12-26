//! Bounded diagnostics that never accept user paths or content.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static LOGGER: OnceLock<Mutex<PathBuf>> = OnceLock::new();

pub fn event(code: &str, fields: &[(&str, i64)]) {
    let path = LOGGER.get_or_init(|| {
        let root = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("Bicktop")
            .join("logs");
        Mutex::new(root)
    });
    let Ok(root) = path.lock() else { return };
    let _ = fs::create_dir_all(&*root);
    let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("bicktop.log"))
    else {
        return;
    };
    let code: String = code
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || "._-".contains(*character))
        .take(48)
        .collect();
    let mut line = format!("event={code}");
    for (key, value) in fields.iter().take(12) {
        let key: String = key
            .chars()
            .filter(|character| character.is_ascii_alphanumeric() || "._-".contains(*character))
            .take(32)
            .collect();
        line.push(' ');
        line.push_str(&key);
        line.push('=');
        line.push_str(&value.to_string());
    }
    line.push('\n');
    let _ = file.write_all(line.as_bytes());
}
