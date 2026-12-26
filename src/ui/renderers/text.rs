//! Windows text-layout primitives shared by layout and native measurement.

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontFace {
    pub family: String,
    pub first: u32,
    pub last: u32,
    pub(crate) weight: Option<u16>,
    pub(crate) slant: Option<FontSlant>,
    pub(crate) stretch: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FontSlant {
    Normal,
    Italic,
    Oblique,
}

impl Default for FontFace {
    fn default() -> Self {
        Self {
            family: "Segoe UI".into(),
            first: 0,
            last: 0x10ffff,
            weight: None,
            slant: None,
            stretch: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusIcon {
    Chinese,
    Ascii,
    Full,
    Half,
    Reload,
}

/// Preserve the exact line limit used by DirectWrite during measurement.
/// The longest painted line can be shorter than that limit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TextWrap {
    #[default]
    None,
    Character(f32),
    WholeWord(f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LineSpacing {
    #[default]
    Natural,
    /// Stabilize single lines/columns. Wrapped or explicitly broken runs stay natural.
    Automatic,
    Explicit {
        height: f32,
        baseline: f32,
    },
}

impl LineSpacing {
    pub(crate) fn automatic_box(size: f32, vertical: bool) -> (f32, f32) {
        // Resolve in DIPs, retaining fractional baselines until drawing.
        if vertical {
            // Center on the rounded column width for both flow directions.
            let width = (size * 1.30).ceil();
            (width, width / 2.0)
        } else {
            ((size * 1.25).ceil(), size * 0.96)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextFlow {
    pub vertical: bool,
    pub left_to_right: bool,
    pub wrap: TextWrap,
    pub spacing: LineSpacing,
}

impl TextFlow {
    pub(crate) fn uniform(self, size: f32, line_count: u32) -> Option<(f32, f32)> {
        match self.spacing {
            LineSpacing::Automatic if line_count == 1 => {
                Some(LineSpacing::automatic_box(size, self.vertical))
            }
            LineSpacing::Explicit { height, baseline } => Some((height, baseline)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextMetrics {
    pub extent: (f32, f32),
    pub baseline: f32,
    pub line_count: u32,
    pub overhang: Insets,
}

pub fn parse_font_faces(value: &str) -> Result<Vec<FontFace>, String> {
    let mut result = Vec::new();
    for item in value.split(',') {
        let mut parts = item.split(':').map(str::trim);
        let family = parts.next().unwrap();
        if family.is_empty() || item.contains('\0') {
            return Err(format!("invalid font face: {item}"));
        }
        let mut face = FontFace {
            family: family.to_owned(),
            ..Default::default()
        };
        let mut bounds = [face.first, face.last];
        let mut range = bounds.iter_mut();
        for part in parts {
            // D2D::ParseFontFace uses DirectWrite/OpenType weight and width classes.
            let token = part.to_ascii_lowercase();
            match token.as_str() {
                "thin" => face.weight = Some(100),
                "extra_light" | "ultra_light" => face.weight = Some(200),
                "light" => face.weight = Some(300),
                "semi_light" => face.weight = Some(350),
                "medium" => face.weight = Some(500),
                "demi_bold" | "semi_bold" => face.weight = Some(600),
                "bold" => face.weight = Some(700),
                "extra_bold" | "ultra_bold" => face.weight = Some(800),
                "black" | "heavy" => face.weight = Some(900),
                "extra_black" | "ultra_black" => face.weight = Some(950),
                "normal" => face.slant = Some(FontSlant::Normal),
                "italic" => face.slant = Some(FontSlant::Italic),
                "oblique" => face.slant = Some(FontSlant::Oblique),
                "ultra_condensed" => face.stretch = Some(1),
                "extra_condensed" => face.stretch = Some(2),
                "condensed" => face.stretch = Some(3),
                "semi_condensed" => face.stretch = Some(4),
                "undefined" | "normal_stretch" | "medium_stretch" => face.stretch = Some(5),
                "semi_expanded" => face.stretch = Some(6),
                "expanded" => face.stretch = Some(7),
                "extra_expanded" => face.stretch = Some(8),
                "ultra_expanded" => face.stretch = Some(9),
                _ => {
                    let bound = range
                        .next()
                        .ok_or_else(|| format!("invalid font face: {item}"))?;
                    if !token.is_empty() {
                        *bound =
                            u32::from_str_radix(token.strip_prefix("0x").unwrap_or(&token), 16)
                                .map_err(|_| {
                                    format!("invalid font modifier or Unicode codepoint: {part}")
                                })?;
                    }
                }
            }
        }
        [face.first, face.last] = bounds;
        if face.first > face.last || face.last > 0x10ffff {
            return Err(format!("invalid Unicode font range: {item}"));
        }
        result.push(face);
    }
    Ok(result)
}
