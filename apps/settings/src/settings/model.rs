//! Draft editing and persistence, independent of the settings window.
use crate::ui::{
    config::registry::Registry,
    config::schema::{SettingsField, SettingsFieldKind, SettingsSchema},
    config::{BackendConfig, UiConfig},
};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, Item, Table, Value};

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

pub struct Draft {
    pub path: PathBuf,
    original: Option<String>,
    document: DocumentMut,
    changed_backends: BTreeSet<String>,
}

impl Draft {
    pub fn load(path: PathBuf) -> io::Result<Self> {
        let original = read_optional(&path)?;
        let document = original.as_deref().unwrap_or("").parse().map_err(invalid)?;
        let draft = Self {
            path,
            original,
            document,
            changed_backends: BTreeSet::new(),
        };
        draft.config()?; // Reject unknown top-level fields before displaying an editable form.
        Ok(draft)
    }

    pub fn config(&self) -> io::Result<UiConfig> {
        toml::from_str(&self.document.to_string()).map_err(invalid)
    }

    pub fn selected(&self) -> String {
        self.document
            .get("backend")
            .and_then(Item::as_str)
            .unwrap_or("legacy")
            .into()
    }

    pub fn select(&mut self, backend: &str) {
        // A valid document always has a table root.
        set(
            self.document.as_item_mut(),
            &["backend"],
            Value::from(backend),
        )
        .expect("document root is a table");
    }

    pub fn dirty(&self) -> bool {
        self.document.to_string() != self.original.as_deref().unwrap_or("")
    }

    #[cfg(test)]
    pub fn field(&self, backend: &str, field: &SettingsField) -> io::Result<EditorValue> {
        Ok(self.fields(backend, std::slice::from_ref(field))?.remove(0))
    }

    /// Resolve a page snapshot once, not once per field. In particular legacy
    /// role inheritance and font aliases must all come from the same snapshot.
    pub fn fields(&self, backend: &str, fields: &[SettingsField]) -> io::Result<Vec<EditorValue>> {
        fields_from_config(&self.config()?, backend, fields)
    }

    pub fn set(&mut self, backend: &str, key: &str, value: &EditorValue) -> io::Result<()> {
        if backend == "legacy"
            && matches!(
                key,
                "style.vertical_text"
                    | "style.horizontal"
                    | "style.fullscreen"
                    | "style.layout.type"
            )
        {
            return self.set_legacy_layout(key, value);
        }
        let mut path = vec!["backends", backend];
        if backend.starts_with("lua:")
            || backend.starts_with("wasm:")
            || backend.starts_with("web:")
        {
            path.push(key);
        } else {
            path.extend(key.split('.'));
        }
        if backend == "legacy"
            && key == "style.layout.border_width"
            && ["backends", "legacy", "style", "layout", "border"]
                .iter()
                .try_fold(self.document.as_item(), |node, key| {
                    node.as_table_like()?.get(*key)
                })
                .is_some()
        {
            // Edit the effective key, preserving its comments and spelling.
            // Writing border_width alone would be masked by the primary border.
            *path.last_mut().unwrap() = "border";
        }
        let palette =
            backend == "legacy" && matches!(key, "style.color_scheme" | "style.color_scheme_dark");
        if palette
            && matches!(value, EditorValue::Enum { index, values } if values.get(*index).is_some_and(String::is_empty))
        {
            remove(self.document.as_item_mut(), &path);
        } else {
            let raw = if backend == "legacy"
                && matches!(
                    key,
                    "style.candidate_abbreviate_length"
                        | "style.layout.linespacing"
                        | "style.layout.baseline"
                ) {
                let EditorValue::Number(number) = value else {
                    return Err(invalid("需要整数"));
                };
                if number.fract() != 0.0 {
                    return Err(invalid("需要整数"));
                }
                Value::from(*number as i64)
            } else {
                value.toml()?
            };
            set(self.document.as_item_mut(), &path, raw)?;
        }
        self.changed_backends.insert(backend.into());
        Ok(())
    }

    fn set_legacy_layout(&mut self, key: &str, value: &EditorValue) -> io::Result<()> {
        let effective = legacy_values(&self.config()?)?;
        let style = &effective["style"];
        let mut vertical = style["vertical_text"].as_bool().unwrap();
        let mut horizontal = style["horizontal"].as_bool().unwrap();
        let mut fullscreen = style["fullscreen"].as_bool().unwrap();
        match (key, value) {
            ("style.vertical_text", EditorValue::Boolean(v)) => {
                vertical = *v;
                if *v {
                    horizontal = false;
                }
            }
            ("style.horizontal", EditorValue::Boolean(v)) => {
                horizontal = *v;
                if *v {
                    vertical = false;
                }
            }
            ("style.fullscreen", EditorValue::Boolean(v)) => fullscreen = *v,
            ("style.layout.type", EditorValue::Enum { index, values }) => {
                let kind = values.get(*index).ok_or_else(|| invalid("无效布局"))?;
                vertical = kind.starts_with("vertical_text");
                horizontal = kind.starts_with("horizontal");
                fullscreen = kind.ends_with("+fullscreen");
            }
            _ => return Err(invalid("无效布局设置")),
        }
        let base = if vertical {
            "vertical_text"
        } else if horizontal {
            "horizontal"
        } else {
            "vertical"
        };
        let kind = format!("{base}{}", if fullscreen { "+fullscreen" } else { "" });
        for (field, raw) in [
            ("vertical_text", Value::from(vertical)),
            ("horizontal", Value::from(horizontal)),
            ("fullscreen", Value::from(fullscreen)),
        ] {
            set(
                self.document.as_item_mut(),
                &["backends", "legacy", "style", field],
                raw,
            )?;
        }
        remove(
            self.document.as_item_mut(),
            &["backends", "legacy", "style", "text_orientation"],
        );
        set(
            self.document.as_item_mut(),
            &["backends", "legacy", "style", "layout", "type"],
            Value::from(kind),
        )?;
        self.changed_backends.insert("legacy".into());
        Ok(())
    }

    pub fn resolve(&self, backend: &str) -> io::Result<BackendConfig> {
        let mut config = self.config()?;
        config.backend = backend.into();
        Registry::discover(&self.path)?.check(backend)?;
        config.resolve_backend(&self.path)
    }

    pub fn save(&mut self) -> io::Result<()> {
        // Validate inactive pages too: their settings must not become latent errors.
        self.resolve(&self.selected())?;
        for backend in &self.changed_backends {
            self.resolve(backend)?;
        }
        if read_optional(&self.path)? != self.original {
            return Err(invalid("配置已被其他程序修改，请重新载入后再保存。"));
        }
        let text = self.document.to_string();
        atomic_write(&self.path, &text)?;
        self.original = Some(text);
        self.changed_backends.clear();
        Ok(())
    }
}

/// Use the backend parser and resolver, including aliases and inherited role
/// fonts. This is a display snapshot only; opening a page never writes defaults.
fn legacy_values(config: &UiConfig) -> io::Result<toml::Value> {
    use crate::ui::backends::legacy::settings::BackendSettings;
    let mut raw = config
        .backends
        .get("legacy")
        .cloned()
        .unwrap_or_else(|| toml::Value::Table(Default::default()));
    if let Some(table) = raw.as_table_mut() {
        table.remove("schema_styles");
        table.remove("app_styles");
    }
    let settings: BackendSettings = raw.try_into().map_err(invalid)?;
    let resolved = settings.resolve().map_err(invalid)?;
    let mut effective = toml::Value::try_from(&settings).map_err(invalid)?;
    let style = effective.get_mut("style").unwrap().as_table_mut().unwrap();
    for (key, face) in [
        ("label_font_face", &settings.style.label_font_face),
        ("comment_font_face", &settings.style.comment_font_face),
    ] {
        style.insert(
            key.into(),
            face.as_deref()
                .filter(|face| !face.trim().is_empty())
                .unwrap_or(&settings.style.font_face)
                .into(),
        );
    }
    for (key, size) in [
        ("font_point", resolved.font_size),
        ("label_font_point", resolved.label_font_size),
        ("comment_font_point", resolved.comment_font_size),
    ] {
        style.insert(key.into(), (size * 72.0 / 96.0).into());
    }
    style.insert(
        "layout".into(),
        toml::Value::try_from(&resolved.layout_settings).map_err(invalid)?,
    );
    let kind = match resolved.layout {
        crate::ui::backends::legacy::CompositionLayout::Vertical => "vertical",
        crate::ui::backends::legacy::CompositionLayout::Horizontal => "horizontal",
        crate::ui::backends::legacy::CompositionLayout::VerticalText => "vertical_text",
        crate::ui::backends::legacy::CompositionLayout::VerticalFullscreen => "vertical+fullscreen",
        crate::ui::backends::legacy::CompositionLayout::HorizontalFullscreen => {
            "horizontal+fullscreen"
        }
        crate::ui::backends::legacy::CompositionLayout::VerticalTextFullscreen => {
            "vertical_text+fullscreen"
        }
    };
    style.insert(
        "vertical_text".into(),
        kind.starts_with("vertical_text").into(),
    );
    style.insert("horizontal".into(), kind.starts_with("horizontal").into());
    style.insert("fullscreen".into(), kind.ends_with("+fullscreen").into());
    style
        .get_mut("layout")
        .unwrap()
        .as_table_mut()
        .unwrap()
        .insert("type".into(), kind.into());
    Ok(effective)
}

fn fields_from_config(
    config: &UiConfig,
    backend: &str,
    fields: &[SettingsField],
) -> io::Result<Vec<EditorValue>> {
    let effective = if backend == "legacy" {
        Some(legacy_values(config)?)
    } else {
        None
    };
    let table = effective.as_ref().or_else(|| config.backends.get(backend));
    fields
        .iter()
        .map(|field| {
            // Plugin keys are literal manifest keys; builtin schemas use dotted paths.
            let raw = table.and_then(|table| {
                if backend.starts_with("lua:")
                    || backend.starts_with("wasm:")
                    || backend.starts_with("web:")
                {
                    table.get(&field.key)
                } else {
                    field
                        .key
                        .split('.')
                        .try_fold(table, |node, part| node.get(part))
                }
            });
            EditorValue::from_field(field, raw)
        })
        .collect()
}

fn set(item: &mut Item, path: &[&str], value: Value) -> io::Result<()> {
    if item.is_none() {
        *item = Item::Table(Table::new());
    }
    let table = item
        .as_table_like_mut()
        .ok_or_else(|| invalid("设置的父项必须是表"))?;
    if path.len() == 1 {
        let mut replacement = Item::Value(value);
        if let (Some(old), Some(new)) = (
            table.get(path[0]).and_then(Item::as_value),
            replacement.as_value_mut(),
        ) {
            *new.decor_mut() = old.decor().clone();
        }
        table.insert(path[0], replacement);
        return Ok(());
    }
    if !table.contains_key(path[0]) {
        table.insert(path[0], Item::Table(Table::new()));
    }
    set(table.get_mut(path[0]).unwrap(), &path[1..], value)
}

fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn atomic_write(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    use windows::{
        Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        },
        core::PCWSTR,
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(invalid)?
        .as_nanos();
    let temporary =
        path.with_extension(format!("toml.settings-{}-{stamp}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        let from: Vec<_> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            MoveFileExW(
                PCWSTR(from.as_ptr()),
                PCWSTR(to.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(io::Error::other)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
use std::os::windows::ffi::OsStrExt;

#[derive(Clone, Debug, PartialEq)]
pub enum EditorValue {
    Boolean(bool),
    Number(f64),
    Text(String),
    Enum { index: usize, values: Vec<String> },
}
impl EditorValue {
    fn from_field(field: &SettingsField, raw: Option<&toml::Value>) -> io::Result<Self> {
        use SettingsFieldKind::*;
        let fail = || {
            invalid(format!(
                "{} 的现有值不符合设置描述，请先修正配置文件。",
                field.key
            ))
        };
        Ok(match (&field.kind, raw) {
            (Boolean { default }, None) => Self::Boolean(*default),
            (Boolean { .. }, Some(toml::Value::Boolean(v))) => Self::Boolean(*v),
            (Number { default, .. }, None) => Self::Number(*default as f64),
            (Number { .. }, Some(toml::Value::Float(v))) if v.is_finite() => Self::Number(*v),
            (Number { .. }, Some(toml::Value::Integer(v))) => Self::Number(*v as f64),
            (Text { default }, None) => Self::Text(default.clone()),
            (Text { .. }, Some(toml::Value::String(v))) => Self::Text(v.clone()),
            // Legacy colors also accept integer literals.
            (Text { .. }, Some(toml::Value::Integer(v))) => Self::Text(format!("0x{v:x}")),
            (Enum { default, values }, value) => {
                let value = match value {
                    None => default.as_str(),
                    Some(v) => v.as_str().ok_or_else(fail)?,
                };
                Self::Enum {
                    index: values.iter().position(|v| v == value).ok_or_else(fail)?,
                    values: values.clone(),
                }
            }
            _ => return Err(fail()),
        })
    }

    pub fn default_for(field: &SettingsField) -> Self {
        Self::from_field(field, None).expect("validated settings schema")
    }

    fn toml(&self) -> io::Result<Value> {
        Ok(match self {
            Self::Boolean(v) => Value::from(*v),
            Self::Number(v) if v.is_finite() => Value::from(*v),
            Self::Number(_) => return Err(invalid("数字必须为有限值")),
            Self::Text(v) => Value::from(v.clone()),
            Self::Enum { index, values } => Value::from(
                values
                    .get(*index)
                    .ok_or_else(|| invalid("无效选项"))?
                    .clone(),
            ),
        })
    }
}

pub struct Page {
    pub id: String,
    pub title: String,
    pub schema: Option<SettingsSchema>,
    pub values: Vec<EditorValue>,
    pub error: Option<String>,
}

pub fn pages(draft: &Draft) -> io::Result<Vec<Page>> {
    let start = std::time::Instant::now();
    let registry = Registry::discover(&draft.path)?;
    super::trace_since(start, "registry discovered");
    let config = draft.config()?;
    registry
        .entries
        .iter()
        .map(|entry| {
            let start = std::time::Instant::now();
            let mut schema = if entry.id.starts_with("lua:")
                || entry.id.starts_with("wasm:")
                || entry.id.starts_with("web:")
            {
                registry.plugin(&entry.id).ok().map(|p| p.schema())
            } else {
                crate::ui::config::schema::schema(&entry.id)
            };
            if entry.id == "legacy" {
                if let Some(schema) = &mut schema {
                    palette_fields(schema, &config);
                }
            }
            let values: io::Result<Vec<_>> = schema
                .as_ref()
                .map(|s| fields_from_config(&config, &entry.id, &s.fields))
                .unwrap_or(Ok(Vec::new()));
            let (values, error) = match values {
                Ok(v) => (v, entry.error.clone()),
                Err(e) => (Vec::new(), Some(e.to_string())),
            };
            super::trace_since(start, &format!("page {} values", entry.id));
            Ok(Page {
                id: entry.id.clone(),
                title: entry.name.clone(),
                schema,
                values,
                error,
            })
        })
        .collect()
}

fn remove(item: &mut Item, path: &[&str]) {
    let Some(table) = item.as_table_like_mut() else {
        return;
    };
    if path.len() == 1 {
        table.remove(path[0]);
    } else if let Some(next) = table.get_mut(path[0]) {
        remove(next, &path[1..]);
    }
}

fn palette_fields(schema: &mut SettingsSchema, config: &UiConfig) {
    let legacy = config.backends.get("legacy");
    let mut names: Vec<String> = legacy
        .and_then(|v| v.get("preset_color_schemes"))
        .and_then(toml::Value::as_table)
        .map(|table| table.keys().cloned().collect())
        .unwrap_or_default();
    for key in ["color_scheme", "color_scheme_dark"] {
        if let Some(name) = legacy
            .and_then(|v| v.get("style"))
            .and_then(|v| v.get(key))
            .and_then(toml::Value::as_str)
        {
            names.push(name.into());
        }
    }
    names.sort();
    names.dedup();
    names.retain(|v| !v.is_empty());
    names.insert(0, String::new());
    for field in &mut schema.fields {
        if matches!(
            field.key.as_str(),
            "style.color_scheme" | "style.color_scheme_dark"
        ) {
            field.kind = SettingsFieldKind::Enum {
                default: String::new(),
                values: names.clone(),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_form_displays_corrected_values_and_edits_the_effective_border_key() {
        let file = crate::test_support::SignalFile::new("settings-negative-compat");
        let source = "backend='legacy'\n[backends.legacy.style]\nfont_point=-18\nlabel_font_point=-9\ncomment_font_point=0\n[backends.legacy.style.layout]\nborder=-3 # border comment\nborder_width=7\nspacing=-2\nhilite_padding_y=-4\n";
        fs::write(file.path(), source).unwrap();
        let mut draft = Draft::load(file.path().into()).unwrap();
        let schema = crate::ui::config::schema::schema("legacy").unwrap();
        for (key, expected) in [
            ("style.font_point", 12.0),
            ("style.label_font_point", 9.0),
            ("style.comment_font_point", 0.0),
            ("style.layout.border_width", 3.0),
            ("style.layout.spacing", 8.0),
            ("style.layout.hilite_padding_y", 4.0),
        ] {
            let field = schema.fields.iter().find(|f| f.key == key).unwrap();
            assert_eq!(
                draft.field("legacy", field).unwrap(),
                EditorValue::Number(expected),
                "{key}"
            );
        }
        assert!(!draft.dirty());
        assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
        draft
            .set(
                "legacy",
                "style.layout.border_width",
                &EditorValue::Number(2.0),
            )
            .unwrap();
        let BackendConfig::Legacy(preview) = draft.resolve("legacy").unwrap() else {
            panic!()
        };
        assert_eq!(preview.global_style().layout_settings.border_width, 2.0);
        assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
        draft.save().unwrap();
        let saved = fs::read_to_string(file.path()).unwrap();
        assert!(saved.contains("# border comment") && saved.contains("font_point=-18"));
        let config = draft.config().unwrap();
        assert_eq!(
            config.backends["legacy"]["style"]["layout"]["border"].as_float(),
            Some(2.0)
        );
        assert_eq!(
            config.backends["legacy"]["style"]["layout"]["border_width"].as_integer(),
            Some(7)
        );
    }
    #[test]
    fn legacy_form_reads_parser_defaults_aliases_and_updates_preview_layout() {
        use crate::ui::backends::legacy::CompositionLayout;
        let file = crate::test_support::SignalFile::new("settings-effective");
        let source = "backend='legacy'\n[backends.legacy.style]\nfont_point=21\ntext_orientation='vertical'\n[backends.legacy.style.layout]\nborder=3\nround_corner=9\nhilite_padding=7\ntype='horizontal'\n";
        fs::write(file.path(), source).unwrap();
        let mut draft = Draft::load(file.path().into()).unwrap();
        let schema = crate::ui::config::schema::schema("legacy").unwrap();
        let read = |draft: &Draft, key: &str| {
            draft
                .field(
                    "legacy",
                    schema.fields.iter().find(|f| f.key == key).unwrap(),
                )
                .unwrap()
        };
        assert_eq!(
            read(&draft, "style.label_font_point"),
            EditorValue::Number(21.0)
        );
        assert_eq!(
            read(&draft, "style.comment_font_point"),
            EditorValue::Number(21.0)
        );
        assert_eq!(
            read(&draft, "style.layout.border_width"),
            EditorValue::Number(3.0)
        );
        assert_eq!(
            read(&draft, "style.layout.hilited_corner_radius"),
            EditorValue::Number(9.0)
        );
        assert_eq!(
            read(&draft, "style.layout.hilite_padding_y"),
            EditorValue::Number(7.0)
        );
        assert_eq!(
            read(&draft, "style.vertical_text"),
            EditorValue::Boolean(false)
        );
        assert_eq!(
            read(&draft, "style.label_font_face"),
            read(&draft, "style.font_face")
        );
        assert_eq!(
            read(&draft, "style.comment_font_face"),
            read(&draft, "style.font_face")
        );
        assert!(!draft.dirty());
        draft
            .set(
                "legacy",
                "style.font_face",
                &EditorValue::Text("Consolas".into()),
            )
            .unwrap();
        assert_eq!(
            read(&draft, "style.label_font_face"),
            EditorValue::Text("Consolas".into())
        );
        assert_eq!(
            read(&draft, "style.comment_font_face"),
            EditorValue::Text("Consolas".into())
        );
        assert!(
            draft.config().unwrap().backends["legacy"]["style"]
                .get("label_font_face")
                .is_none()
        );
        draft
            .set(
                "legacy",
                "style.comment_font_face",
                &EditorValue::Text("SimSun".into()),
            )
            .unwrap();
        assert_eq!(
            read(&draft, "style.comment_font_face"),
            EditorValue::Text("SimSun".into())
        );
        assert_eq!(
            read(&draft, "style.label_font_face"),
            EditorValue::Text("Consolas".into())
        );
        draft
            .set("legacy", "style.vertical_text", &EditorValue::Boolean(true))
            .unwrap();
        let BackendConfig::Legacy(preview) = draft.resolve("legacy").unwrap() else {
            panic!()
        };
        assert_eq!(
            preview.global_style().layout,
            CompositionLayout::VerticalText
        );
        let EditorValue::Enum { index, values } = read(&draft, "style.layout.type") else {
            panic!()
        };
        assert_eq!(values[index], "vertical_text");
        draft
            .set("legacy", "style.fullscreen", &EditorValue::Boolean(true))
            .unwrap();
        let BackendConfig::Legacy(preview) = draft.resolve("legacy").unwrap() else {
            panic!()
        };
        assert_eq!(
            preview.global_style().layout,
            CompositionLayout::VerticalTextFullscreen
        );
        draft
            .set("legacy", "style.horizontal", &EditorValue::Boolean(true))
            .unwrap();
        assert_eq!(
            read(&draft, "style.vertical_text"),
            EditorValue::Boolean(false)
        );
        draft
            .set(
                "legacy",
                "style.layout.linespacing",
                &EditorValue::Number(125.0),
            )
            .unwrap();
        draft
            .set(
                "legacy",
                "style.layout.baseline",
                &EditorValue::Number(96.0),
            )
            .unwrap();
        draft.resolve("legacy").unwrap();
        assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
    }

    #[test]
    fn legacy_palette_choices_include_custom_names_and_inheritance_removes_override() {
        let file = crate::test_support::SignalFile::new("settings-palettes");
        fs::write(file.path(), "backend='legacy'\n[backends.legacy.style]\ncolor_scheme='custom'\n[backends.legacy.preset_color_schemes.custom]\n").unwrap();
        let mut draft = Draft::load(file.path().into()).unwrap();
        let page = pages(&draft)
            .unwrap()
            .into_iter()
            .find(|p| p.id == "legacy")
            .unwrap();
        assert!(page.error.is_none(), "{:?}", page.error);
        for key in ["style.color_scheme", "style.color_scheme_dark"] {
            let field = page
                .schema
                .as_ref()
                .unwrap()
                .fields
                .iter()
                .find(|f| f.key == key)
                .unwrap();
            let SettingsFieldKind::Enum { values, .. } = &field.kind else {
                panic!("palette must be a dropdown")
            };
            assert!(values.contains(&"custom".into()));
            draft
                .set(
                    "legacy",
                    key,
                    &EditorValue::Enum {
                        index: 0,
                        values: values.clone(),
                    },
                )
                .unwrap();
        }
        assert!(
            draft.config().unwrap().backends["legacy"]["style"]
                .get("color_scheme")
                .is_none()
        );
        draft.resolve("legacy").unwrap();
    }

    #[test]
    fn draft_preserves_other_pages_comments_and_rejects_inactive_invalid_settings() {
        let file = crate::test_support::SignalFile::new("settings-draft");
        let source = "# keep me\nbackend='abc'\n[backends.abc]\nfont_point=14 # size\n[backends.win10]\ntheme='dark'\n";
        fs::write(file.path(), source).unwrap();
        let mut draft = Draft::load(file.path().into()).unwrap();
        draft
            .set("win10", "font_point", &EditorValue::Number(0.0))
            .unwrap();
        assert!(draft.save().is_err());
        assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
        draft
            .set("win10", "font_point", &EditorValue::Number(18.0))
            .unwrap();
        draft
            .set("abc", "font_point", &EditorValue::Number(16.0))
            .unwrap();
        draft.save().unwrap();
        let text = fs::read_to_string(file.path()).unwrap();
        assert!(
            text.contains("# keep me") && text.contains("# size") && text.contains("theme='dark'")
        );
        assert_eq!(draft.selected(), "abc");
        assert!(!draft.dirty());
        fs::write(file.path(), "# external edit\nbackend='abc'").unwrap();
        draft.select("win10");
        assert!(draft.save().unwrap_err().to_string().contains("其他程序"));
        assert_eq!(
            fs::read_to_string(file.path()).unwrap(),
            "# external edit\nbackend='abc'"
        );
    }

    #[test]
    fn editing_one_nested_field_does_not_materialize_or_destroy_inherited_fields() {
        let file = crate::test_support::SignalFile::new("settings-inheritance");
        fs::write(
            file.path(),
            "backend='legacy'\n[backends.legacy.style]\nhorizontal=true\n",
        )
        .unwrap();
        let mut draft = Draft::load(file.path().into()).unwrap();
        draft
            .set("legacy", "style.font_point", &EditorValue::Number(20.0))
            .unwrap();
        let config = draft.config().unwrap();
        let style = &config.backends["legacy"]["style"];
        assert_eq!(style["horizontal"].as_bool(), Some(true));
        assert!(style.get("layout").is_none());
        assert!(style.get("label_font_point").is_none());
        assert_eq!(
            fs::read_to_string(file.path()).unwrap(),
            "backend='legacy'\n[backends.legacy.style]\nhorizontal=true\n"
        );
    }
}
