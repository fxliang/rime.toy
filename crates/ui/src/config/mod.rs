//! UI 自己读取后端配置，不进入引擎和 IPC model。
pub mod registry;
pub mod schema;
use super::backends::legacy::{CompositionStyle, settings::BackendSettings};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, io, path::Path};

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiConfig {
    pub backend: String,
    pub backends: BTreeMap<String, toml::Value>,
}

pub enum BackendConfig {
    Web {
        plugin: registry::Plugin,
        settings: serde_json::Value,
    },
    Legacy(LegacyConfig),
    Win10(super::backends::win10::Settings),
    Abc(super::backends::abc::Settings),
    Eleven(super::backends::eleven::Settings),
    Wasm {
        plugin: registry::Plugin,
        settings: serde_json::Value,
    },
    #[cfg(feature = "lua-ui")]
    Lua {
        plugin: registry::Plugin,
        settings: serde_json::Value,
    },
}

impl BackendConfig {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Web { .. } => "web",
            Self::Legacy(_) => "legacy",
            Self::Win10(_) => "win10",
            Self::Abc(_) => "abc",
            Self::Eleven(_) => "eleven",
            Self::Wasm { .. } => "wasm",
            #[cfg(feature = "lua-ui")]
            Self::Lua { .. } => "lua",
        }
    }
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            backend: "legacy".into(),
            backends: BTreeMap::new(),
        }
    }
}

/// Fully validated UI-local styles. Resources are shared; only style parameters
/// vary by schema. Defaults are applied after merging the raw TOML fields.
#[derive(Clone, Debug, PartialEq)]
pub struct LegacyConfig {
    default: CompositionStyle,
    schemas: BTreeMap<String, CompositionStyle>,
    applications: BTreeMap<String, CompositionStyle>,
    combined: BTreeMap<(String, String), CompositionStyle>,
}

impl LegacyConfig {
    pub fn global_style(&self) -> &CompositionStyle {
        &self.default
    }
    pub fn style_for(&self, schema_id: &str) -> &CompositionStyle {
        self.schemas.get(schema_id).unwrap_or(&self.default)
    }
    pub fn has_schema(&self, schema_id: &str) -> bool {
        self.schemas.contains_key(schema_id)
    }
    pub fn style_for_application(
        &self,
        schema_id: &str,
        executable: Option<&str>,
    ) -> &CompositionStyle {
        if let Some(app) = executable
            .and_then(|name| crate::protocol::application::normalize_executable(name).ok())
        {
            if let Some(style) = self.combined.get(&(schema_id.to_owned(), app.clone())) {
                return style;
            }
            if let Some(style) = self.applications.get(&app) {
                return style;
            }
        }
        self.style_for(schema_id)
    }
}

impl UiConfig {
    pub fn load_legacy_backend(path: &Path) -> io::Result<BackendConfig> {
        if let Ok(config) = Self::load(path)
            && let Ok(legacy) = config.legacy_config(path)
        {
            return Ok(BackendConfig::Legacy(legacy));
        }
        Self::default()
            .legacy_config(path)
            .map(BackendConfig::Legacy)
    }

    pub fn backend_settings(path: &Path, backend: &str) -> io::Result<serde_json::Value> {
        registry::Registry::discover(path)?.check(backend)?;
        let config = Self::load(path)?;
        let value = config
            .backends
            .get(backend)
            .cloned()
            .unwrap_or_else(|| toml::Value::Table(Default::default()));
        serde_json::to_value(value).map_err(invalid)
    }

    pub fn apply_backend_settings(
        path: &Path,
        backend: &str,
        patch: &serde_json::Value,
    ) -> io::Result<()> {
        registry::Registry::discover(path)?.check(backend)?;
        let original = fs::read_to_string(path).unwrap_or_default();
        let mut document: toml::Table = if original.is_empty() {
            toml::Table::new()
        } else {
            toml::from_str(&original).map_err(invalid)?
        };
        let table = document
            .entry("backends")
            .or_insert_with(|| toml::Value::Table(Default::default()))
            .as_table_mut()
            .ok_or_else(|| invalid("backends must be a table"))?;
        let target = table
            .entry(backend)
            .or_insert_with(|| toml::Value::Table(Default::default()))
            .as_table_mut()
            .ok_or_else(|| invalid(format!("backends.{backend} must be a table")))?;
        let patch = patch
            .as_object()
            .ok_or_else(|| invalid("backend settings patch must be an object"))?;
        for (key, value) in patch {
            let value = toml::Value::try_from(value).map_err(invalid)?;
            set_dotted_value(target, key, value)?;
        }
        let text = toml::to_string_pretty(&document).map_err(invalid)?;
        fs::write(path, &text)?;
        if let Err(error) = Self::load_backend(path, true).map(|_| ()) {
            if original.is_empty() {
                let _ = fs::remove_file(path);
            } else {
                let _ = fs::write(path, original);
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn save_backend_selection(path: &Path, backend: &str) -> io::Result<()> {
        registry::Registry::discover(path)?.check(backend)?;
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let mut document: toml::Table = if text.is_empty() {
            toml::Table::new()
        } else {
            toml::from_str(&text).map_err(invalid)?
        };
        document.insert("backend".into(), backend.into());
        fs::write(path, toml::to_string_pretty(&document).map_err(invalid)?)
    }

    pub fn load_backend(path: &Path, reload: bool) -> io::Result<BackendConfig> {
        let config: Self = if reload {
            let text = fs::read_to_string(path).map_err(|e| with_path(path, e))?;
            toml::from_str(&text).map_err(|e| with_path(path, invalid(e)))?
        } else {
            Self::load(path).map_err(|e| with_path(path, e))?
        };
        config.resolve_backend(path)
    }

    /// Validate an in-memory draft without writing the user's configuration.
    pub fn resolve_backend(&self, path: &Path) -> io::Result<BackendConfig> {
        let config = self;
        if config.backend.starts_with("web:") {
            let name = config.backend.as_str();
            let plugin = registry::Registry::discover(path)?.plugin(name)?;
            let raw = config
                .backends
                .get(name)
                .cloned()
                .unwrap_or_else(|| toml::Value::Table(Default::default()));
            let settings = plugin.settings(&serde_json::to_value(raw).map_err(invalid)?)?;
            return Ok(BackendConfig::Web { plugin, settings });
        }
        #[cfg(feature = "lua-ui")]
        if config.backend.starts_with("lua:") {
            let name = config.backend.as_str();
            let plugin = registry::Registry::discover(path)?.plugin(name)?;
            let raw = config
                .backends
                .get(name)
                .cloned()
                .unwrap_or_else(|| toml::Value::Table(Default::default()));
            let settings = plugin.settings(&serde_json::to_value(raw).map_err(invalid)?)?;
            return Ok(BackendConfig::Lua { plugin, settings });
        }
        match config.backend.as_str() {
            "legacy" => config.legacy_config(path).map(BackendConfig::Legacy),
            "win10" => {
                let settings: super::backends::win10::Settings = config
                    .backends
                    .get("win10")
                    .cloned()
                    .unwrap_or_else(|| toml::Value::Table(Default::default()))
                    .try_into()
                    .map_err(|e| with_path(path, invalid(e)))?;
                settings.validate().map_err(|e| with_path(path, e))?;
                Ok(BackendConfig::Win10(settings))
            }
            "abc" => {
                let settings: super::backends::abc::Settings = config
                    .backends
                    .get("abc")
                    .cloned()
                    .unwrap_or_else(|| toml::Value::Table(Default::default()))
                    .try_into()
                    .map_err(|e| with_path(path, invalid(e)))?;
                settings.validate().map_err(|e| with_path(path, e))?;
                Ok(BackendConfig::Abc(settings))
            }
            "eleven" => {
                let settings: super::backends::eleven::Settings = config
                    .backends
                    .get("eleven")
                    .cloned()
                    .unwrap_or_else(|| toml::Value::Table(Default::default()))
                    .try_into()
                    .map_err(|e| with_path(path, invalid(e)))?;
                settings.validate().map_err(|e| with_path(path, e))?;
                Ok(BackendConfig::Eleven(settings))
            }
            name if name.starts_with("wasm:") => {
                let plugin = registry::Registry::discover(path)?.plugin(name)?;
                let raw = config
                    .backends
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| toml::Value::Table(Default::default()));
                let settings = plugin.settings(&serde_json::to_value(raw).map_err(invalid)?)?;
                Ok(BackendConfig::Wasm { plugin, settings })
            }
            name => Err(with_path(
                path,
                invalid(format!(
                    "unsupported UI backend: {name} (available: legacy, win10, abc, eleven, wasm:*, lua:*, web:*)"
                )),
            )),
        }
    }

    /// Unlike startup, a temporarily missing file must not reset live styles.
    pub fn reload_legacy_style(path: &Path) -> io::Result<CompositionStyle> {
        Self::reload_legacy_config(path).map(|config| config.default)
    }

    pub fn reload_legacy_config(path: &Path) -> io::Result<LegacyConfig> {
        let text = fs::read_to_string(path).map_err(|e| with_path(path, e))?;
        let config: Self = toml::from_str(&text).map_err(|e| with_path(path, invalid(e)))?;
        config.legacy_config(path)
    }

    pub fn load_legacy_style(path: &Path) -> io::Result<CompositionStyle> {
        Self::load_legacy_config(path).map(|config| config.default)
    }

    pub fn load_legacy_config(path: &Path) -> io::Result<LegacyConfig> {
        let config = Self::load(path).map_err(|e| with_path(path, e))?;
        let resolved = config.legacy_config(path)?;
        let style = &resolved.default;
        let l = &style.layout_settings;
        crate::startup::event(format_args!(
            "UI CONFIG path={} source={} backend={} layout={:?} font_size={} label_format={:?} margin=({}, {}) padding=({}, {}) candidate_spacing={}",
            path.display(),
            if path.exists() {
                "file"
            } else {
                "defaults (file missing)"
            },
            config.backend,
            style.layout,
            style.font_size,
            style.label_format.as_str(),
            l.margin_x,
            l.margin_y,
            l.hilite_padding_x,
            l.hilite_padding_y,
            style.candidate_spacing,
        ));
        crate::startup::event(format_args!(
            "UI SCHEMA STYLES count={}",
            resolved.schemas.len()
        ));
        Ok(resolved)
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(invalid),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn legacy_style(&self) -> io::Result<CompositionStyle> {
        self.resolve_legacy().map(|config| config.default)
    }

    fn resolve_legacy(&self) -> io::Result<LegacyConfig> {
        if self.backend != "legacy" {
            return Err(invalid(format!(
                "unsupported UI backend: {} (available: legacy)",
                self.backend
            )));
        }
        let mut value = self
            .backends
            .get("legacy")
            .cloned()
            .unwrap_or_else(|| toml::Value::Table(Default::default()));
        let table = value
            .as_table_mut()
            .ok_or_else(|| invalid("backends.legacy must be a table"))?;
        let schemas: toml::Table = match table.remove("schema_styles") {
            Some(value) => value
                .try_into()
                .map_err(|e| invalid(format!("backends.legacy.schema_styles: {e}")))?,
            None => toml::Table::new(),
        };
        let apps: toml::Table = match table.remove("app_styles") {
            Some(value) => value
                .try_into()
                .map_err(|e| invalid(format!("backends.legacy.app_styles: {e}")))?,
            None => toml::Table::new(),
        };
        let settings: BackendSettings = value.clone().try_into().map_err(invalid)?;
        let default = settings.resolve().map_err(invalid)?;
        let mut resolved = BTreeMap::new();
        for (id, patch) in &schemas {
            let resolve = || -> io::Result<CompositionStyle> {
                if id.is_empty() || id.trim() != id || id.contains('\0') {
                    return Err(invalid(
                        "schema_id must be nonempty with no surrounding whitespace or NUL",
                    ));
                }
                if !patch.is_table() {
                    return Err(invalid("schema style must be a table"));
                }
                let mut overlay = value.clone();
                let table = overlay.as_table_mut().unwrap();
                let style = table
                    .entry("style")
                    .or_insert_with(|| toml::Value::Table(Default::default()));
                // Merge source fields, never serialized StyleSettings: resolved
                // defaults would pin inherited role fonts and layout shorthands.
                merge(style, patch.clone());
                let settings: BackendSettings = overlay.try_into().map_err(invalid)?;
                settings.resolve().map_err(invalid)
            };
            let style = resolve()
                .map_err(|e| invalid(format!("backends.legacy.schema_styles.{id}: {e}")))?;
            resolved.insert(id.clone(), style);
        }
        let mut applications = BTreeMap::new();
        let mut combined = BTreeMap::new();
        for (name, patch) in apps {
            let app = crate::protocol::application::normalize_executable(&name).map_err(invalid)?;
            if applications.contains_key(&app) {
                return Err(invalid(format!(
                    "duplicate app_styles application (case insensitive): {name}"
                )));
            }
            let resolve = |schema_patch: Option<&toml::Value>| -> io::Result<CompositionStyle> {
                if !patch.is_table() {
                    return Err(invalid("application style must be a table"));
                }
                let mut overlay = value.clone();
                let style = overlay
                    .as_table_mut()
                    .unwrap()
                    .entry("style")
                    .or_insert_with(|| toml::Value::Table(Default::default()));
                if let Some(schema_patch) = schema_patch {
                    merge(style, schema_patch.clone());
                }
                merge(style, patch.clone());
                let settings: BackendSettings = overlay.try_into().map_err(invalid)?;
                settings.resolve().map_err(invalid)
            };
            let style = resolve(None)
                .map_err(|e| invalid(format!("backends.legacy.app_styles.{name}: {e}")))?;
            applications.insert(app.clone(), style);
            // Validate the merged constraints too (e.g. schema min_width vs
            // application max_width), not just each isolated patch.
            for (schema, schema_patch) in &schemas {
                let style = resolve(Some(schema_patch)).map_err(|e| {
                    invalid(format!(
                        "backends.legacy.app_styles.{name} + schema_styles.{schema}: {e}"
                    ))
                })?;
                combined.insert((schema.clone(), app.clone()), style);
            }
        }
        Ok(LegacyConfig {
            default,
            schemas: resolved,
            applications,
            combined,
        })
    }

    pub fn legacy_config(&self, path: &Path) -> io::Result<LegacyConfig> {
        let mut config = self.resolve_legacy().map_err(|e| with_path(path, e))?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        for style in std::iter::once(&mut config.default)
            .chain(config.schemas.values_mut())
            .chain(config.applications.values_mut())
            .chain(config.combined.values_mut())
        {
            for file in &mut style.font_files {
                if file.is_relative() {
                    *file = base.join(&*file);
                }
            }
        }
        Ok(config)
    }

    #[cfg(test)]
    fn style_at(&self, path: &Path) -> io::Result<CompositionStyle> {
        self.legacy_config(path).map(|config| config.default)
    }
}

fn set_dotted_value(table: &mut toml::Table, key: &str, value: toml::Value) -> io::Result<()> {
    let parts: Vec<_> = key.split('.').filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        return Err(invalid("empty backend setting key"));
    }
    let mut current = table;
    for part in &parts[..parts.len() - 1] {
        current = current
            .entry(*part)
            .or_insert_with(|| toml::Value::Table(Default::default()))
            .as_table_mut()
            .ok_or_else(|| invalid(format!("backend setting parent is not a table: {key}")))?;
    }
    current.insert(parts[parts.len() - 1].into(), value);
    Ok(())
}

fn merge(base: &mut toml::Value, patch: toml::Value) {
    match (base, patch) {
        (toml::Value::Table(base), toml::Value::Table(patch)) => {
            for (key, value) in patch {
                if let Some(current) = base.get_mut(&key) {
                    merge(current, value);
                } else {
                    base.insert(key, value);
                }
            }
        }
        (base, patch) => *base = patch,
    }
}

fn with_path(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("UI config {}: {error}", path.display()),
    )
}

fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_selection_validates_only_the_active_backend_and_rejects_bad_reload() {
        let file = crate::test_support::SignalFile::new("backend-config");
        let path = file.path();
        assert!(matches!(
            UiConfig::load_backend(path, false).unwrap(),
            BackendConfig::Legacy(_)
        ));
        assert!(UiConfig::load_backend(path, true).is_err());
        std::fs::write(path, "backend='win10'\n[backends.legacy]\nunknown=true\n[backends.win10]\ntheme='dark'\nfont_point=16\n").unwrap();
        let BackendConfig::Win10(settings) = UiConfig::load_backend(path, false).unwrap() else {
            panic!("wrong backend")
        };
        assert_eq!(settings.theme, super::super::backends::win10::Theme::Dark);
        assert_eq!(settings.font_point, 16.0);
        for body in [
            "font_point=0",
            "font_point=nan",
            "max_width=100",
            "font_face=''",
            "theme='unknown'",
            "legacy_style={}",
            "font_point='large'",
        ] {
            std::fs::write(path, format!("backend='win10'\n[backends.win10]\n{body}")).unwrap();
            assert!(UiConfig::load_backend(path, true).is_err(), "{body}");
        }
        std::fs::write(path, "backend='unknown'").unwrap();
        assert!(
            UiConfig::load_backend(path, true)
                .err()
                .unwrap()
                .to_string()
                .contains("available: legacy, win10")
        );
    }

    #[test]
    fn eleven_settings_roundtrip_rejects_invalid_patch_without_changing_file() {
        let file = crate::test_support::SignalFile::new("eleven-config");
        let path = file.path();
        std::fs::write(path, "backend='eleven'\n[backends.legacy]\nunknown=true").unwrap();
        assert!(matches!(
            UiConfig::load_backend(path, true).unwrap(),
            BackendConfig::Eleven(_)
        ));
        UiConfig::apply_backend_settings(
            path,
            "eleven",
            &serde_json::json!({
                "font_point": 18.0, "theme": "dark", "accent_color": "#f80"
            }),
        )
        .unwrap();
        let BackendConfig::Eleven(settings) = UiConfig::load_backend(path, true).unwrap() else {
            panic!("wrong backend")
        };
        assert_eq!(settings.font_point, 18.0);
        assert_eq!(settings.theme, super::super::backends::eleven::Theme::Dark);
        assert_eq!(
            UiConfig::backend_settings(path, "eleven").unwrap()["accent_color"],
            "#f80"
        );
        let old = std::fs::read_to_string(path).unwrap();
        for patch in [
            serde_json::json!({"font_point": 0}),
            serde_json::json!({"accent_color": "blue"}),
            serde_json::json!({"unknown": true}),
        ] {
            assert!(UiConfig::apply_backend_settings(path, "eleven", &patch).is_err());
            assert_eq!(std::fs::read_to_string(path).unwrap(), old);
        }
    }

    #[test]
    fn abc_backend_uses_independent_validated_settings_and_control_roundtrip() {
        let file = crate::test_support::SignalFile::new("abc-config");
        let path = file.path();
        std::fs::write(path, "backend='abc'").unwrap();
        let BackendConfig::Abc(settings) = UiConfig::load_backend(path, true).unwrap() else {
            panic!("wrong backend")
        };
        assert_eq!(
            (
                settings.font_face.as_str(),
                settings.font_point,
                settings.antialiasing
            ),
            ("SimSun", 12.0, true)
        );
        assert_eq!(settings.highlight_rgba(), (0x00, 0x00, 0xff, 0xff));
        std::fs::write(
            path,
            "backend='abc'\n[backends.abc]\nfont_face='Microsoft YaHei'\nfont_point=16\nantialiasing=false\nhighlight_color='#123456'\n[backends.legacy]\nunknown=true",
        )
        .unwrap();
        let BackendConfig::Abc(settings) = UiConfig::load_backend(path, true).unwrap() else {
            panic!("wrong backend")
        };
        assert_eq!(settings.font_face, "Microsoft YaHei");
        assert_eq!(settings.font_point, 16.0);
        assert!(!settings.antialiasing);
        assert_eq!(settings.highlight_rgba(), (0x12, 0x34, 0x56, 0xff));
        let stored = UiConfig::backend_settings(path, "abc").unwrap();
        assert_eq!(stored["font_face"], "Microsoft YaHei");
        assert_eq!(stored["font_point"], 16.0);
        assert_eq!(stored["antialiasing"], false);
        assert_eq!(stored["highlight_color"], "#123456");
        UiConfig::apply_backend_settings(
            path,
            "abc",
            &serde_json::json!({"font_face": "SimSun", "font_point": 18.0, "antialiasing": true, "show_comment": false, "highlight_color": "#0f0"}),
        )
        .unwrap();
        let BackendConfig::Abc(settings) = UiConfig::load_backend(path, true).unwrap() else {
            panic!("wrong backend")
        };
        assert_eq!(
            (
                settings.font_face.as_str(),
                settings.font_point,
                settings.antialiasing
            ),
            ("SimSun", 18.0, true)
        );
        assert!(!settings.show_comment);
        assert_eq!(settings.highlight_rgba(), (0x00, 0xff, 0x00, 0xff));
        for body in [
            "antialiasing='no'",
            "show_comment='no'",
            "highlight_color='blue'",
            "highlight_color='#12'",
            "highlight_color=1.5",
            "unknown=true",
            "font_face=''",
            "font_face=\"   \"",
            "font_point=5",
            "font_point=73",
            "font_point=nan",
            "font_point='large'",
        ] {
            std::fs::write(path, format!("backend='abc'\n[backends.abc]\n{body}")).unwrap();
            assert!(UiConfig::load_backend(path, true).is_err(), "{body}");
        }
        std::fs::write(path, "backend='legacy'").unwrap();
        UiConfig::save_backend_selection(path, "abc").unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains("backend = \"abc\""));
        assert!(UiConfig::save_backend_selection(path, "lua").is_err());
    }

    #[test]
    fn backend_settings_patch_preserves_other_backends_and_validates_reload() {
        let file = crate::test_support::SignalFile::new("backend-settings");
        let path = file.path();
        std::fs::write(
            path,
            "backend='win10'\n[backends.win10]\nfont_point=14\n[backends.legacy.style]\nfont_point=20\n",
        )
        .unwrap();
        let value = UiConfig::backend_settings(path, "win10").unwrap();
        assert_eq!(value["font_point"], 14.0);
        UiConfig::apply_backend_settings(
            path,
            "win10",
            &serde_json::json!({"font_point": 18.0, "theme": "dark"}),
        )
        .unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains("font_point = 18"));
        assert!(text.contains("theme = \"dark\""));
        assert!(text.contains("[backends.legacy.style]"));
        assert!(
            UiConfig::apply_backend_settings(
                path,
                "win10",
                &serde_json::json!({"font_point": 0.0}),
            )
            .is_err()
        );
        assert_eq!(
            UiConfig::backend_settings(path, "win10").unwrap()["font_point"],
            18.0
        );
    }

    #[test]
    fn app_styles_merge_after_schema_before_defaults_and_resolve_shared_resources() {
        let config: UiConfig = toml::from_str(
            r#"
            [backends.legacy]
            font_files=["fonts/body.ttf"]
            [backends.legacy.font_aliases]
            body="Arial"
            [backends.legacy.style]
            font_face="body"
            font_point=12
            comment_font_point=9
            mark_text="global"
            [backends.legacy.style.layout]
            type="vertical"
            margin_x=15
            [backends.legacy.schema_styles.pinyin]
            font_point=18
            mark_text="schema"
            [backends.legacy.schema_styles.pinyin.layout]
            type="horizontal"
            [backends.legacy.app_styles."Editor.EXE"]
            font_point=24
            [backends.legacy.app_styles."Editor.EXE".layout]
            margin_y=20
        "#,
        )
        .unwrap();
        let resolved = config.legacy_config(Path::new("config/ui.toml")).unwrap();
        let style = resolved.style_for_application("pinyin", Some("EDITOR.exe"));
        assert_eq!(style.font_size, 32.0);
        assert_eq!(style.label_font_size, 32.0);
        assert_eq!(style.comment_font_size, 12.0);
        assert_eq!(style.mark_text, "schema");
        assert_eq!(
            style.layout,
            super::super::backends::legacy::CompositionLayout::Horizontal
        );
        assert_eq!(
            (
                style.layout_settings.margin_x,
                style.layout_settings.margin_y
            ),
            (15.0, 20.0)
        );
        assert_eq!(style.font_faces[0].family, "Arial");
        assert_eq!(style.font_files, [Path::new("config/fonts/body.ttf")]);
        assert_eq!(
            resolved
                .style_for_application("unknown", Some("editor.exe"))
                .font_size,
            32.0
        );
        assert_eq!(
            resolved
                .style_for_application("unknown", Some("editor.exe"))
                .mark_text,
            "global"
        );
        for app in [None, Some("unmatched.exe"), Some("dir/editor.exe")] {
            assert_eq!(
                resolved.style_for_application("pinyin", app),
                resolved.style_for("pinyin")
            );
        }
    }

    #[test]
    fn app_styles_validate_unused_rules_case_duplicates_and_schema_app_combinations() {
        for text in [
            "[backends.legacy.app_styles.'x.exe']\nunknown=true",
            "[backends.legacy.app_styles.'x.exe']\nfont_point=nan",
            "[backends.legacy.app_styles.'x.exe']\nfont_files=['x.ttf']",
            "[backends.legacy.app_styles.'x.exe']\ncolor_scheme='missing'",
            "[backends.legacy.app_styles.'*.exe']",
            "[backends.legacy.app_styles.'path/x.exe']",
            "[backends.legacy.app_styles.'x.exe']\n[backends.legacy.app_styles.'X.EXE']",
            "[backends.legacy.app_styles]\n'x.exe'=3",
            "[backends.legacy.schema_styles.pinyin.layout]\nmin_width=200\n[backends.legacy.app_styles.'x.exe'.layout]\nmax_width=150",
        ] {
            let config: UiConfig = toml::from_str(text).unwrap();
            assert!(config.resolve_legacy().is_err(), "{text}");
        }
        let config: UiConfig = toml::from_str("[backends.future.app_styles]\n'*.exe'=3").unwrap();
        assert!(config.resolve_legacy().is_ok());
    }

    #[test]
    fn compatibility_corrections_run_after_schema_and_application_overlays() {
        let config: UiConfig = toml::from_str(
            r#"
            [backends.legacy.style]
            font_point=-18
            [backends.legacy.style.layout]
            min_width=-100
            max_width=-400
            border_width=-2
            [backends.legacy.schema_styles.test]
            font_point=0
            label_font_point=-9
            [backends.legacy.schema_styles.test.layout]
            min_width=-200
            [backends.legacy.app_styles.'edit.exe']
            comment_font_point=-15
            [backends.legacy.app_styles.'edit.exe'.layout]
            max_width=-300
            border=-4
        "#,
        )
        .unwrap();
        let resolved = config.resolve_legacy().unwrap();
        let global = resolved.global_style();
        assert_eq!(
            (
                global.font_size,
                global.label_font_size,
                global.comment_font_size
            ),
            (16.0, 24.0, 24.0)
        );
        let combined = resolved.style_for_application("test", Some("edit.exe"));
        assert_eq!(
            (
                combined.font_size,
                combined.label_font_size,
                combined.comment_font_size
            ),
            (16.0, 12.0, 20.0)
        );
        assert_eq!(
            (
                combined.layout_settings.min_width,
                combined.layout_settings.max_width,
                combined.layout_settings.border_width
            ),
            (200.0, 300.0, 4.0)
        );
        assert_eq!(resolved.style_for("test").comment_font_size, 0.0);
        assert_eq!(
            config.backends["legacy"]["style"]["font_point"].as_integer(),
            Some(-18)
        );
    }

    #[test]
    fn schema_styles_merge_raw_fields_before_defaults_without_cross_schema_leaks() {
        let config = toml::from_str::<UiConfig>(
            r#"
            [backends.legacy.font_aliases]
            body = "Arial"
            [backends.legacy.style]
            font_face = "body"
            font_point = 12
            comment_font_point = 9
            color_scheme = "day"
            color_scheme_dark = "night"
            mark_text = "◆"
            paging_on_scroll = true
            [backends.legacy.style.layout]
            type = "vertical"
            margin_x = 15
            margin_y = 16
            min_width = 100
            [backends.legacy.preset_color_schemes.day]
            back_color = 0xffffff
            [backends.legacy.preset_color_schemes.night]
            back_color = 0x000000
            [backends.legacy.preset_color_schemes.blue]
            back_color = 0xff0000
            [backends.legacy.schema_styles.alpha]
            font_face = "body:bold"
            font_point = 24
            color_scheme = "blue"
            mark_text = ""
            paging_on_scroll = false
            [backends.legacy.schema_styles.alpha.layout]
            type = "horizontal"
            margin_x = 20
            [backends.legacy.schema_styles.beta]
            label_format = "[%s]"
        "#,
        )
        .unwrap()
        .resolve_legacy()
        .unwrap();
        let base = config.global_style();
        let alpha = config.style_for("alpha");
        let beta = config.style_for("beta");
        assert_eq!(alpha.font_size, 32.);
        assert_eq!(alpha.label_font_size, 32.);
        assert_eq!(alpha.comment_font_size, 12.);
        assert_eq!(alpha.font_faces[0].family, "Arial");
        assert_eq!(
            alpha.font_faces,
            super::super::backends::legacy::settings::parse_font_faces("Arial:bold").unwrap()
        );
        assert_eq!(
            alpha.layout,
            super::super::backends::legacy::CompositionLayout::Horizontal
        );
        assert_eq!(alpha.layout_settings.margin_x, 20.);
        assert_eq!(alpha.layout_settings.margin_y, 16.);
        assert_eq!(alpha.layout_settings.min_width, 100.);
        assert_ne!(alpha.colors, base.colors);
        assert_eq!(alpha.dark_colors, base.dark_colors);
        assert!(alpha.mark_text.is_empty());
        assert!(!alpha.paging_on_scroll);
        assert_eq!(beta.font_size, base.font_size);
        assert_eq!(beta.font_faces, base.font_faces);
        assert_eq!(beta.layout, base.layout);
        assert_eq!(beta.colors, base.colors);
        assert_eq!(beta.mark_text, "◆");
        assert!(beta.paging_on_scroll);
        assert_eq!(beta.label_format.as_str(), "[%s]");
        for id in ["", "unknown", "Alpha", "alpha.more"] {
            assert!(!config.has_schema(id));
            assert_eq!(config.style_for(id), base);
        }
    }

    #[test]
    fn schema_styles_keep_explicit_field_precedence_over_inherited_shorthands() {
        let config = toml::from_str::<UiConfig>(
            r#"
            [backends.legacy.style.layout]
            type = "vertical"
            hilite_padding_x = 3
            round_corner = 6
            [backends.legacy.schema_styles.alpha]
            horizontal = true
            [backends.legacy.schema_styles.alpha.layout]
            hilite_padding = 9
            corner_radius = 12
        "#,
        )
        .unwrap()
        .resolve_legacy()
        .unwrap();
        let alpha = config.style_for("alpha");
        assert_eq!(alpha.layout, config.global_style().layout);
        assert_eq!(alpha.layout_settings.hilite_padding_x, 3.);
        assert_eq!(alpha.layout_settings.hilite_padding_y, 9.);
        assert_eq!(alpha.layout_settings.corner_radius, 12.);
        assert_eq!(alpha.layout_settings.hilited_corner_radius, 6.);
    }

    #[test]
    fn unused_schema_styles_are_strictly_validated_and_errors_identify_the_schema() {
        for patch in [
            "font_point=nan",
            "font_point='large'",
            "unknown=true",
            "color_scheme='missing'",
            "backend='lua'",
            "font_files=['private.ttf']",
            "[backends.legacy.schema_styles.unused.layout]\nmax_width=50",
            "[backends.legacy.schema_styles.unused.layout]\nunknown=true",
        ] {
            let text = format!(
                "[backends.legacy.style.layout]\nmin_width=100\n[backends.legacy.schema_styles.unused]\n{patch}"
            );
            let config: UiConfig = toml::from_str(&text).unwrap();
            let error = config
                .legacy_config(Path::new("test-ui.toml"))
                .unwrap_err()
                .to_string();
            assert!(error.contains("unused"), "{error}");
            assert!(error.contains("test-ui.toml"), "{error}");
        }
        for text in [
            "[backends.legacy.schema_styles.'']",
            "[backends.legacy.schema_styles.' alpha ']",
            "[backends.legacy]\nschema_styles=3",
            "[backends.legacy.schema_styles]\nalpha=3",
        ] {
            let config: UiConfig = toml::from_str(text).unwrap();
            assert!(config.resolve_legacy().is_err(), "{text}");
        }
        let config: UiConfig =
            toml::from_str("[backends.future.schema_styles]\nwhatever=3").unwrap();
        assert!(config.resolve_legacy().is_ok());
    }

    #[test]
    fn font_paths_are_relative_to_ui_config_for_startup_and_reload() {
        let config: UiConfig = toml::from_str(
            r#"
            [backends.legacy]
            font_files = ["fonts/中文.ttf", 'C:\Fonts\absolute.otf']
            [backends.legacy.font_aliases]
            body = "Arial"
            [backends.legacy.style]
            font_face = "body"
            [backends.legacy.schema_styles.alpha]
            font_point = 22
        "#,
        )
        .unwrap();
        let path = Path::new(r"E:\Config\rime.toy.ui.toml");
        let style = config.style_at(path).unwrap();
        assert_eq!(
            style.font_files[0],
            Path::new(r"E:\Config").join("fonts/中文.ttf")
        );
        assert_eq!(style.font_files[1], Path::new(r"C:\Fonts\absolute.otf"));
        assert_eq!(style.font_faces[0].family, "Arial");
        let resolved = config.legacy_config(path).unwrap();
        assert_eq!(resolved.style_for("alpha").font_files, style.font_files);
    }

    #[test]
    fn all_legacy_presets_in_example_resolve() {
        let names = "aqua azure luna ink lost_temple dark_temple starcraft google solarized_rock tintin dota_2 brasil doraemon espagna gholabok kuma_shuzboz kuon macau nba ps4 skype xbox_silver youtube so_young smurfs wii android cool_breeze google_plus modern_warfare brisk starcraft_ii steam flypy metroblue psionics";
        for text in [include_str!("../../../../rime.toy.ui.toml.example")] {
            let config: UiConfig = toml::from_str(text).unwrap();
            let mut base = config.backends["legacy"].clone();
            base.as_table_mut().unwrap().remove("schema_styles");
            let mut settings: BackendSettings = base.try_into().unwrap();
            for name in names.split_whitespace() {
                let scheme = settings.preset_color_schemes.get(name).expect(name);
                assert!(
                    scheme.name.as_ref().is_some_and(|s| !s.is_empty()),
                    "{name}"
                );
                assert!(
                    scheme.author.as_ref().is_some_and(|s| !s.is_empty()),
                    "{name}"
                );
                settings.style.color_scheme = Some(name.into());
                settings.resolve().unwrap_or_else(|e| panic!("{name}: {e}"));
            }
            settings.style.color_scheme = Some("azure".into());
            let colors = settings.resolve().unwrap().colors;
            assert_eq!(
                colors.background,
                super::super::backends::legacy::Color(1, 78, 139, 255)
            );
        }
    }

    #[test]
    fn each_startup_load_reads_current_file_and_keeps_errors_visible() {
        let dir = std::env::temp_dir().join(format!("rime-ui-reload-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rime.toy.ui.toml");
        fs::write(&path, "[backends.legacy.style]\nfont_point=12\n[backends.legacy.style.layout]\nhilite_padding=3").unwrap();
        let first = UiConfig::load_legacy_style(&path).unwrap();
        fs::write(&path, "[backends.legacy.style]\nfont_point=24\nlabel_format='[%s]'\n[backends.legacy.style.layout]\ntype='horizontal'\nhilite_padding=9\nhilite_padding_x=2").unwrap();
        let second = UiConfig::load_legacy_style(&path).unwrap();
        assert_eq!(first.font_size, 16.0);
        assert_eq!(second.font_size, 32.0);
        assert_eq!(second.label_format.as_str(), "[%s]");
        assert_eq!(
            (
                second.layout_settings.hilite_padding_x,
                second.layout_settings.hilite_padding_y
            ),
            (2.0, 9.0)
        );
        fs::write(&path, "[backends.legacy.style]\nfont_point=-1").unwrap();
        assert_eq!(
            UiConfig::reload_legacy_style(&path).unwrap().font_size,
            16.0
        );
        fs::write(&path, "[backends.legacy.style]\nfont_point=-inf").unwrap();
        let error = UiConfig::load_legacy_style(&path).unwrap_err().to_string();
        assert!(error.contains(&path.display().to_string()));
        fs::remove_file(&path).unwrap();
        assert_eq!(UiConfig::load_legacy_style(&path).unwrap().font_size, 16.0);
        fs::remove_dir(&dir).unwrap();
    }
    #[test]
    fn example_and_yaml_shaped_toml_resolve() {
        let example: UiConfig =
            toml::from_str(include_str!("../../../../rime.toy.ui.toml.example")).unwrap();
        assert!(example.legacy_style().is_ok());
        let config: UiConfig = toml::from_str(
            r#"
backend = "legacy"
[backends.legacy.style]
font_face = "Microsoft YaHei, Segoe UI Emoji:1f300:1faff"
font_point = 18
horizontal = true
[backends.legacy.style.layout]
candidate_spacing = 5
"#,
        )
        .unwrap();
        let style = config.legacy_style().unwrap();
        assert_eq!(style.font_size, 24.0);
        assert_eq!(
            style.layout,
            super::super::backends::legacy::CompositionLayout::Horizontal
        );
        assert_eq!(style.font_faces[1].first, 0x1f300);
    }
    #[test]
    fn unsupported_fields_backends_and_ranges_report_errors() {
        for text in [
            "backend = 'lua'",
            "[backends.legacy.style]\nfont_point = 257",
            "[backends.legacy.style]\nshadow_radius = 5",
            "[backends.legacy.style.layout]\nmin_width = 400\nmax_width = 200",
            "[backends.legacy.style]\ncolor_scheme = 'missing'",
        ] {
            let config: UiConfig = toml::from_str(text).unwrap();
            assert!(config.legacy_style().is_err(), "{text}");
        }
        let config: UiConfig = toml::from_str("[backends.future]\ncustom = true").unwrap();
        assert!(config.legacy_style().is_ok());
    }
}
