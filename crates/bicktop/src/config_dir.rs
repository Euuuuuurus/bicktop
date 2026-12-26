//! Configurable storage location: Windows AppData vs. Portable (executable directory).
//!
//! Portable mode is controlled by a lightweight marker file (`bicktop.portable`)
//! placed next to `bicktop.exe`, so the choice persists reliably even before
//! reading `settings.json`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use bicktop_core::{Settings, SettingsStore};

pub const PORTABLE_MARKER: &str = "bicktop.portable";
pub const CUSTOM_CONFIG_PATH_MARKER: &str = "bicktop.configpath";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigStorageLocation {
    AppData,
    Portable,
}

impl ConfigStorageLocation {
    pub const ALL: [Self; 2] = [Self::AppData, Self::Portable];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AppData => "系统应用数据目录（AppData）",
            Self::Portable => "程序当前目录（便携模式）",
        }
    }
}

#[must_use]
pub fn appdata_dir() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("Bicktop")
}

#[must_use]
pub fn portable_dir() -> Option<PathBuf> {
    env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

#[must_use]
pub fn current_storage_location() -> ConfigStorageLocation {
    if !cfg!(test) && portable_dir().is_some_and(|dir| dir.join(PORTABLE_MARKER).is_file()) {
        ConfigStorageLocation::Portable
    } else {
        ConfigStorageLocation::AppData
    }
}

#[must_use]
pub fn active_config_dir() -> PathBuf {
    if !cfg!(test)
        && let Some(dir) = portable_dir()
    {
        return resolve_config_dir(&dir, &appdata_dir());
    }
    appdata_dir()
}

pub(crate) fn resolve_config_dir(exe_dir: &Path, appdata: &Path) -> PathBuf {
    let custom_marker = exe_dir.join(CUSTOM_CONFIG_PATH_MARKER);
    if custom_marker.is_file()
        && let Ok(raw) = fs::read_to_string(&custom_marker)
    {
        let trimmed = raw.trim().trim_start_matches('\u{feff}');
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if exe_dir.join(PORTABLE_MARKER).is_file() {
        return exe_dir.to_path_buf();
    }
    appdata.to_path_buf()
}

pub fn switch_storage_location(
    target: ConfigStorageLocation,
    settings: &Settings,
) -> Result<PathBuf, String> {
    let appdata = appdata_dir();
    let portable = portable_dir().ok_or_else(|| "无法获取程序当前目录".to_owned())?;
    switch_storage_between(&appdata, &portable, target, settings)
}

fn switch_storage_between(
    appdata: &Path,
    portable: &Path,
    target: ConfigStorageLocation,
    settings: &Settings,
) -> Result<PathBuf, String> {
    let (src, dst) = match target {
        ConfigStorageLocation::Portable => (appdata, portable),
        ConfigStorageLocation::AppData => (portable, appdata),
    };
    let marker = portable.join(PORTABLE_MARKER);
    if target == ConfigStorageLocation::Portable {
        fs::create_dir_all(portable)
            .map_err(|error| format!("程序目录不可写，无法切换到便携模式：{error}"))?;
        fs::write(&marker, b"portable\n")
            .map_err(|error| format!("程序目录不可写，无法切换到便携模式：{error}"))?;
    } else {
        fs::create_dir_all(appdata)
            .map_err(|error| format!("无法创建 AppData 配置目录：{error}"))?;
    }

    // Migrate tiles.json, icons/, and backgrounds/ when present.
    let src_tiles = src.join("tiles.json");
    if src_tiles.is_file() {
        let _ = fs::copy(&src_tiles, dst.join("tiles.json"));
    }
    for sub in ["icons", "backgrounds"] {
        let src_sub = src.join(sub);
        if src_sub.is_dir() {
            let _ = copy_dir_all(&src_sub, &dst.join(sub));
        }
    }

    SettingsStore::new(dst.join("settings.json"))
        .save(settings)
        .map_err(|error| format!("写入新位置设置文件失败：{error}"))?;

    if target == ConfigStorageLocation::AppData && marker.exists() {
        let _ = fs::remove_file(&marker);
    }
    let custom_marker = portable.join(CUSTOM_CONFIG_PATH_MARKER);
    if custom_marker.exists() {
        let _ = fs::remove_file(&custom_marker);
    }

    Ok(dst.to_path_buf())
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            let _ = fs::copy(entry.path(), target);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "bicktop-storage-{label}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp root");
        dir
    }

    #[test]
    fn switching_between_appdata_and_portable_migrates_data_and_marker() {
        let root = temp_root("switch");
        let appdata = root.join("appdata");
        let portable = root.join("portable");
        fs::create_dir_all(appdata.join("icons")).unwrap();
        fs::create_dir_all(appdata.join("backgrounds")).unwrap();
        fs::write(appdata.join("tiles.json"), b"{\"tiles\":[]}").unwrap();
        fs::write(appdata.join("icons").join("a.png"), b"icon").unwrap();
        fs::write(appdata.join("backgrounds").join("bg.jpg"), b"bg").unwrap();

        let settings = Settings::default();
        let dst = switch_storage_between(
            &appdata,
            &portable,
            ConfigStorageLocation::Portable,
            &settings,
        )
        .expect("switch to portable");
        assert_eq!(dst, portable);
        assert!(portable.join(PORTABLE_MARKER).is_file());
        assert!(portable.join("settings.json").is_file());
        assert!(portable.join("tiles.json").is_file());
        assert!(portable.join("icons").join("a.png").is_file());
        assert!(portable.join("backgrounds").join("bg.jpg").is_file());

        let dst_back = switch_storage_between(
            &appdata,
            &portable,
            ConfigStorageLocation::AppData,
            &settings,
        )
        .expect("switch back to appdata");
        assert_eq!(dst_back, appdata);
        assert!(!portable.join(PORTABLE_MARKER).exists());
        assert!(appdata.join("settings.json").is_file());
        assert!(appdata.join("tiles.json").is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn custom_config_path_marker_takes_precedence_over_portable_and_appdata() {
        let root = temp_root("custom");
        let appdata = root.join("appdata");
        let portable = root.join("portable");
        let custom = root.join("my-config");
        fs::create_dir_all(&portable).unwrap();

        assert_eq!(resolve_config_dir(&portable, &appdata), appdata);

        fs::write(portable.join(PORTABLE_MARKER), b"portable\n").unwrap();
        assert_eq!(resolve_config_dir(&portable, &appdata), portable);

        fs::write(
            portable.join(CUSTOM_CONFIG_PATH_MARKER),
            format!("{}\n", custom.display()),
        )
        .unwrap();
        assert_eq!(resolve_config_dir(&portable, &appdata), custom);

        // Switching to AppData clears both portable and custom markers.
        let settings = Settings::default();
        let _ = switch_storage_between(
            &appdata,
            &portable,
            ConfigStorageLocation::AppData,
            &settings,
        )
        .expect("switch to appdata");
        assert!(!portable.join(CUSTOM_CONFIG_PATH_MARKER).exists());
        assert!(!portable.join(PORTABLE_MARKER).exists());
        assert_eq!(resolve_config_dir(&portable, &appdata), appdata);

        let _ = fs::remove_dir_all(&root);
    }
}
