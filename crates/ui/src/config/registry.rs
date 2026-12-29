//! UI-local discovery. Reading manifests never executes a plugin.
use super::schema::{SettingsField, SettingsFieldKind, SettingsSchema};
use crate::protocol::view::BackendEntry;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

pub fn builtins() -> Vec<BackendEntry> {
    crate::requirements::BACKENDS
        .iter()
        .map(|id| {
            let error = crate::requirements::check(id).err();
            BackendEntry {
                id: (*id).into(),
                name: match *id {
                    "legacy" => "Legacy",
                    "win10" => "Windows 10",
                    "abc" => "ABC",
                    _ => "Windows 11",
                }
                .into(),
                available: error.is_none(),
                error,
            }
        })
        .collect()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub abi_version: u32,
    pub module: String,
    #[serde(default = "default_runtime")]
    pub runtime: String,
    #[serde(default)]
    pub settings: Vec<SettingsField>,
    #[serde(default)]
    pub resources: std::collections::BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct Plugin {
    pub manifest: Manifest,
    pub module: PathBuf,
}

impl Plugin {
    pub fn resources(
        &self,
    ) -> io::Result<std::collections::HashMap<String, crate::render::IconResource>> {
        if self.manifest.resources.len() > 32 {
            return Err(invalid("too many plugin image resources"));
        }
        let root = self
            .module
            .ancestors()
            .nth(Path::new(&self.manifest.module).components().count())
            .ok_or_else(|| invalid("missing plugin root"))?
            .canonicalize()?;
        self.manifest
            .resources
            .iter()
            .map(|(key, relative)| {
                if key.is_empty()
                    || key.len() > 128
                    || key.starts_with("status:")
                    || key.contains('\0')
                {
                    return Err(invalid("invalid image resource key"));
                }
                let path = Path::new(relative);
                if path
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
                {
                    return Err(invalid("image resource must be package-relative"));
                }
                let path = root.join(path).canonicalize()?;
                if !path.starts_with(&root)
                    || !path.is_file()
                    || fs::metadata(&path)?.len() > 8 * 1024 * 1024
                {
                    return Err(invalid("image resource escapes package or exceeds limits"));
                }
                Ok((
                    key.clone(),
                    crate::render::IconResource {
                        path: Some(path),
                        fallback: &[],
                        revision: 0,
                    },
                ))
            })
            .collect()
    }
    pub fn id(&self) -> String {
        format!("{}:{}", self.manifest.runtime, self.manifest.id)
    }

    pub fn schema(&self) -> SettingsSchema {
        SettingsSchema {
            backend: self.id(),
            title: self.manifest.name.clone(),
            fields: self.manifest.settings.clone(),
        }
    }

    pub fn settings(&self, value: &serde_json::Value) -> io::Result<serde_json::Value> {
        let table = value
            .as_object()
            .ok_or_else(|| invalid("backend settings must be a table"))?;
        if table
            .keys()
            .any(|key| !self.manifest.settings.iter().any(|f| &f.key == key))
        {
            return Err(invalid("unknown backend setting"));
        }
        let mut result = serde_json::Map::new();
        for field in &self.manifest.settings {
            let default = match &field.kind {
                SettingsFieldKind::Boolean { default } => (*default).into(),
                SettingsFieldKind::Number { default, .. } => (*default).into(),
                SettingsFieldKind::Text { default } | SettingsFieldKind::Enum { default, .. } => {
                    default.clone().into()
                }
            };
            let value = table.get(&field.key).cloned().unwrap_or(default);
            let valid = match &field.kind {
                SettingsFieldKind::Boolean { .. } => value.is_boolean(),
                SettingsFieldKind::Number { min, max, .. } => value
                    .as_f64()
                    .is_some_and(|v| v.is_finite() && v >= *min as f64 && v <= *max as f64),
                SettingsFieldKind::Text { .. } => value
                    .as_str()
                    .is_some_and(|v| v.len() <= 4096 && !v.contains('\0')),
                SettingsFieldKind::Enum { values, .. } => value
                    .as_str()
                    .is_some_and(|v| values.iter().any(|item| item == v)),
            };
            if !valid {
                return Err(invalid(format!("invalid backend setting: {}", field.key)));
            }
            result.insert(field.key.clone(), value);
        }
        Ok(result.into())
    }
}

pub struct Registry {
    pub entries: Vec<BackendEntry>,
    plugins: Vec<Plugin>,
}

impl Registry {
    pub fn discover(config: &Path) -> io::Result<Self> {
        let root = config.parent().unwrap_or(Path::new(".")).join("backend");
        let mut result = Self {
            entries: builtins(),
            plugins: Vec::new(),
        };
        let directories = match fs::read_dir(&root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(result),
            Err(error) => return Err(error),
        };
        let root = root.canonicalize()?;
        let mut paths = Vec::new();
        for entry in directories {
            let entry = entry?;
            if entry.path().is_dir() {
                paths.push(entry.path());
                if paths.len() > 32 {
                    return Err(invalid("too many backend directories (maximum 32)"));
                }
            }
        }
        paths.sort();
        for path in paths {
            let loaded = load(&root, &path);
            match loaded {
                Ok(plugin) => {
                    let id = plugin.id();
                    if let Some(previous) = result.entries.iter_mut().find(|entry| entry.id == id) {
                        previous.available = false;
                        previous.error = Some("duplicate backend ID".into());
                        continue;
                    }
                    let error = if plugin.manifest.runtime == "lua" && !cfg!(feature = "lua-ui") {
                        Some("Lua backend requires the lua-ui feature".into())
                    } else if plugin.manifest.runtime == "web" {
                        crate::shell::webview::check_available()
                            .err()
                            .map(|e| e.to_string())
                    } else {
                        crate::requirements::check_renderer(
                            crate::requirements::Renderer::HwndDirect2D,
                        )
                        .err()
                    };
                    let available = error.is_none();
                    result.entries.push(BackendEntry {
                        id,
                        name: plugin.manifest.name.clone(),
                        available,
                        error,
                    });
                    if available {
                        result.plugins.push(plugin);
                    }
                }
                Err(error) => result.entries.push(BackendEntry {
                    id: format!("invalid:{}", result.entries.len()),
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .chars()
                        .take(64)
                        .collect(),
                    available: false,
                    error: Some(error.to_string().chars().take(256).collect()),
                }),
            }
        }
        Ok(result)
    }

    pub fn plugin(&self, id: &str) -> io::Result<Plugin> {
        self.check(id)?;
        self.plugins
            .iter()
            .find(|plugin| plugin.id() == id)
            .cloned()
            .ok_or_else(|| invalid(format!("backend plugin not found: {id}")))
    }

    pub fn check(&self, id: &str) -> io::Result<()> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| invalid(format!("unsupported UI backend: {id}")))?;
        if !entry.available {
            return Err(invalid(
                entry.error.as_deref().unwrap_or("backend unavailable"),
            ));
        }
        Ok(())
    }
}

fn load(root: &Path, path: &Path) -> io::Result<Plugin> {
    let directory = path.canonicalize()?;
    if !directory.starts_with(root) {
        return Err(invalid("backend directory escapes plugin root"));
    }
    let manifest_path = directory.join("backend.toml").canonicalize()?;
    if !manifest_path.starts_with(&directory) || fs::metadata(&manifest_path)?.len() > 65536 {
        return Err(invalid("invalid or oversized backend manifest"));
    }
    let manifest: Manifest =
        toml::from_str(&fs::read_to_string(manifest_path)?).map_err(invalid)?;
    if manifest.id.is_empty()
        || manifest.id.len() > 96
        || !manifest
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        || manifest.name.trim().is_empty()
        || manifest.name.len() > 128
        || manifest.name.chars().any(char::is_control)
        || manifest.version.is_empty()
        || manifest.version.len() > 64
        || !matches!(manifest.runtime.as_str(), "wasm" | "lua" | "web")
    {
        return Err(invalid("invalid backend identity or unsupported WASM ABI"));
    }
    if Path::new(&manifest.module)
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(invalid("module must be a relative path inside its backend"));
    }
    let module = directory.join(&manifest.module).canonicalize()?;
    if manifest.runtime == "web" && !manifest.resources.is_empty() {
        return Err(invalid(
            "Web backend uses package-relative URLs; scene resources are unsupported",
        ));
    }
    if !module.starts_with(&directory)
        || !module.is_file()
        || fs::metadata(&module)?.len()
            > if manifest.runtime == "lua" {
                1024 * 1024
            } else {
                4 * 1024 * 1024
            }
    {
        return Err(invalid("invalid or oversized backend module path"));
    }
    let abi = if manifest.runtime == "web" {
        crate::backends::web::ABI_VERSION
    } else {
        rime_toy_ui_sdk::ABI_VERSION
    };
    if manifest.abi_version != abi {
        return Err(invalid(
            "unsupported backend ABI; update host, UI and plugins together",
        ));
    }
    let mut keys = BTreeSet::new();
    if manifest.settings.len() > 64 {
        return Err(invalid("too many settings"));
    }
    for field in &manifest.settings {
        if field.key.is_empty()
            || field.key.len() > 64
            || !field
                .key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || !keys.insert(&field.key)
        {
            return Err(invalid("invalid or duplicate setting key"));
        }
        if let SettingsFieldKind::Number {
            min,
            max,
            step,
            default,
        } = field.kind
            && (!min.is_finite()
                || !max.is_finite()
                || !step.is_finite()
                || !default.is_finite()
                || min > max
                || step <= 0.0)
        {
            return Err(invalid("invalid numeric setting schema"));
        }
    }
    let plugin = Plugin { manifest, module };
    plugin.settings(&serde_json::json!({}))?;
    Ok(plugin)
}

fn default_runtime() -> String {
    "wasm".into()
}

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
pub(crate) struct Fixture(pub PathBuf);

#[cfg(test)]
impl Fixture {
    pub fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "rime-wasm-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    pub fn config(&self) -> PathBuf {
        self.0.join("rime.toy.ui.toml")
    }
    pub fn package(&self, name: &str, manifest: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join("backend").join(name);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("backend.toml"), manifest).unwrap();
        fs::write(path.join("ui.wasm"), bytes).unwrap();
        path
    }
}

#[cfg(test)]
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MANIFEST: &str =
        include_str!("../../../../examples/wasm-backends/horizontal/backend.toml");

    #[test]
    fn web_manifest_has_independent_abi_and_strict_settings() {
        let fixture = Fixture::new();
        let manifest = include_str!("../../../../examples/web-backends/example.web/backend.toml");
        let package = fixture.package("web", manifest, b"");
        fs::write(package.join("index.html"), "<!doctype html>").unwrap();
        let root = fixture.0.join("backend").canonicalize().unwrap();
        let plugin = load(&root, &package).unwrap();
        assert_eq!(plugin.id(), "web:example.web");
        assert_eq!(
            plugin.settings(&serde_json::json!({})).unwrap()["font_size"],
            16.0
        );
        assert!(
            plugin
                .settings(&serde_json::json!({"renderer":"hwnd_direct2d"}))
                .is_err()
        );
        assert!(
            plugin
                .settings(&serde_json::json!({"font_size":100}))
                .is_err()
        );
        fs::write(
            package.join("backend.toml"),
            manifest.replace("abi_version = 1", "abi_version = 2"),
        )
        .unwrap();
        assert!(load(&root, &package).is_err());
        fs::write(
            package.join("backend.toml"),
            manifest.replace("index.html", "../index.html"),
        )
        .unwrap();
        assert!(load(&root, &package).is_err());
    }

    #[test]
    fn image_resources_are_explicit_bounded_and_package_relative() {
        let fixture = Fixture::new();
        let path = fixture.package("images", MANIFEST, b"");
        fs::write(
            path.join("image.ico"),
            include_bytes!("../../../../resource/en.ico"),
        )
        .unwrap();
        let mut plugin = Registry::discover(&fixture.config())
            .unwrap()
            .plugin("wasm:example.horizontal")
            .unwrap();
        plugin
            .manifest
            .resources
            .insert("toolbar".into(), "image.ico".into());
        assert!(
            plugin.resources().unwrap()["toolbar"]
                .path
                .as_ref()
                .unwrap()
                .ends_with("image.ico")
        );
        for invalid in ["../image.ico", "/outside.ico", "C:\\outside.ico"] {
            plugin
                .manifest
                .resources
                .insert("toolbar".into(), invalid.into());
            assert!(plugin.resources().is_err());
        }
    }

    #[test]
    fn discovers_without_executing_and_rejects_duplicates_abi_and_escaped_paths() {
        let fixture = Fixture::new();
        fixture.package("first", MANIFEST, b"not executable WASM");
        let registry = Registry::discover(&fixture.config()).unwrap();
        let plugin = registry.plugin("wasm:example.horizontal").unwrap();
        assert_eq!(plugin.manifest.name, "WASM Horizontal");
        fixture.package("duplicate", MANIFEST, b"");
        assert!(
            Registry::discover(&fixture.config())
                .unwrap()
                .plugin("wasm:example.horizontal")
                .is_err()
        );
        for (name, manifest) in [
            (
                "bad-abi",
                MANIFEST.replace("abi_version = 2", "abi_version = 99"),
            ),
            (
                "escape",
                MANIFEST.replace("module = \"ui.wasm\"", "module = \"../first/ui.wasm\""),
            ),
        ] {
            fixture.package(name, &manifest, b"");
        }
        let registry = Registry::discover(&fixture.config()).unwrap();
        assert!(registry.entries.iter().filter(|e| !e.available).count() >= 3);
    }

    #[test]
    fn schema_defaults_unknown_fields_and_dynamic_selection_are_validated() {
        let fixture = Fixture::new();
        fixture.package("first", MANIFEST, b"");
        let plugin = Registry::discover(&fixture.config())
            .unwrap()
            .plugin("wasm:example.horizontal")
            .unwrap();
        assert_eq!(
            plugin.settings(&serde_json::json!({})).unwrap()["font_point"],
            14.0
        );
        for settings in [
            serde_json::json!({"unknown": 1}),
            serde_json::json!({"font_point": 1000}),
            serde_json::json!({"theme": "unknown"}),
        ] {
            assert!(plugin.settings(&settings).is_err());
        }
        crate::config::UiConfig::save_backend_selection(
            &fixture.config(),
            "wasm:example.horizontal",
        )
        .unwrap();
        assert!(matches!(
            crate::config::UiConfig::load_backend(&fixture.config(), true).unwrap(),
            crate::config::BackendConfig::Wasm { .. }
        ));
        assert!(
            crate::config::UiConfig::apply_backend_settings(
                &fixture.config(),
                "wasm:example.horizontal",
                &serde_json::json!({"font_point": 1000}),
            )
            .is_err()
        );
        assert!(crate::config::UiConfig::load_backend(&fixture.config(), true).is_ok());
    }
}
