use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Copies a user-selected image into Bicktop's local application data so the
/// persisted settings path cannot break when the original file moves.
pub fn import_background_image(source: &Path) -> Result<PathBuf, String> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| "LOCALAPPDATA 不可用".to_owned())?;
    let destination = local_app_data.join("Bicktop").join("backgrounds");
    import_background_image_into(source, &destination)
}

fn import_background_image_into(source: &Path, destination: &Path) -> Result<PathBuf, String> {
    if !source.is_file() {
        return Err(format!("图片不存在：{}", source.display()));
    }
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| "图片缺少扩展名".to_owned())?;
    if !supported_extension(&extension) {
        return Err(format!("不支持的背景图片格式：{extension}"));
    }
    fs::create_dir_all(destination).map_err(|error| format!("创建背景目录失败：{error}"))?;
    let sequence = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    let target = destination.join(format!(
        "background-{}-{sequence}.{extension}",
        std::process::id()
    ));
    fs::copy(source, &target).map_err(|error| format!("复制背景图片失败：{error}"))?;
    Ok(target)
}

fn supported_extension(extension: &str) -> bool {
    matches!(extension, "jpg" | "jpeg" | "png" | "bmp" | "webp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_extensions_cover_required_image_formats() {
        for extension in ["jpg", "jpeg", "png", "bmp", "webp"] {
            assert!(supported_extension(extension));
        }
        assert!(!supported_extension("gif"));
        assert!(!supported_extension("txt"));
    }

    #[test]
    fn import_copies_bytes_to_application_directory() {
        let root = std::env::temp_dir().join(format!(
            "bicktop-background-import-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let source = root.join("source.PNG");
        let destination = root.join("backgrounds");
        fs::create_dir_all(&root).expect("create root");
        fs::write(&source, b"background-bytes").expect("write source");
        let copied = import_background_image_into(&source, &destination).expect("import image");
        assert!(copied.starts_with(&destination));
        assert_eq!(fs::read(&copied).expect("read copy"), b"background-bytes");
        let _ = fs::remove_dir_all(root);
    }
}
