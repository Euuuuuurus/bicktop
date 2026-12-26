//! Bounded diagnostics that never accept user paths or content.

use std::fs::{self, OpenOptions};
use std::io::Write;

pub fn event(code: &str, fields: &[(&str, i64)]) {
    let root = crate::config_dir::active_config_dir().join("logs");
    let _ = fs::create_dir_all(&root);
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
