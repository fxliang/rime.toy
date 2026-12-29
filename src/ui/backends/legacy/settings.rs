pub use super::color::{ColorFormat, ColorScheme, ColorValue};
use super::{CompositionLayout, CompositionStyle, LabelFormat};
pub use crate::ui::render::{AntialiasMode, CornerStyle};
pub(crate) use crate::ui::renderers::text::FontSlant;
pub use crate::ui::renderers::text::{FontFace, parse_font_faces};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct BackendSettings {
    /// UI-local extensions; aliases name one family, not a fallback expression.
    pub font_aliases: BTreeMap<String, String>,
    pub font_files: Vec<PathBuf>,
    pub style: StyleSettings,
    pub preset_color_schemes: BTreeMap<String, ColorScheme>,
}

/// Legacy's combined tip is the default; the explicit mode is a Rust extension.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AsciiTipMode {
    #[default]
    IconText,
    Icon,
    Text,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoverType {
    #[default]
    None,
    Hilite,
    SemiHilite,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PreeditType {
    #[default]
    Composition,
    Preview,
    PreviewAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextOrientation {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleSettings {
    pub preedit_type: PreeditType,
    pub text_orientation: Option<TextOrientation>,
    pub click_to_capture: bool,
    pub vertical_right_to_left: bool,
    pub vertical_auto_reverse: bool,
    pub hover_type: HoverType,
    pub antialias_mode: AntialiasMode,
    pub font_face: String,
    pub label_font_face: Option<String>,
    pub comment_font_face: Option<String>,
    pub font_point: f32,
    pub label_font_point: Option<f32>,
    pub comment_font_point: Option<f32>,
    pub horizontal: bool,
    pub vertical_text: bool,
    pub vertical_text_left_to_right: bool,
    pub vertical_text_with_wrap: bool,
    pub candidate_abbreviate_length: i32,
    pub fullscreen: bool,
    pub ascii_tip_mode: AsciiTipMode,
    pub ascii_tip_follow_cursor: bool,
    pub label_format: String,
    pub mark_text: String,
    pub paging_on_scroll: bool,
    pub color_scheme: Option<String>,
    pub color_scheme_dark: Option<String>,
    pub layout: LayoutSettings,
}

impl Default for StyleSettings {
    fn default() -> Self {
        Self {
            preedit_type: Default::default(),
            text_orientation: None,
            click_to_capture: false,
            vertical_right_to_left: false,
            vertical_auto_reverse: false,
            hover_type: HoverType::None,
            antialias_mode: AntialiasMode::default(),
            font_face: "Segoe UI, Microsoft YaHei, Segoe UI Emoji".into(),
            label_font_face: None,
            comment_font_face: None,
            font_point: 12.0,
            label_font_point: None,
            comment_font_point: None,
            horizontal: false,
            vertical_text: false,
            vertical_text_left_to_right: false,
            vertical_text_with_wrap: false,
            candidate_abbreviate_length: 0,
            fullscreen: false,
            ascii_tip_mode: AsciiTipMode::default(),
            ascii_tip_follow_cursor: false,
            label_format: "%s.".into(),
            mark_text: String::new(),
            paging_on_scroll: false,
            color_scheme: None,
            color_scheme_dark: None,
            layout: LayoutSettings::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct LayoutSettings {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub align_type: Alignment,
    /// Legacy percentages of each role's font size. Both must be nonzero.
    pub linespacing: u32,
    pub baseline: u32,
    pub margin_x: f32,
    pub margin_y: f32,
    pub spacing: f32,
    pub candidate_spacing: f32,
    pub hilite_spacing: f32,
    pub hilite_padding: Option<f32>,
    pub hilite_padding_x: f32,
    pub hilite_padding_y: f32,
    pub min_width: f32,
    pub min_height: f32,
    pub max_width: f32,
    pub max_height: f32,
    pub border_width: f32,
    pub corner_radius: f32,
    pub hilited_corner_radius: f32,
    pub corner_style: CornerStyle,
    pub shadow_radius: f32,
    pub shadow_offset_x: f32,
    pub shadow_offset_y: f32,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    Top,
    #[default]
    Center,
    Bottom,
}

impl Alignment {
    pub fn offset(self, available: f32, content: f32) -> f32 {
        let extra = (available - content).max(0.0);
        match self {
            Self::Top => 0.0,
            Self::Center => extra / 2.0,
            Self::Bottom => extra,
        }
    }
}

impl<'de> Deserialize<'de> for LayoutSettings {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(default, deny_unknown_fields)]
        struct Fields {
            #[serde(rename = "type")]
            kind: Option<String>,
            align_type: Option<Alignment>,
            linespacing: i32,
            baseline: i32,
            margin_x: Option<f32>,
            margin_y: Option<f32>,
            spacing: Option<f32>,
            candidate_spacing: Option<f32>,
            hilite_spacing: Option<f32>,
            hilite_padding: Option<f32>,
            hilite_padding_x: Option<f32>,
            hilite_padding_y: Option<f32>,
            min_width: Option<f32>,
            min_height: Option<f32>,
            max_width: Option<f32>,
            max_height: Option<f32>,
            border: Option<f32>,
            border_width: Option<f32>,
            corner_radius: Option<f32>,
            round_corner: Option<f32>,
            hilited_corner_radius: Option<f32>,
            corner_style: Option<CornerStyle>,
            shadow_radius: Option<f32>,
            shadow_offset_x: Option<f32>,
            shadow_offset_y: Option<f32>,
        }
        let f = Fields::deserialize(deserializer)?;
        let defaults = Self::default();
        Ok(Self {
            kind: f.kind,
            align_type: f.align_type.unwrap_or_default(),
            linespacing: f.linespacing.unsigned_abs(),
            baseline: f.baseline.unsigned_abs(),
            margin_x: f.margin_x.unwrap_or(defaults.margin_x),
            margin_y: f.margin_y.unwrap_or(defaults.margin_y),
            spacing: f.spacing.unwrap_or(defaults.spacing),
            candidate_spacing: f.candidate_spacing.unwrap_or(defaults.candidate_spacing),
            hilite_spacing: f.hilite_spacing.unwrap_or(defaults.hilite_spacing),
            hilite_padding: f.hilite_padding,
            hilite_padding_x: f
                .hilite_padding_x
                .or(f.hilite_padding)
                .unwrap_or(defaults.hilite_padding_x),
            hilite_padding_y: f
                .hilite_padding_y
                .or(f.hilite_padding)
                .unwrap_or(defaults.hilite_padding_y),
            min_width: f.min_width.unwrap_or(defaults.min_width),
            min_height: f.min_height.unwrap_or(defaults.min_height),
            max_width: f.max_width.unwrap_or(defaults.max_width),
            max_height: f.max_height.unwrap_or(defaults.max_height),
            // LoadWeaselUIStyle reads border first, then its border_width alias.
            border_width: f.border.or(f.border_width).unwrap_or(defaults.border_width),
            corner_radius: f
                .corner_radius
                .or(f.round_corner)
                .unwrap_or(defaults.corner_radius),
            hilited_corner_radius: f
                .hilited_corner_radius
                .or(f.round_corner)
                .unwrap_or(defaults.hilited_corner_radius),
            corner_style: f.corner_style.unwrap_or(defaults.corner_style),
            shadow_radius: f.shadow_radius.unwrap_or(defaults.shadow_radius).abs(),
            shadow_offset_x: f.shadow_offset_x.unwrap_or(defaults.shadow_offset_x),
            shadow_offset_y: f.shadow_offset_y.unwrap_or(defaults.shadow_offset_y),
        })
    }
}

impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            kind: None,
            align_type: Alignment::Center,
            linespacing: 0,
            baseline: 0,
            margin_x: 12.0,
            margin_y: 12.0,
            spacing: 6.0,
            candidate_spacing: 4.0,
            hilite_spacing: 4.0,
            hilite_padding: None,
            hilite_padding_x: 4.0,
            hilite_padding_y: 3.0,
            min_width: 120.0,
            min_height: 0.0,
            max_width: 0.0,
            max_height: 0.0,
            border_width: 0.0,
            corner_radius: 8.0,
            hilited_corner_radius: 4.0,
            corner_style: CornerStyle::Legacy,
            shadow_radius: 0.0,
            shadow_offset_x: 0.0,
            shadow_offset_y: 0.0,
        }
    }
}

impl BackendSettings {
    pub fn resolve(&self) -> Result<CompositionStyle, String> {
        let mut aliases = BTreeMap::new();
        let valid_family =
            |value: &str| !value.trim().is_empty() && !value.contains([',', ':', '\0']);
        for (name, family) in &self.font_aliases {
            if !valid_family(name) || !valid_family(family) {
                return Err(format!(
                    "font_aliases must map a single family name: {name:?}"
                ));
            }
            if aliases
                .insert(name.trim().to_lowercase(), family.trim())
                .is_some()
            {
                return Err(format!("duplicate font alias (case insensitive): {name}"));
            }
        }
        let resolve_family = |name: &str| -> Result<String, String> {
            let mut current = name;
            let mut visited = std::collections::BTreeSet::new();
            while let Some(next) = aliases.get(&current.to_lowercase()) {
                if !visited.insert(current.to_lowercase()) {
                    return Err(format!("font_aliases cycle involving {name:?}"));
                }
                current = next;
            }
            Ok(current.to_owned())
        };
        // Validate unused aliases too: malformed active-backend fields are errors.
        for name in aliases.keys() {
            resolve_family(name)?;
        }
        for path in &self.font_files {
            if path.as_os_str().is_empty() || path.to_string_lossy().contains('\0') {
                return Err("font_files contains an empty or invalid path".into());
            }
        }
        let parse_faces = |value: &str| -> Result<Vec<FontFace>, String> {
            let mut faces = parse_font_faces(value)?;
            for face in &mut faces {
                face.family = resolve_family(&face.family)?;
            }
            Ok(faces)
        };
        let s = &self.style;
        let mut layout_settings = s.layout.clone();
        // Legacy accepts accidental minus signs on lengths. Normalize the
        // effective copy, after aliases/overlays, also for programmatic callers.
        // Margins and shadow offsets have meaningful signs and are excluded.
        for value in [
            &mut layout_settings.spacing,
            &mut layout_settings.candidate_spacing,
            &mut layout_settings.hilite_spacing,
            &mut layout_settings.hilite_padding_x,
            &mut layout_settings.hilite_padding_y,
            &mut layout_settings.min_width,
            &mut layout_settings.min_height,
            &mut layout_settings.max_width,
            &mut layout_settings.max_height,
            &mut layout_settings.border_width,
            &mut layout_settings.corner_radius,
            &mut layout_settings.hilited_corner_radius,
            &mut layout_settings.shadow_radius,
        ] {
            *value = value.abs();
        }
        layout_settings.hilite_padding = layout_settings.hilite_padding.map(f32::abs);
        let l = &layout_settings;
        let range = |name: &str, value: f32, min: f32, max: f32| {
            if !value.is_finite() || !(min..=max).contains(&value) {
                Err(format!("{name} must be in {min}..={max}"))
            } else {
                Ok(())
            }
        };
        // Nonfinite input is malformed, not the legacy <= 0 fallback case.
        let font_point = if s.font_point.is_finite() && s.font_point <= 0.0 {
            12.0
        } else {
            s.font_point
        };
        // The original loader rereads the raw font_point key for role fallback
        // and then takes abs; it does not inherit the repaired primary value.
        let label_font_point = s.label_font_point.unwrap_or(s.font_point).abs();
        let comment_font_point = s.comment_font_point.unwrap_or(s.font_point).abs();
        range("font_point", font_point, 1.0, 256.0)?;
        for (name, value) in [
            ("label_font_point", label_font_point),
            ("comment_font_point", comment_font_point),
        ] {
            if value != 0.0 {
                range(name, value, 1.0, 256.0)?;
            }
        }
        for (name, value) in [("margin_x", l.margin_x), ("margin_y", l.margin_y)] {
            range(name, value, -256.0, 256.0)?;
        }
        for (name, value) in [
            ("spacing", l.spacing),
            ("candidate_spacing", l.candidate_spacing),
            ("hilite_spacing", l.hilite_spacing),
            ("hilite_padding_x", l.hilite_padding_x),
            ("hilite_padding_y", l.hilite_padding_y),
            ("border_width", l.border_width),
            ("corner_radius", l.corner_radius),
            ("hilited_corner_radius", l.hilited_corner_radius),
        ] {
            range(name, value, 0.0, 256.0)?;
        }
        for (name, value) in [
            ("shadow_radius", l.shadow_radius),
            ("shadow_offset_x", l.shadow_offset_x.abs()),
            ("shadow_offset_y", l.shadow_offset_y.abs()),
        ] {
            range(name, value, 0.0, 256.0)?;
        }
        for (name, value) in [
            ("min_width", l.min_width),
            ("max_width", l.max_width),
            ("min_height", l.min_height),
            ("max_height", l.max_height),
        ] {
            range(name, value, 0.0, 8192.0)?;
        }
        if let Some(padding) = l.hilite_padding {
            range("hilite_padding", padding, 0.0, 256.0)?;
        }
        let label_format = LabelFormat::parse(&s.label_format)?;
        for (name, value) in [("linespacing", l.linespacing), ("baseline", l.baseline)] {
            range(name, value as f32, 0.0, 1000.0)?;
        }
        let mut layout = match l.kind.as_deref() {
            Some("vertical") => CompositionLayout::Vertical,
            Some("horizontal") => CompositionLayout::Horizontal,
            Some("vertical_text") => CompositionLayout::VerticalText,
            Some("vertical+fullscreen") => CompositionLayout::VerticalFullscreen,
            Some("horizontal+fullscreen") => CompositionLayout::HorizontalFullscreen,
            Some("vertical_text+fullscreen") => CompositionLayout::VerticalTextFullscreen,
            Some(other) => return Err(format!("unsupported layout.type: {other}")),
            None => match (
                s.vertical_text || s.text_orientation == Some(TextOrientation::Vertical),
                s.horizontal,
                s.fullscreen,
            ) {
                (true, _, true) => CompositionLayout::VerticalTextFullscreen,
                (true, _, false) => CompositionLayout::VerticalText,
                (_, true, true) => CompositionLayout::HorizontalFullscreen,
                (_, true, false) => CompositionLayout::Horizontal,
                (_, _, true) => CompositionLayout::VerticalFullscreen,
                _ => CompositionLayout::Vertical,
            },
        };
        // Upstream reapplies this combination after layout.type has been read.
        if s.fullscreen
            && (s.vertical_text || s.text_orientation == Some(TextOrientation::Vertical))
        {
            layout = CompositionLayout::VerticalTextFullscreen;
        }
        // 旧版 _UpdateUIStyle：当前未实现 inline_preedit，编码区始终按
        // !inline_preedit 布局。高亮 padding 会向外扩张，必须同时加大
        // spacing/hilite_spacing，避免软光标或相邻文字被高亮背景压住。
        let l = &mut layout_settings;
        match layout {
            CompositionLayout::VerticalFullscreen | CompositionLayout::HorizontalFullscreen => {
                l.max_width = 0.0;
            }
            CompositionLayout::VerticalTextFullscreen => l.max_height = 0.0,
            _ => {}
        }
        // Validate effective limits, after the fullscreen axis is disabled.
        // Nonfinite and out-of-budget source values were already rejected above.
        if (l.max_width > 0.0 && l.max_width < l.min_width)
            || (l.max_height > 0.0 && l.max_height < l.min_height)
        {
            return Err("layout maximum must be zero or at least the minimum".into());
        }
        // Deliberately match the original equality check: vertical-text
        // fullscreen uses the non-vertical-text spacing branch.
        if layout == CompositionLayout::VerticalText {
            l.spacing = l.spacing.max(l.hilite_padding_x * 2.0);
            l.candidate_spacing = l.candidate_spacing.max(l.hilite_padding_x * 2.0);
            if s.vertical_text_with_wrap {
                l.candidate_spacing = l.candidate_spacing.max(l.hilite_padding_y * 2.0);
            }
            l.hilite_spacing = l.hilite_spacing.max(l.hilite_padding_y);
        } else {
            l.spacing = l.spacing.max(l.hilite_padding_y * 2.0);
            let vertical_candidates = matches!(
                layout,
                CompositionLayout::Vertical | CompositionLayout::VerticalFullscreen
            );
            l.candidate_spacing = l.candidate_spacing.max(if vertical_candidates {
                l.hilite_padding_y * 2.0
            } else {
                l.hilite_padding_x * 2.0
            });
            l.hilite_spacing = l.hilite_spacing.max(l.hilite_padding_x);
        }
        // Keep the legacy hide-candidates sign while clamping its magnitude.
        let margin = |value: f32, padding: f32| {
            let magnitude = value.abs().max(padding);
            if value < 0.0 { -magnitude } else { magnitude }
        };
        l.margin_x = margin(l.margin_x, l.hilite_padding_x);
        l.margin_y = margin(l.margin_y, l.hilite_padding_y);
        let font_faces = parse_faces(&s.font_face)?;
        let role_faces = |value: &Option<String>| match value.as_deref().map(str::trim) {
            None | Some("") => Ok(font_faces.clone()),
            Some(value) => parse_faces(value),
        };
        let palette = |key: &str, name: &str| {
            self.preset_color_schemes
                .get(name)
                .map(ColorScheme::palette)
                .ok_or_else(|| format!("unknown {key}: {name}"))
        };
        Ok(CompositionStyle {
            preedit_type: s.preedit_type,
            font_files: self.font_files.clone(),
            click_to_capture: s.click_to_capture,
            vertical_right_to_left: s.vertical_right_to_left,
            vertical_auto_reverse: s.vertical_auto_reverse,
            hover_type: s.hover_type,
            colors: s
                .color_scheme
                .as_deref()
                .map(|name| palette("color_scheme", name))
                .transpose()?
                .unwrap_or_default(),
            dark_colors: s
                .color_scheme_dark
                .as_deref()
                .map(|name| palette("color_scheme_dark", name))
                .transpose()?,
            layout,
            corner_style: layout_settings.corner_style,
            antialias_mode: s.antialias_mode,
            font_size: font_point * 96.0 / 72.0,
            label_font_size: label_font_point * 96.0 / 72.0,
            comment_font_size: comment_font_point * 96.0 / 72.0,
            label_font_faces: role_faces(&s.label_font_face)?,
            comment_font_faces: role_faces(&s.comment_font_face)?,
            font_faces,
            vertical_text_left_to_right: s.vertical_text_left_to_right,
            vertical_text_with_wrap: s.vertical_text_with_wrap,
            candidate_abbreviate_length: s.candidate_abbreviate_length.unsigned_abs() as usize,
            ascii_tip_mode: s.ascii_tip_mode,
            ascii_tip_follow_cursor: s.ascii_tip_follow_cursor,
            label_format,
            mark_text: s.mark_text.clone(),
            paging_on_scroll: s.paging_on_scroll,
            candidate_spacing: layout_settings.candidate_spacing,
            layout_settings,
            ..CompositionStyle::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_lengths_correct_accidental_minus_signs_but_preserve_signed_fields() {
        let settings: BackendSettings = toml::from_str(
            r#"
            [style]
            label_font_point=-9
            comment_font_point=-15
            [style.layout]
            min_width=-100
            max_width=-400
            min_height=-20
            max_height=-200
            spacing=-21
            candidate_spacing=-22
            hilite_spacing=-23
            hilite_padding=-5
            hilite_padding_x=-3
            border=-2
            border_width=-7
            round_corner=-8
            corner_radius=-10
            shadow_radius=-4
            margin_x=-1
            margin_y=-30
            shadow_offset_x=-6
            shadow_offset_y=-7
        "#,
        )
        .unwrap();
        let style = settings.resolve().unwrap();
        let l = &style.layout_settings;
        assert_eq!(
            (style.label_font_size, style.comment_font_size),
            (12.0, 20.0)
        );
        assert_eq!(
            (l.min_width, l.max_width, l.min_height, l.max_height),
            (100.0, 400.0, 20.0, 200.0)
        );
        assert_eq!(
            (l.spacing, l.candidate_spacing, l.hilite_spacing),
            (21.0, 22.0, 23.0)
        );
        assert_eq!((l.hilite_padding_x, l.hilite_padding_y), (3.0, 5.0));
        assert_eq!(
            (l.border_width, l.corner_radius, l.hilited_corner_radius),
            (2.0, 10.0, 8.0)
        );
        assert_eq!((l.margin_x, l.margin_y), (-3.0, -30.0));
        assert_eq!(
            (l.shadow_radius, l.shadow_offset_x, l.shadow_offset_y),
            (4.0, -6.0, -7.0)
        );
        // Reading/resolving does not repair the user's source in place.
        assert_eq!(settings.style.layout.spacing, -21.0);
        let roundtrip: BackendSettings =
            toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(roundtrip.resolve().unwrap(), style);
    }

    #[test]
    fn primary_and_role_font_fallbacks_match_weasel_read_order() {
        for (font, primary, role) in [(0.0, 12.0, 0.0), (-18.0, 12.0, 18.0), (24.0, 24.0, 24.0)] {
            let mut settings = BackendSettings::default();
            settings.style.font_point = font;
            let style = settings.resolve().unwrap();
            assert_eq!(style.font_size, primary * 96.0 / 72.0);
            assert_eq!(
                (style.label_font_size, style.comment_font_size),
                (role * 96.0 / 72.0, role * 96.0 / 72.0)
            );
            settings.style.label_font_point = Some(-9.0);
            settings.style.comment_font_point = Some(0.0);
            let style = settings.resolve().unwrap();
            assert_eq!(
                (style.label_font_size, style.comment_font_size),
                (12.0, 0.0)
            );
        }
        for key in ["font_point", "label_font_point", "comment_font_point"] {
            for value in ["nan", "inf", "-inf"] {
                let settings: BackendSettings =
                    toml::from_str(&format!("[style]\n{key}={value}")).unwrap();
                assert!(settings.resolve().unwrap_err().contains(key));
            }
        }
    }

    #[test]
    fn six_layouts_use_original_spacing_branches_and_disabled_fullscreen_axis() {
        for (kind, expected) in [
            ("vertical", (18.0, 18.0, 2.0, 400.0, 200.0)),
            ("horizontal", (18.0, 4.0, 2.0, 400.0, 200.0)),
            ("vertical_text", (4.0, 18.0, 9.0, 400.0, 200.0)),
            ("vertical+fullscreen", (18.0, 18.0, 2.0, 0.0, 200.0)),
            ("horizontal+fullscreen", (18.0, 4.0, 2.0, 0.0, 200.0)),
            ("vertical_text+fullscreen", (18.0, 4.0, 2.0, 400.0, 0.0)),
        ] {
            let settings: BackendSettings = toml::from_str(&format!(
                "[style]\nvertical_text_with_wrap=true\n[style.layout]\ntype='{kind}'\nspacing=-1\ncandidate_spacing=-1\nhilite_spacing=-1\nhilite_padding_x=-2\nhilite_padding_y=-9\nmax_width=-400\nmax_height=-200"
            )).unwrap();
            let l = settings.resolve().unwrap().layout_settings;
            assert_eq!(
                (
                    l.spacing,
                    l.candidate_spacing,
                    l.hilite_spacing,
                    l.max_width,
                    l.max_height
                ),
                expected,
                "{kind}"
            );
        }
        for orientation in ["vertical_text=true", "text_orientation='vertical'"] {
            let settings: BackendSettings = toml::from_str(&format!(
                "[style]\nfullscreen=true\n{orientation}\n[style.layout]\ntype='horizontal'\nmin_height=200\nmax_height=-10"
            )).unwrap();
            let style = settings.resolve().unwrap();
            assert_eq!(style.layout, CompositionLayout::VerticalTextFullscreen);
            assert_eq!(style.layout_settings.max_height, 0.0);
        }
        for invalid in [
            "type='vertical'\nmin_width=-200\nmax_width=-100",
            "type='horizontal+fullscreen'\nmax_width=nan",
            "type='vertical_text+fullscreen'\nmax_height=-9000",
            "spacing=-257",
            "hilite_padding=-inf",
            "corner_radius=nan",
        ] {
            let settings: BackendSettings =
                toml::from_str(&format!("[style.layout]\n{invalid}")).unwrap();
            assert!(settings.resolve().is_err(), "{invalid}");
        }
    }

    #[test]
    fn font_aliases_resolve_all_roles_without_changing_ranges_or_modifiers() {
        let settings: BackendSettings = toml::from_str(
            r#"
            font_files = ["fonts/body.ttf", "fonts/collection.ttc"]
            [font_aliases]
            body = "正文"
            "正文" = "Microsoft YaHei"
            note = "Segoe UI"
            [style]
            font_face = "BODY:30:39:bold:italic:condensed, Segoe UI Emoji"
            label_font_face = ""
            comment_font_face = "Note:medium"
        "#,
        )
        .unwrap();
        let style = settings.resolve().unwrap();
        assert_eq!(
            style.font_files,
            vec![
                PathBuf::from("fonts/body.ttf"),
                PathBuf::from("fonts/collection.ttc")
            ]
        );
        assert_eq!(style.font_faces[0].family, "Microsoft YaHei");
        assert_eq!(
            (style.font_faces[0].first, style.font_faces[0].last),
            (0x30, 0x39)
        );
        assert_eq!(style.font_faces[0].weight, Some(700));
        assert_eq!(style.font_faces[0].slant, Some(FontSlant::Italic));
        assert_eq!(style.font_faces[0].stretch, Some(3));
        assert_eq!(style.label_font_faces, style.font_faces);
        assert_eq!(style.comment_font_faces[0].family, "Segoe UI");
        assert_eq!(style.comment_font_faces[0].weight, Some(500));
        let roundtrip: BackendSettings =
            toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(style, roundtrip.resolve().unwrap());
        for invalid in [
            "[font_aliases]\na='b'\nb='a'",
            "[font_aliases]\na='a'",
            "[font_aliases]\na='Arial'\nA='Segoe UI'",
            "[font_aliases]\na='Arial, Segoe UI'",
            "[font_aliases]\na='Arial:bold'",
            "[font_aliases]\n' '='Arial'",
            "[font_aliases]\na=' '",
            "font_files=['']",
        ] {
            assert!(
                toml::from_str::<BackendSettings>(invalid)
                    .unwrap()
                    .resolve()
                    .is_err(),
                "{invalid}"
            );
        }
        assert!(toml::from_str::<BackendSettings>("font_files='font.ttf'").is_err());
        assert!(toml::from_str::<BackendSettings>("[font_aliases]\na=3").is_err());
    }

    #[test]
    fn click_capture_requires_explicit_boolean_opt_in() {
        assert!(
            !BackendSettings::default()
                .resolve()
                .unwrap()
                .click_to_capture
        );
        let parsed: BackendSettings = toml::from_str("[style]\nclick_to_capture=true").unwrap();
        assert!(parsed.resolve().unwrap().click_to_capture);
        let roundtrip: BackendSettings =
            toml::from_str(&toml::to_string(&parsed).unwrap()).unwrap();
        assert_eq!(parsed.resolve().unwrap(), roundtrip.resolve().unwrap());
        assert!(toml::from_str::<BackendSettings>("[style]\nclick_to_capture='true'").is_err());
    }

    #[test]
    fn vertical_role_direction_is_independent_of_vertical_text_direction() {
        assert!(
            !BackendSettings::default()
                .resolve()
                .unwrap()
                .vertical_right_to_left
        );
        let parsed: BackendSettings = toml::from_str(
            "[style]\nvertical_right_to_left=true\nvertical_text_left_to_right=true",
        )
        .unwrap();
        let style = parsed.resolve().unwrap();
        assert!(style.vertical_right_to_left && style.vertical_text_left_to_right);
        let roundtrip: BackendSettings =
            toml::from_str(&toml::to_string(&parsed).unwrap()).unwrap();
        assert_eq!(parsed.resolve().unwrap(), roundtrip.resolve().unwrap());
        assert!(toml::from_str::<BackendSettings>("[style]\nvertical_right_to_left=1").is_err());
    }

    #[test]
    fn auto_reverse_is_an_explicit_boolean_and_defaults_off() {
        assert!(
            !BackendSettings::default()
                .resolve()
                .unwrap()
                .vertical_auto_reverse
        );
        let parsed: BackendSettings =
            toml::from_str("[style]\nvertical_auto_reverse=true").unwrap();
        assert!(parsed.resolve().unwrap().vertical_auto_reverse);
        assert!(toml::from_str::<BackendSettings>("[style]\nvertical_auto_reverse='yes'").is_err());
    }

    #[test]
    fn orientation_alias_and_preview_modes_validate_and_respect_explicit_layout() {
        let alias: BackendSettings = toml::from_str(
            "[style]\ntext_orientation='vertical'\npreedit_type='preview_all'\nfullscreen=true",
        )
        .unwrap();
        assert_eq!(
            alias.resolve().unwrap().layout,
            CompositionLayout::VerticalTextFullscreen
        );
        assert_eq!(
            alias.resolve().unwrap().preedit_type,
            PreeditType::PreviewAll
        );
        let explicit: BackendSettings = toml::from_str(
            "[style]\ntext_orientation='vertical'\n[style.layout]\ntype='horizontal'",
        )
        .unwrap();
        assert_eq!(
            explicit.resolve().unwrap().layout,
            CompositionLayout::Horizontal
        );
        for text in [
            "[style]\ntext_orientation='diagonal'",
            "[style]\npreedit_type='inline'",
            "[style]\npreedit_type=true",
        ] {
            assert!(toml::from_str::<BackendSettings>(text).is_err());
        }
    }

    #[test]
    fn hover_modes_only_accept_migrated_behaviors() {
        assert_eq!(
            BackendSettings::default().resolve().unwrap().hover_type,
            HoverType::None
        );
        let settings: BackendSettings = toml::from_str("[style]\nhover_type='hilite'").unwrap();
        assert_eq!(settings.resolve().unwrap().hover_type, HoverType::Hilite);
        let roundtrip: BackendSettings =
            toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(settings.resolve().unwrap(), roundtrip.resolve().unwrap());
        let semi: BackendSettings = toml::from_str("[style]\nhover_type='semi_hilite'").unwrap();
        assert_eq!(semi.resolve().unwrap().hover_type, HoverType::SemiHilite);
        for mode in ["semi_light", "unknown"] {
            assert!(
                toml::from_str::<BackendSettings>(&format!("[style]\nhover_type='{mode}'"))
                    .is_err()
            );
        }
    }

    #[test]
    fn page_indicator_colors_default_to_transparent_and_follow_theme_format() {
        use super::super::Color;
        let defaults = BackendSettings::default().resolve().unwrap();
        assert!(defaults.colors.previous_page.is_transparent());
        assert!(defaults.colors.next_page.is_transparent());
        let settings: BackendSettings = toml::from_str(
            r#"
            [style]
            color_scheme='day'
            color_scheme_dark='night'
            [preset_color_schemes.day]
            color_format='rgba'
            prevpage_color='0x12345678'
            nextpage_color='0xabcdef90'
            [preset_color_schemes.night]
            prevpage_color='0x00000000'
            nextpage_color=0x123456
        "#,
        )
        .unwrap();
        let style = settings.resolve().unwrap();
        assert_eq!(style.colors.previous_page, Color(0x12, 0x34, 0x56, 0x78));
        assert_eq!(style.colors.next_page, Color(0xab, 0xcd, 0xef, 0x90));
        let dark = style.dark_colors.unwrap();
        assert!(dark.previous_page.is_transparent());
        assert_eq!(dark.next_page, Color(0x56, 0x34, 0x12, 255));
        let roundtrip: BackendSettings =
            toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(roundtrip.resolve().unwrap(), settings.resolve().unwrap());
        assert!(
            toml::from_str::<BackendSettings>("[preset_color_schemes.test]\nnextpage_color='bad'")
                .is_err()
        );
    }

    #[test]
    fn mark_and_scroll_settings_keep_legacy_defaults_and_color_formats() {
        let defaults = BackendSettings::default().resolve().unwrap();
        assert!(defaults.mark_text.is_empty());
        assert!(!defaults.paging_on_scroll);
        assert!(defaults.colors.highlighted_mark.is_transparent());
        let settings: BackendSettings = toml::from_str(
            r#"
            [style]
            mark_text='◆😀'
            paging_on_scroll=true
            color_scheme='day'
            color_scheme_dark='night'
            [preset_color_schemes.day]
            color_format='rgba'
            hilited_mark_color='0x12345678'
            [preset_color_schemes.night]
            hilited_mark_color='0x00000000'
        "#,
        )
        .unwrap();
        let style = settings.resolve().unwrap();
        assert_eq!(style.mark_text, "◆😀");
        assert!(style.paging_on_scroll);
        assert_eq!(
            style.colors.highlighted_mark,
            super::super::Color(0x12, 0x34, 0x56, 0x78)
        );
        assert!(style.dark_colors.unwrap().highlighted_mark.is_transparent());
        assert!(toml::from_str::<BackendSettings>("[style]\npaging_on_scroll='yes'").is_err());
        assert!(toml::from_str::<BackendSettings>("[style]\nmark_text=123").is_err());
        let roundtrip: BackendSettings =
            toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(roundtrip.resolve().unwrap(), settings.resolve().unwrap());
    }

    #[test]
    fn shadow_settings_keep_signed_offsets_and_theme_alpha() {
        let settings: BackendSettings = toml::from_str(
            r#"
            [style]
            color_scheme='test'
            [style.layout]
            shadow_radius=-6
            shadow_offset_x=-4
            shadow_offset_y=8
            [preset_color_schemes.test]
            shadow_color='0x40000000'
            hilited_shadow_color='0x20000000'
            candidate_shadow_color='0x00000000'
            hilited_candidate_shadow_color='0x60000000'
        "#,
        )
        .unwrap();
        let style = settings.resolve().unwrap();
        assert_eq!(style.layout_settings.shadow_radius, 6.0);
        assert_eq!(style.layout_settings.shadow_offset_x, -4.0);
        assert_eq!(style.layout_settings.shadow_offset_y, 8.0);
        assert_eq!(style.colors.shadow.3, 64);
        assert_eq!(style.colors.selected_shadow.3, 32);
        assert!(style.colors.candidate_shadow.is_transparent());
        assert_eq!(style.colors.highlighted_shadow.3, 96);
        for invalid in [
            "shadow_radius=257",
            "shadow_offset_x=-257",
            "shadow_offset_y=nan",
        ] {
            let settings: BackendSettings =
                toml::from_str(&format!("[style.layout]\n{invalid}")).unwrap();
            assert!(settings.resolve().is_err());
        }
    }

    #[test]
    fn legacy_line_percentages_accept_signed_integers_and_default_to_zero() {
        let parse = |fields: &str| {
            toml::from_str::<BackendSettings>(&format!("[style.layout]\n{fields}"))
                .map_err(|e| e.to_string())?
                .resolve()
                .map(|s| s.layout_settings)
        };
        let defaults = parse("").unwrap();
        assert_eq!((defaults.linespacing, defaults.baseline), (0, 0));
        let configured = parse("linespacing=-125\nbaseline=-96").unwrap();
        assert_eq!((configured.linespacing, configured.baseline), (125, 96));
        for invalid in ["linespacing=1001", "baseline=-2147483648", "baseline=0.96"] {
            assert!(parse(invalid).is_err());
        }
    }

    #[test]
    fn preedit_selection_colors_are_independent_and_inherit_base_colors() {
        let config: BackendSettings = toml::from_str("[style]\ncolor_scheme='test'\n[preset_color_schemes.test]\ntext_color=0x112233\nback_color=0x445566").unwrap();
        let colors = config.resolve().unwrap().colors;
        assert_eq!(colors.selected_text, colors.text);
        assert_eq!(colors.selected_text_background, colors.background);
        let config: BackendSettings = toml::from_str("[style]\ncolor_scheme='test'\n[preset_color_schemes.test]\nhilited_text_color=0xabcdef\nhilited_back_color=0x123456").unwrap();
        let colors = config.resolve().unwrap().colors;
        assert_eq!(
            colors.selected_text,
            super::super::Color(0xef, 0xcd, 0xab, 255)
        );
        assert_eq!(
            colors.selected_text_background,
            super::super::Color(0x56, 0x34, 0x12, 255)
        );
        assert_eq!(colors.highlight, colors.selected_text_background);
    }

    #[test]
    fn dark_scheme_is_resolved_separately_from_the_light_scheme() {
        let settings: BackendSettings = toml::from_str(
            r#"
            [style]
            color_scheme = "light"
            color_scheme_dark = "dark"
            [preset_color_schemes.light]
            back_color = 0xffffff
            [preset_color_schemes.dark]
            back_color = 0x000000
        "#,
        )
        .unwrap();
        let style = settings.resolve().unwrap();
        assert_eq!(
            style.colors.background,
            super::super::Color(255, 255, 255, 255)
        );
        assert_eq!(
            style.dark_colors.unwrap().background,
            super::super::Color(0, 0, 0, 255)
        );
    }
    #[test]
    fn role_fonts_inherit_full_chain_and_accept_zero_only_for_secondary_roles() {
        let parsed: BackendSettings = toml::from_str(
            r#"
            [style]
            font_face = "Arial: BOLD :italic:conDensed:0X30:0039, Microsoft YaHei::9fff"
            label_font_face = ""
            comment_font_face = "  "
            label_font_point = 0
            comment_font_point = 0
            antialias_mode = "cleartype"
        "#,
        )
        .unwrap();
        let style = parsed.resolve().unwrap();
        assert_eq!(style.font_faces, style.label_font_faces);
        assert_eq!(style.font_faces, style.comment_font_faces);
        assert_eq!(style.antialias_mode, AntialiasMode::ClearType);
        assert_eq!((style.label_font_size, style.comment_font_size), (0.0, 0.0));
        let f = &style.font_faces[0];
        assert_eq!((f.first, f.last), (0x30, 0x39));
        assert_eq!(
            (f.weight, f.slant, f.stretch),
            (Some(700), Some(FontSlant::Italic), Some(3))
        );
        assert_eq!(
            (style.font_faces[1].first, style.font_faces[1].last),
            (0, 0x9fff)
        );
        for invalid in [
            "label_font_point=-257",
            "comment_font_point=0.5",
            "font_point=nan",
            "font_face='Arial:boldd'",
            "label_format='%d'",
            "comment_font_face='Arial:0:9:0'",
        ] {
            let settings: BackendSettings = toml::from_str(&format!("[style]\n{invalid}")).unwrap();
            assert!(settings.resolve().is_err(), "{invalid}");
        }
        assert!(toml::from_str::<BackendSettings>("[style]\nantialias_mode='smooth'").is_err());
    }

    #[test]
    fn legacy_font_modifier_aliases_keep_codepoint_slots_distinct() {
        for (name, weight) in [
            ("thin", 100),
            ("extra_light", 200),
            ("ultra_light", 200),
            ("light", 300),
            ("semi_light", 350),
            ("medium", 500),
            ("demi_bold", 600),
            ("semi_bold", 600),
            ("bold", 700),
            ("extra_bold", 800),
            ("ultra_bold", 800),
            ("black", 900),
            ("heavy", 900),
            ("extra_black", 950),
            ("ultra_black", 950),
        ] {
            let faces = parse_font_faces(&format!("Arial:30:{name}:39")).unwrap();
            assert_eq!(faces[0].weight, Some(weight));
            assert_eq!((faces[0].first, faces[0].last), (0x30, 0x39));
        }
        for (name, stretch) in [
            ("ultra_condensed", 1),
            ("extra_condensed", 2),
            ("condensed", 3),
            ("semi_condensed", 4),
            ("undefined", 5),
            ("normal_stretch", 5),
            ("medium_stretch", 5),
            ("semi_expanded", 6),
            ("expanded", 7),
            ("extra_expanded", 8),
            ("ultra_expanded", 9),
        ] {
            let faces = parse_font_faces(&format!("Arial:italic:{name}")).unwrap();
            assert_eq!(faces[0].stretch, Some(stretch));
            assert_eq!(faces[0].slant, Some(FontSlant::Italic));
        }
    }

    #[test]
    fn font_ranges_and_invalid_settings() {
        let fonts = parse_font_faces("Segoe UI, SimSun:4e00:9fff, Segoe UI Emoji:1f300:").unwrap();
        assert_eq!(fonts[1].first, 0x4e00);
        assert_eq!(fonts[2].last, 0x10ffff);
        for bad in ["", "abc:gg", "abc:ffff:ff", "abc:0:110000"] {
            assert!(parse_font_faces(bad).is_err());
        }
        let mut config = BackendSettings::default();
        config.style.font_point = f32::NAN;
        assert!(config.resolve().is_err());
    }

    #[test]
    fn ascii_tip_modes_are_ui_settings_and_reject_typoes() {
        for (name, mode) in [
            ("icon_text", AsciiTipMode::IconText),
            ("icon", AsciiTipMode::Icon),
            ("text", AsciiTipMode::Text),
        ] {
            let settings: BackendSettings = toml::from_str(&format!(
                "[style]\nascii_tip_mode='{name}'\nascii_tip_follow_cursor=true"
            ))
            .unwrap();
            let style = settings.resolve().unwrap();
            assert_eq!(style.ascii_tip_mode, mode);
            assert!(style.ascii_tip_follow_cursor);
        }
        assert!(toml::from_str::<BackendSettings>("[style]\nascii_tip_mode='unknown'").is_err());
    }

    #[test]
    fn vertical_wrap_reserves_padding_on_both_axes() {
        let mut settings = BackendSettings::default();
        let defaults = settings.resolve().unwrap();
        assert!(!defaults.vertical_text_with_wrap);
        assert_eq!(defaults.candidate_abbreviate_length, 0);
        settings = toml::from_str(
            "[style]\nvertical_text = true\nvertical_text_with_wrap = true\ncandidate_abbreviate_length = -6\n\
             [style.layout]\ncandidate_spacing = 1\nhilite_padding_x = 2\nhilite_padding_y = 9",
        ).unwrap();
        let style = settings.resolve().unwrap();
        assert!(style.vertical_text_with_wrap);
        assert_eq!(style.candidate_abbreviate_length, 6);
        assert_eq!(style.candidate_spacing, 18.0);
        assert_eq!(style.layout_settings.candidate_spacing, 18.0);
        settings.style.layout.kind = Some("horizontal".into());
        assert_eq!(settings.resolve().unwrap().candidate_spacing, 4.0);
        settings.style.layout.kind = None;
        settings.style.vertical_text_with_wrap = false;
        assert_eq!(settings.resolve().unwrap().candidate_spacing, 4.0);
    }

    #[test]
    fn negative_margins_preserve_sign_and_clamp_magnitude_without_relaxing_other_ranges() {
        for (x, y, expected) in [
            (-1.0, 2.0, (-6.0, 4.0)),
            (1.0, -2.0, (6.0, -4.0)),
            (-20.0, -30.0, (-20.0, -30.0)),
            (-256.0, 256.0, (-256.0, 256.0)),
            (-0.0, 0.0, (6.0, 4.0)),
        ] {
            let settings: BackendSettings = toml::from_str(&format!(
                "[style.layout]\nmargin_x={x}\nmargin_y={y}\nhilite_padding_x=6\nhilite_padding_y=4"
            ))
            .unwrap();
            let style = settings.resolve().unwrap();
            assert_eq!(
                (
                    style.layout_settings.margin_x,
                    style.layout_settings.margin_y
                ),
                expected
            );
            let roundtrip: BackendSettings =
                toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
            assert_eq!(roundtrip.resolve().unwrap(), style);
        }
        for field in ["margin_x", "margin_y"] {
            for value in ["-257", "257", "nan", "inf", "-inf"] {
                let settings: BackendSettings =
                    toml::from_str(&format!("[style.layout]\n{field}={value}")).unwrap();
                let error = settings.resolve().unwrap_err();
                assert!(error.contains(field), "{error}");
            }
        }
        for field in [
            "spacing",
            "candidate_spacing",
            "hilite_padding_x",
            "border_width",
        ] {
            let settings: BackendSettings =
                toml::from_str(&format!("[style.layout]\n{field}=-257")).unwrap();
            assert!(settings.resolve().is_err(), "{field}");
        }
    }

    #[test]
    fn legacy_spacing_and_margin_clamps_follow_layout_orientation() {
        let resolve = |kind: &str, spacing: f32, candidate: f32, hilite: f32| {
            let text = format!(
                "[style.layout]\ntype='{kind}'\nspacing={spacing}\ncandidate_spacing={candidate}\nhilite_spacing={hilite}\nhilite_padding_x=6\nhilite_padding_y=4\nmargin_x=1\nmargin_y=2"
            );
            let config: BackendSettings = toml::from_str(&text).unwrap();
            config.resolve().unwrap()
        };
        let horizontal = resolve("horizontal", 1.0, 1.0, 1.0);
        let l = horizontal.layout_settings;
        assert_eq!(l.spacing, 8.0);
        assert_eq!(
            (l.candidate_spacing, horizontal.candidate_spacing),
            (12.0, 12.0)
        );
        assert_eq!(l.hilite_spacing, 6.0);
        assert_eq!((l.margin_x, l.margin_y), (6.0, 4.0));

        let vertical = resolve("vertical", 1.0, 1.0, 1.0);
        let l = vertical.layout_settings;
        assert_eq!((l.spacing, l.candidate_spacing), (8.0, 8.0));
        assert_eq!(l.hilite_spacing, 6.0);

        let vertical_text = resolve("vertical_text", 1.0, 1.0, 1.0);
        let l = vertical_text.layout_settings;
        assert_eq!((l.spacing, l.candidate_spacing), (12.0, 12.0));
        assert_eq!(l.hilite_spacing, 4.0);
        assert_eq!((l.margin_x, l.margin_y), (6.0, 4.0));

        let explicit = resolve("vertical_text", 30.0, 40.0, 9.0);
        let l = explicit.layout_settings;
        assert_eq!((l.spacing, l.candidate_spacing), (30.0, 40.0));
        assert_eq!(l.hilite_spacing, 9.0);
    }

    #[test]
    fn continuous_corner_style_is_a_layout_option() {
        let settings: BackendSettings =
            toml::from_str("[style.layout]\ncorner_style='continuous'\ncorner_radius=18").unwrap();
        let style = settings.resolve().unwrap();
        assert_eq!(style.corner_style, CornerStyle::Continuous);
        assert_eq!(style.layout_settings.corner_radius, 18.0);
        for value in ["bezier", "macos", "continuous_radius"] {
            assert!(
                toml::from_str::<BackendSettings>(&format!(
                    "[style.layout]\ncorner_style='{value}'"
                ))
                .is_err(),
                "{value}"
            );
        }
    }

    #[test]
    fn explicit_axes_and_corners_override_legacy_shorthands() {
        let config: BackendSettings = toml::from_str(
            r#"
[style]
label_format = ""
[style.layout]
hilite_padding = 8
hilite_padding_x = 2
round_corner = 10
corner_radius = 6
border = 3
border_width = 1
"#,
        )
        .unwrap();
        let style = config.resolve().unwrap();
        let l = style.layout_settings;
        assert_eq!((l.hilite_padding_x, l.hilite_padding_y), (2.0, 8.0));
        assert_eq!((l.corner_radius, l.hilited_corner_radius), (6.0, 10.0));
        assert_eq!(l.border_width, 3.0);
        assert_eq!(style.label_format.as_str(), "");
        let config: BackendSettings =
            toml::from_str("[style.layout]\nround_corner=7\nhilited_corner_radius=2").unwrap();
        let l = config.resolve().unwrap().layout_settings;
        assert_eq!((l.corner_radius, l.hilited_corner_radius), (7.0, 2.0));
    }
}
