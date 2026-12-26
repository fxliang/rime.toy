//! Backend-owned settings metadata used by the UI control plane.
//! The shell owns the form and persistence; a backend owns this schema.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SettingsSchema {
    pub backend: String,
    pub title: String,
    pub fields: Vec<SettingsField>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SettingsField {
    pub key: String,
    pub title: String,
    pub kind: SettingsFieldKind,
    pub reload: SettingsReload,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SettingsFieldKind {
    Boolean {
        default: bool,
    },
    Number {
        default: f32,
        min: f32,
        max: f32,
        step: f32,
    },
    Text {
        default: String,
    },
    Enum {
        default: String,
        values: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SettingsReload {
    Live,
    RestartUi,
}

pub fn schema(backend: &str) -> Option<SettingsSchema> {
    let (title, fields) = match backend {
        "legacy" => (
            "Legacy".into(),
            vec![
                number("style.font_point", "Font size", 12.0, 1.0, 256.0),
                number("style.label_font_point", "Label size", 12.0, 0.0, 256.0),
                number("style.comment_font_point", "Comment size", 12.0, 0.0, 256.0),
                boolean("style.horizontal", "Horizontal layout", false),
                boolean("style.vertical_text", "Vertical text", false),
                text("style.color_scheme", "Color scheme", "lost_temple"),
                enumeration(
                    "style.hover_type",
                    "Hover behavior",
                    "none",
                    &["none", "hilite", "semi_hilite"],
                ),
                boolean("style.click_to_capture", "Copy screenshot on click", false),
                enumeration(
                    "style.layout.type",
                    "Layout type",
                    "vertical",
                    &["vertical", "horizontal", "vertical_text"],
                ),
                number("style.layout.max_width", "Maximum width", 0.0, 0.0, 8192.0),
            ],
        ),
        "win10" => (
            "Windows 10".into(),
            vec![
                text("font_face", "Font family", "Microsoft YaHei UI"),
                number("font_point", "Font size", 14.0, 6.0, 72.0),
                number("max_width", "Maximum width", 900.0, 160.0, 8192.0),
                enumeration("theme", "Theme", "system", &["system", "light", "dark"]),
            ],
        ),
        "eleven" => (
            "Windows 11".into(),
            vec![
                text("font_face", "Font family", "Microsoft YaHei UI"),
                number("font_point", "Font size", 10.5, 6.0, 72.0),
                number("max_width", "Maximum width", 900.0, 160.0, 8192.0),
                enumeration("theme", "Theme", "system", &["system", "light", "dark"]),
                text("accent_color", "Accent color", "system"),
                text("background_color", "Background color", "system"),
                text("text_color", "Text color", "system"),
            ],
        ),
        "abc" => (
            "ABC".into(),
            vec![
                text("font_face", "Font family", "SimSun"),
                number("font_point", "Font size", 12.0, 6.0, 72.0),
                boolean("antialiasing", "Antialiasing", true),
                boolean("show_comment", "Show comments", true),
                text("highlight_color", "Highlight color", "#0000ff"),
            ],
        ),
        _ => return None,
    };
    Some(SettingsSchema {
        backend: backend.into(),
        title,
        fields,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abc_schema_exposes_font_antialiasing_and_highlight_settings() {
        let result = self::schema("abc").unwrap();
        assert_eq!(result.backend, "abc");
        assert_eq!(
            result
                .fields
                .iter()
                .map(|field| field.key.as_str())
                .collect::<Vec<_>>(),
            [
                "font_face",
                "font_point",
                "antialiasing",
                "show_comment",
                "highlight_color"
            ]
        );
        assert_eq!(
            result.fields[0].kind,
            SettingsFieldKind::Text {
                default: "SimSun".into()
            }
        );
        assert_eq!(
            result.fields[1].kind,
            SettingsFieldKind::Number {
                default: 12.0,
                min: 6.0,
                max: 72.0,
                step: 1.0,
            }
        );
        assert_eq!(
            result.fields[2].kind,
            SettingsFieldKind::Boolean { default: true }
        );
        assert_eq!(
            result.fields[3].kind,
            SettingsFieldKind::Boolean { default: true }
        );
        assert_eq!(
            result.fields[4].kind,
            SettingsFieldKind::Text {
                default: "#0000ff".into()
            }
        );
        assert!(self::schema("rune").is_none());
    }
}

fn boolean(key: &str, title: &str, default: bool) -> SettingsField {
    SettingsField {
        key: key.into(),
        title: title.into(),
        kind: SettingsFieldKind::Boolean { default },
        reload: SettingsReload::Live,
    }
}

fn number(key: &str, title: &str, default: f32, min: f32, max: f32) -> SettingsField {
    SettingsField {
        key: key.into(),
        title: title.into(),
        kind: SettingsFieldKind::Number {
            default,
            min,
            max,
            step: 1.0,
        },
        reload: SettingsReload::Live,
    }
}

fn text(key: &str, title: &str, default: &str) -> SettingsField {
    SettingsField {
        key: key.into(),
        title: title.into(),
        kind: SettingsFieldKind::Text {
            default: default.into(),
        },
        reload: SettingsReload::Live,
    }
}

fn enumeration(key: &str, title: &str, default: &str, values: &[&str]) -> SettingsField {
    SettingsField {
        key: key.into(),
        title: title.into(),
        kind: SettingsFieldKind::Enum {
            default: default.into(),
            values: values.iter().map(|value| (*value).into()).collect(),
        },
        reload: SettingsReload::Live,
    }
}
