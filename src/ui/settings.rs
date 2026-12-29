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
                text(
                    "style.font_face",
                    "Font family",
                    "Segoe UI, Microsoft YaHei, Segoe UI Emoji",
                ),
                text("style.label_font_face", "Label font family", ""),
                text("style.comment_font_face", "Comment font family", ""),
                number("style.font_point", "Font size", 12.0, 1.0, 256.0),
                number("style.label_font_point", "Label size", 12.0, 0.0, 256.0),
                number("style.comment_font_point", "Comment size", 12.0, 0.0, 256.0),
                boolean("style.horizontal", "Horizontal layout", false),
                boolean("style.vertical_text", "Vertical text", false),
                boolean(
                    "style.vertical_text_left_to_right",
                    "Vertical text left to right",
                    false,
                ),
                boolean("style.vertical_text_with_wrap", "Wrap vertical text", false),
                boolean(
                    "style.vertical_right_to_left",
                    "Vertical layout right to left",
                    false,
                ),
                boolean(
                    "style.vertical_auto_reverse",
                    "Reverse vertical layout when needed",
                    false,
                ),
                enumeration(
                    "style.preedit_type",
                    "Preedit display",
                    "composition",
                    &["composition", "preview", "preview_all"],
                ),
                enumeration(
                    "style.hover_type",
                    "Hover behavior",
                    "none",
                    &["none", "hilite", "semi_hilite"],
                ),
                enumeration(
                    "style.antialias_mode",
                    "Antialiasing",
                    "default",
                    &["default", "cleartype", "grayscale", "aliased"],
                ),
                boolean("style.click_to_capture", "Copy screenshot on click", false),
                boolean("style.fullscreen", "Fullscreen candidate window", false),
                enumeration(
                    "style.ascii_tip_mode",
                    "ASCII tip",
                    "icon_text",
                    &["icon_text", "icon", "text"],
                ),
                boolean(
                    "style.ascii_tip_follow_cursor",
                    "ASCII tip follows cursor",
                    false,
                ),
                boolean("style.paging_on_scroll", "Page on scroll", false),
                number(
                    "style.candidate_abbreviate_length",
                    "Candidate abbreviation length",
                    0.0,
                    0.0,
                    64.0,
                ),
                text("style.label_format", "Candidate label format", "%s."),
                text("style.mark_text", "Candidate mark", ""),
                text("style.color_scheme", "Color scheme", "lost_temple"),
                text("style.color_scheme_dark", "Dark color scheme", ""),
                enumeration(
                    "style.layout.type",
                    "Layout type",
                    "vertical",
                    &[
                        "vertical",
                        "horizontal",
                        "vertical_text",
                        "vertical+fullscreen",
                        "horizontal+fullscreen",
                        "vertical_text+fullscreen",
                    ],
                ),
                enumeration(
                    "style.layout.align_type",
                    "Vertical alignment",
                    "center",
                    &["top", "center", "bottom"],
                ),
                number(
                    "style.layout.linespacing",
                    "Line height (%)",
                    0.0,
                    0.0,
                    1000.0,
                ),
                number("style.layout.baseline", "Baseline (%)", 0.0, 0.0, 1000.0),
                number(
                    "style.layout.margin_x",
                    "Horizontal margin",
                    12.0,
                    -256.0,
                    4096.0,
                ),
                number(
                    "style.layout.margin_y",
                    "Vertical margin",
                    12.0,
                    -256.0,
                    4096.0,
                ),
                number("style.layout.spacing", "Row spacing", 6.0, 0.0, 256.0),
                number(
                    "style.layout.candidate_spacing",
                    "Candidate spacing",
                    4.0,
                    0.0,
                    256.0,
                ),
                number(
                    "style.layout.hilite_spacing",
                    "Highlight spacing",
                    4.0,
                    0.0,
                    256.0,
                ),
                number(
                    "style.layout.hilite_padding_x",
                    "Highlight horizontal padding",
                    4.0,
                    0.0,
                    256.0,
                ),
                number(
                    "style.layout.hilite_padding_y",
                    "Highlight vertical padding",
                    3.0,
                    0.0,
                    256.0,
                ),
                number(
                    "style.layout.min_width",
                    "Minimum width",
                    120.0,
                    0.0,
                    8192.0,
                ),
                number(
                    "style.layout.min_height",
                    "Minimum height",
                    0.0,
                    0.0,
                    8192.0,
                ),
                number("style.layout.max_width", "Maximum width", 0.0, 0.0, 8192.0),
                number(
                    "style.layout.max_height",
                    "Maximum height",
                    0.0,
                    0.0,
                    8192.0,
                ),
                number("style.layout.border_width", "Border width", 0.0, 0.0, 128.0),
                number(
                    "style.layout.corner_radius",
                    "Corner radius",
                    8.0,
                    0.0,
                    256.0,
                ),
                number(
                    "style.layout.hilited_corner_radius",
                    "Highlight corner radius",
                    4.0,
                    0.0,
                    256.0,
                ),
                enumeration(
                    "style.layout.corner_style",
                    "Corner style",
                    "legacy",
                    &["legacy", "circular", "continuous"],
                ),
                number(
                    "style.layout.shadow_radius",
                    "Shadow radius",
                    0.0,
                    0.0,
                    256.0,
                ),
                number(
                    "style.layout.shadow_offset_x",
                    "Shadow horizontal offset",
                    0.0,
                    -256.0,
                    256.0,
                ),
                number(
                    "style.layout.shadow_offset_y",
                    "Shadow vertical offset",
                    0.0,
                    -256.0,
                    256.0,
                ),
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
