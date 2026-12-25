use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PositionMode {
    #[default]
    Mouse,
    Center,
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
    Auto,
}

impl PositionMode {
    pub fn panel_position(self) -> crate::protocol::model::PanelPosition {
        use crate::protocol::model::PanelPosition as P;
        match self {
            Self::Mouse | Self::Auto => P::Follow,
            Self::Center => P::Center,
            Self::TopLeft => P::TopLeft,
            Self::TopCenter => P::TopCenter,
            Self::TopRight => P::TopRight,
            Self::BottomLeft => P::BottomLeft,
            Self::BottomCenter => P::BottomCenter,
            Self::BottomRight => P::BottomRight,
        }
    }
}

/// Persisted settings. Unknown fields are retained in `extra`, so a newer
/// version's settings are not silently discarded by an older build.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppConfig {
    pub rime: RimeSettings,
    pub language: String,
    /// Lifetime of auxiliary notifications in milliseconds; zero disables them.
    pub show_notifications_time: u32,
    pub shared_data_dir: PathBuf,
    pub user_data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub position_type: PositionMode,
    pub use_caret_hook: bool,
    pub watch_files: Vec<PathBuf>,
    #[serde(deserialize_with = "deserialize_app_options")]
    pub app_options: BTreeMap<String, BTreeMap<String, bool>>,
    /// Preserve settings added by newer builds or external tools.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct RimeSettings {
    pub soft_cursor: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for RimeSettings {
    fn default() -> Self {
        Self {
            soft_cursor: true,
            extra: BTreeMap::new(),
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            rime: RimeSettings::default(),
            language: "auto".into(),
            show_notifications_time: 1200,
            shared_data_dir: "shared".into(),
            user_data_dir: "usr".into(),
            log_dir: "log".into(),
            position_type: PositionMode::Mouse,
            use_caret_hook: false,
            watch_files: Vec::new(),
            app_options: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

pub(super) fn validate_app_options(
    rules: BTreeMap<String, BTreeMap<String, bool>>,
) -> Result<BTreeMap<String, BTreeMap<String, bool>>, String> {
    let mut normalized = BTreeMap::new();
    for (exe, options) in rules {
        let exe = crate::protocol::application::normalize_executable(&exe)?;
        for name in options.keys() {
            if name.is_empty() || name.trim() != name || name.chars().any(char::is_control) {
                return Err(format!("app_options.{exe}: invalid option name {name:?}"));
            }
            if matches!(name.as_str(), "inline_preedit" | "preedit_type") {
                return Err(format!(
                    "app_options.{exe}.{name}: frontend styles are not engine boolean options; use supported fields in the UI TOML"
                ));
            }
        }
        if normalized.insert(exe.clone(), options).is_some() {
            return Err(format!(
                "duplicate app_options application (case insensitive): {exe}"
            ));
        }
    }
    Ok(normalized)
}

fn deserialize_app_options<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, BTreeMap<String, bool>>, D::Error> {
    let rules = BTreeMap::deserialize(deserializer)?;
    validate_app_options(rules).map_err(serde::de::Error::custom)
}

impl AppConfig {
    #[cfg(feature = "librime")]
    pub(super) fn save_preference(
        &self,
        path: &Path,
        key: &str,
        value: toml::Value,
    ) -> io::Result<()> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let mut document: toml::Table = toml::from_str(&text).map_err(invalid_data)?;
        document.insert(key.into(), value);
        let text = toml::to_string_pretty(&document).map_err(invalid_data)?;
        let next = Self::from_bytes(path, text.as_bytes())?;
        self.check_live_update(&next)?;
        let temp = path.with_extension(format!("{}.menu.tmp", std::process::id()));
        {
            use std::io::Write;
            let mut file = fs::File::create(&temp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        replace_file(&temp, path)
    }
    /// Reload must not turn a temporarily missing file into default settings.
    pub fn load_existing(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let bytes = fs::read(path)?;
        Self::from_bytes(path, &bytes)
    }

    #[cfg(any(feature = "librime", test))]
    pub(super) fn watch_paths(&self, config_path: &Path) -> Vec<PathBuf> {
        let mut paths = self.watch_files.clone();
        if !paths.iter().any(|path| path == config_path) {
            paths.push(config_path.to_owned());
        }
        paths
    }

    #[cfg(any(feature = "librime", test))]
    pub(super) fn check_live_update(&self, next: &Self) -> io::Result<()> {
        let mut restart = Vec::new();
        if self.rime != next.rime {
            restart.push("rime");
        }
        if self.shared_data_dir != next.shared_data_dir {
            restart.push("shared_data_dir");
        }
        if self.user_data_dir != next.user_data_dir {
            restart.push("user_data_dir");
        }
        if self.log_dir != next.log_dir {
            restart.push("log_dir");
        }
        if self.use_caret_hook != next.use_caret_hook {
            restart.push("use_caret_hook");
        }
        if self.extra != next.extra {
            restart.push("unknown host settings");
        }
        if !restart.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "restart required for {}; entire live update retained old settings",
                    restart.join(", ")
                ),
            ));
        }
        Ok(())
    }

    /// Load a config and resolve relative data paths against the config's
    /// directory (not the caller's mutable/current working directory).
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        Self::from_bytes(path, &bytes)
    }

    fn from_bytes(path: &Path, bytes: &[u8]) -> io::Result<Self> {
        let mut config: Self = if path
            .extension()
            .is_some_and(|extension| extension == "toml")
        {
            toml::from_str(std::str::from_utf8(&bytes).map_err(invalid_data)?)
                .map_err(invalid_data)?
        } else {
            serde_json::from_slice(&bytes).map_err(invalid_data)?
        };
        config.resolve_paths(path);
        Ok(config)
    }

    /// Prefer TOML, importing an existing JSON file once when no TOML exists.
    pub fn load_or_migrate(
        toml_path: impl AsRef<Path>,
        legacy_json: impl AsRef<Path>,
    ) -> io::Result<Self> {
        let toml_path = toml_path.as_ref();
        if toml_path.exists() {
            return Self::load(toml_path);
        }
        let legacy_json = legacy_json.as_ref();
        if legacy_json.exists() {
            let config = Self::load(legacy_json)?;
            config.save_atomic(toml_path)?;
            return Self::load(toml_path);
        }
        let mut config = Self::default();
        config.resolve_paths(toml_path);
        Ok(config)
    }

    fn resolve_paths(&mut self, path: &Path) {
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        for data_path in [
            &mut self.shared_data_dir,
            &mut self.user_data_dir,
            &mut self.log_dir,
        ] {
            if data_path.is_relative() {
                *data_path = base.join(&*data_path);
            }
        }
        for watched in &mut self.watch_files {
            if watched.is_relative() {
                *watched = base.join(&*watched);
            }
        }
    }

    /// Write to a sibling temporary file, flush it, then replace the old file.
    /// A failed serialization/write never truncates the last valid config.
    pub fn save_atomic(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        let bytes = if path
            .extension()
            .is_some_and(|extension| extension == "toml")
        {
            toml::to_string_pretty(self)
                .map_err(io::Error::other)?
                .into_bytes()
        } else {
            serde_json::to_vec_pretty(self).map_err(io::Error::other)?
        };
        {
            use std::io::Write;
            let mut file = fs::File::create(&temp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        replace_file(&temp, path)
    }
}

const UI_BACKENDS: [&str; 2] = ["legacy", "win10"];

pub(super) fn load_ui_backend(path: &Path) -> io::Result<String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok("legacy".into()),
        Err(error) => return Err(error),
    };
    let document: toml::Table = toml::from_str(&text).map_err(invalid_data)?;
    let backend = document
        .get("backend")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| invalid_data("UI backend must be a string"))?;
    if !UI_BACKENDS.contains(&backend) {
        return Err(invalid_data(format!(
            "unsupported UI backend: {backend} (available: legacy, win10)"
        )));
    }
    Ok(backend.into())
}

pub(super) fn save_ui_backend(path: &Path, backend: &str) -> io::Result<()> {
    if !UI_BACKENDS.contains(&backend) {
        return Err(invalid_data(format!(
            "unsupported UI backend: {backend} (available: legacy, win10)"
        )));
    }
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let mut document: toml::Table = toml::from_str(&text).map_err(invalid_data)?;
    document.insert("backend".into(), backend.into());
    let text = toml::to_string_pretty(&document).map_err(invalid_data)?;
    let temp = path.with_extension(format!("{}.menu.tmp", std::process::id()));
    {
        use std::io::Write;
        let mut file = fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    match replace_file(&temp, path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            // Some editors keep the file open without FILE_SHARE_DELETE.
            // They still allow shared writes, so preserve the menu action by
            // falling back to an in-place replacement when atomic rename is
            // rejected by the editor's handle.
            let result = fs::write(path, text);
            let _ = fs::remove_file(&temp);
            result
        }
        Err(error) => {
            let _ = fs::remove_file(&temp);
            Err(error)
        }
    }
}

fn invalid_data(error: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(not(windows))]
fn replace_file(temp: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(temp, destination)
}

#[cfg(windows)]
fn replace_file(temp: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    let from: Vec<u16> = temp.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // SAFETY: both strings are NUL-terminated and remain alive during the call.
    if unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } != 0
    {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_backend_preference_preserves_settings_and_rejects_unknown_backend() {
        let dir = std::env::temp_dir().join(format!(
            "rime-ui-backend-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("rime.toy.ui.toml");
        assert_eq!(load_ui_backend(&path).unwrap(), "legacy");
        fs::write(
            &path,
            "backend = 'legacy'\n[backends.win10]\ntheme = 'dark'\n",
        )
        .unwrap();
        save_ui_backend(&path, "win10").unwrap();
        assert_eq!(load_ui_backend(&path).unwrap(), "win10");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("theme = \"dark\""));
        assert!(save_ui_backend(&path, "unknown").is_err());
        fs::write(&path, "backend = 'unknown'\n").unwrap();
        assert!(load_ui_backend(&path).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[cfg(feature = "librime")]
    fn menu_preferences_preserve_unrelated_values_and_reject_invalid_or_restart_pending_file() {
        let dir = std::env::temp_dir().join(format!(
            "rime-menu-pref-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("host.toml");
        fs::write(&path, "language='en'\nposition_type='auto'\n[app_options.'x.exe']\nascii_mode=true\n[rime]\nsoft_cursor=true\n").unwrap();
        let active = AppConfig::load_existing(&path).unwrap();
        active
            .save_preference(&path, "language", "zh-Hant".into())
            .unwrap();
        let saved = AppConfig::load_existing(&path).unwrap();
        assert_eq!(saved.language, "zh-Hant");
        assert_eq!(saved.app_options, active.app_options);
        assert_eq!(saved.position_type, PositionMode::Auto);
        fs::write(&path, "[rime]\nsoft_cursor=false").unwrap();
        let before = fs::read(&path).unwrap();
        assert!(
            active
                .save_preference(&path, "language", "en".into())
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::write(&path, "[invalid").unwrap();
        assert!(
            active
                .save_preference(&path, "language", "en".into())
                .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "[invalid");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn reload_requires_existing_valid_file_and_rejects_mixed_restart_only_changes() {
        let dir = std::env::temp_dir().join(format!(
            "rime-live-config-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("rime.toy.toml");
        assert_eq!(
            AppConfig::load_existing(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        fs::write(&path, "language='en'\nwatch_files=['ui.toml']").unwrap();
        let active = AppConfig::load_existing(&path).unwrap();
        assert!(active.watch_paths(&path).contains(&path));
        assert!(active.watch_paths(&path).contains(&dir.join("ui.toml")));
        fs::write(&path, "language='zh-CN'\nshow_notifications_time=0\nposition_type='auto'\nwatch_files=[]\n[app_options.'X.EXE']\nascii_mode=true").unwrap();
        let next = AppConfig::load_existing(&path).unwrap();
        active.check_live_update(&next).unwrap();
        assert_eq!(next.watch_paths(&path), [path.clone()]);
        for changed in [
            AppConfig {
                shared_data_dir: dir.join("other"),
                ..next.clone()
            },
            AppConfig {
                user_data_dir: dir.join("other"),
                ..next.clone()
            },
            AppConfig {
                log_dir: dir.join("other"),
                ..next.clone()
            },
            AppConfig {
                use_caret_hook: true,
                ..next.clone()
            },
            AppConfig {
                rime: RimeSettings {
                    soft_cursor: false,
                    ..Default::default()
                },
                ..next.clone()
            },
        ] {
            assert!(
                active
                    .check_live_update(&changed)
                    .unwrap_err()
                    .to_string()
                    .contains("restart required")
            );
        }
        fs::write(&path, "language=[").unwrap();
        assert!(AppConfig::load_existing(&path).is_err());
        fs::write(&path, "[app_options.'x.exe']\ninline_preedit=true").unwrap();
        assert!(AppConfig::load_existing(&path).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn app_options_normalize_executable_names_validate_types_and_preserve_roundtrip() {
        let config: AppConfig =
            toml::from_str("[app_options.'Terminal.EXE']\nascii_mode=true\nfull_shape=false")
                .unwrap();
        assert!(config.app_options["terminal.exe"]["ascii_mode"]);
        assert!(!config.app_options["terminal.exe"]["full_shape"]);
        let roundtrip: AppConfig = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(roundtrip, config);
        for text in [
            "[app_options.'x.exe']\nascii_mode='true'",
            "[app_options.'x.exe']\ninline_preedit=true",
            "[app_options.'x.exe']\n' '=true",
            "[app_options.'x.exe']\na=1",
            "[app_options.'x.exe']\na=true\n[app_options.'X.EXE']\na=false",
        ] {
            assert!(toml::from_str::<AppConfig>(text).is_err(), "{text}");
        }
        for name in [
            "",
            ".exe",
            "*.exe",
            "app",
            "x.exe ",
            "C:\\x.exe",
            "../x.exe",
            "dir/x.exe",
        ] {
            assert!(
                crate::protocol::application::normalize_executable(name).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn notification_time_defaults_and_milliseconds() {
        for text in ["", include_str!("../../rime.toy.toml.example")] {
            assert_eq!(
                toml::from_str::<AppConfig>(text)
                    .unwrap()
                    .show_notifications_time,
                1200
            );
        }
        for ms in [0, 650] {
            let config: AppConfig =
                toml::from_str(&format!("show_notifications_time={ms}")).unwrap();
            assert_eq!(config.show_notifications_time, ms);
        }
        assert!(toml::from_str::<AppConfig>("show_notifications_time=-1").is_err());
    }

    #[test]
    fn soft_cursor_defaults_and_explicit_values_roundtrip() {
        for text in ["", "[rime]", "[rime]\nsoft_cursor=true"] {
            let config: AppConfig = toml::from_str(text).unwrap();
            assert!(config.rime.soft_cursor);
        }
        let config: AppConfig =
            toml::from_str("[rime]\nsoft_cursor=false\nfuture_option=7").unwrap();
        assert!(!config.rime.soft_cursor);
        let saved = toml::to_string_pretty(&config).unwrap();
        let loaded: AppConfig = toml::from_str(&saved).unwrap();
        assert_eq!(config, loaded);
        assert_eq!(loaded.rime.extra["future_option"], 7);
        assert!(toml::from_str::<AppConfig>("[rime]\nsoft_cursor='true'").is_err());
        for text in [
            "[rime]\nsoft_cursor=true",
            include_str!("../../rime.toy.toml.example"),
        ] {
            assert!(toml::from_str::<AppConfig>(text).unwrap().rime.soft_cursor);
        }
    }

    #[test]
    fn old_or_partial_config_gets_safe_defaults_or_clear_error() {
        let dir = std::env::temp_dir().join(format!("rime-toy-config-{}", std::process::id()));
        let missing = dir.join("missing.json");
        assert_eq!(AppConfig::load(missing).unwrap(), AppConfig::default());
        fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.json");
        fs::write(&bad, b"{").unwrap();
        assert_eq!(
            AppConfig::load(bad).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn save_and_load_resolves_relative_paths_from_config_directory() {
        let dir = std::env::temp_dir().join(format!("rime-toy-roundtrip-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rime.toy.toml");
        AppConfig::default().save_atomic(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap();
        assert_eq!(loaded.shared_data_dir, dir.join("shared"));
        assert_eq!(loaded.user_data_dir, dir.join("usr"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unknown_settings_survive_a_load_save_roundtrip() {
        let dir = std::env::temp_dir().join(format!("rime-toy-extra-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"future_ui_backend":"rune","future_value":7}"#).unwrap();
        let config = AppConfig::load(&path).unwrap();
        config.save_atomic(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["future_ui_backend"], "rune");
        assert_eq!(saved["future_value"], 7);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_json_is_migrated_to_toml_once() {
        let dir = std::env::temp_dir().join(format!("rime-toy-migrate-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = dir.join("rime.toy.json");
        let new = dir.join("rime.toy.toml");
        fs::write(&old, r#"{"language":"zh_CN","position_type":"top_left"}"#).unwrap();
        let config = AppConfig::load_or_migrate(&new, &old).unwrap();
        assert_eq!(config.language, "zh_CN");
        assert_eq!(config.position_type, PositionMode::TopLeft);
        assert!(
            fs::read_to_string(new)
                .unwrap()
                .contains("language = \"zh_CN\"")
        );
        let _ = fs::remove_dir_all(dir);
    }
}
