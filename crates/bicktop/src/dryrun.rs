use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use serde_json::json;

fn log_path() -> PathBuf {
    if let Some(path) = std::env::var_os("BICKTOP_DRYRUN_LOG") {
        return PathBuf::from(path);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Bicktop").join("dryrun-actions.jsonl")
}

pub fn enabled(variable: &str) -> bool {
    std::env::var_os(variable).is_some_and(|value| value != "0")
}

pub fn append(kind: &str, action: &str, target: Option<&str>) -> Result<(), String> {
    let path = log_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| error.to_string())?;
    let record = json!({
        "kind": kind,
        "action": action,
        "target": target,
        "dry_run": true,
        "pid": std::process::id()
    });
    writeln!(file, "{record}").map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_is_single_line_json() {
        let record = json!({"kind":"power","action":"sleep","dry_run":true});
        let text = record.to_string();
        assert!(!text.contains('\n'));
        assert!(text.contains("dry_run"));
    }
}
