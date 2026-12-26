//! `_RimeGetColor` and `_UpdateUIStyleColor` for the legacy TOML backend.
use super::{Color, Palette};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorFormat {
    #[default]
    Abgr,
    Argb,
    Rgba,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawColor {
    Integer(u32),
    Hex(String),
}

/// TOML integer parsing discards leading zeroes. Keep explicit alpha separately
/// until the enclosing scheme's channel order is known.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "RawColor")]
pub struct ColorValue {
    value: u32,
    alpha: bool,
}

impl Serialize for ColorValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.alpha {
            serializer.serialize_str(&format!("0x{:08x}", self.value))
        } else {
            serializer.serialize_u32(self.value)
        }
    }
}

impl TryFrom<RawColor> for ColorValue {
    type Error = &'static str;

    fn try_from(raw: RawColor) -> Result<Self, Self::Error> {
        match raw {
            RawColor::Integer(value) => Ok(Self {
                value,
                alpha: value > 0xffffff,
            }),
            RawColor::Hex(s) => {
                const INVALID: &str =
                    "expected #, 0x or 0X followed by 3, 4, 6 or 8 hexadecimal digits";
                let digits = s
                    .strip_prefix('#')
                    .or_else(|| s.strip_prefix("0x"))
                    .or_else(|| s.strip_prefix("0X"))
                    .ok_or(INVALID)?;
                if !matches!(digits.len(), 3 | 4 | 6 | 8) {
                    return Err(INVALID);
                }
                let short = digits.len() <= 4;
                let mut value = 0;
                for ch in digits.chars() {
                    let digit = ch.to_digit(16).ok_or(INVALID)?;
                    value = if short {
                        (value << 8) | (digit * 17)
                    } else {
                        (value << 4) | digit
                    };
                }
                Ok(Self {
                    value,
                    alpha: matches!(digits.len(), 4 | 8),
                })
            }
        }
    }
}

impl ColorValue {
    pub(crate) const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self {
            value: ((red as u32) << 16) | ((green as u32) << 8) | blue as u32,
            alpha: false,
        }
    }

    pub(crate) fn decode(self, format: ColorFormat) -> Color {
        let [a, b, c, d] = self.value.to_be_bytes();
        match (format, self.alpha) {
            (ColorFormat::Abgr, _) => Color(d, c, b, if self.alpha { a } else { 255 }),
            (ColorFormat::Rgba, true) => Color(a, b, c, d),
            _ => Color(b, c, d, if self.alpha { a } else { 255 }),
        }
    }
}

// Match blend_colors' straight-alpha source-over and truncation to BYTE.
fn blend(Color(fr, fg, fb, fa): Color, Color(br, bg, bb, ba): Color) -> Color {
    let f = fa as f32 / 255.0;
    let b = ba as f32 / 255.0;
    let alpha = f + (1.0 - f) * b;
    if alpha == 0.0 {
        return Color::TRANSPARENT;
    }
    let channel = |x: u8, y: u8| ((x as f32 * f + y as f32 * b * (1.0 - f)) / alpha) as u8;
    Color(
        channel(fr, br),
        channel(fg, bg),
        channel(fb, bb),
        (alpha * 255.0) as u8,
    )
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorScheme {
    pub name: Option<String>,
    pub author: Option<String>,
    pub color_format: ColorFormat,
    pub text_color: Option<ColorValue>,
    pub hilited_text_color: Option<ColorValue>,
    pub hilited_back_color: Option<ColorValue>,
    pub back_color: Option<ColorValue>,
    pub border_color: Option<ColorValue>,
    pub candidate_text_color: Option<ColorValue>,
    pub candidate_back_color: Option<ColorValue>,
    pub candidate_border_color: Option<ColorValue>,
    pub label_color: Option<ColorValue>,
    pub comment_text_color: Option<ColorValue>,
    pub hilited_candidate_text_color: Option<ColorValue>,
    pub hilited_label_color: Option<ColorValue>,
    pub hilited_comment_text_color: Option<ColorValue>,
    pub hilited_candidate_back_color: Option<ColorValue>,
    pub hilited_candidate_border_color: Option<ColorValue>,
    pub shadow_color: Option<ColorValue>,
    pub hilited_shadow_color: Option<ColorValue>,
    pub candidate_shadow_color: Option<ColorValue>,
    pub hilited_candidate_shadow_color: Option<ColorValue>,
    pub hilited_mark_color: Option<ColorValue>,
    pub prevpage_color: Option<ColorValue>,
    pub nextpage_color: Option<ColorValue>,
}

impl ColorScheme {
    pub(super) fn palette(&self) -> Palette {
        let decode = |v: ColorValue| v.decode(self.color_format);
        let background = self
            .back_color
            .map(decode)
            .unwrap_or(Color(255, 255, 255, 255));
        let text = self.text_color.map(decode).unwrap_or(Color(0, 0, 0, 255));
        let selected_text = self.hilited_text_color.map(decode).unwrap_or(text);
        let selected_text_background = self.hilited_back_color.map(decode).unwrap_or(background);
        let candidate = self.candidate_text_color.map(decode).unwrap_or(text);
        let candidate_background = self
            .candidate_back_color
            .map(decode)
            .unwrap_or(Color::TRANSPARENT);
        let highlighted = self
            .hilited_candidate_text_color
            .map(decode)
            .unwrap_or(selected_text);
        let highlight = self
            .hilited_candidate_back_color
            .map(decode)
            .unwrap_or(selected_text_background);
        let label = self
            .label_color
            .map(decode)
            .unwrap_or_else(|| blend(candidate, candidate_background));
        let highlighted_label = self
            .hilited_label_color
            .map(decode)
            .unwrap_or_else(|| blend(highlighted, highlight));
        Palette {
            background,
            text,
            selected_text,
            selected_text_background,
            candidate,
            candidate_background,
            highlighted,
            highlight,
            label,
            highlighted_label,
            highlighted_mark: self
                .hilited_mark_color
                .map(decode)
                .unwrap_or(Color::TRANSPARENT),
            previous_page: self
                .prevpage_color
                .map(decode)
                .unwrap_or(Color::TRANSPARENT),
            next_page: self
                .nextpage_color
                .map(decode)
                .unwrap_or(Color::TRANSPARENT),
            border: self.border_color.map(decode).unwrap_or(text),
            candidate_border: self
                .candidate_border_color
                .map(decode)
                .unwrap_or(Color::TRANSPARENT),
            highlighted_border: self
                .hilited_candidate_border_color
                .map(decode)
                .unwrap_or(Color::TRANSPARENT),
            comment: self.comment_text_color.map(decode).unwrap_or(label),
            highlighted_comment: self
                .hilited_comment_text_color
                .map(decode)
                .unwrap_or(highlighted_label),
            shadow: self.shadow_color.map(decode).unwrap_or(Color::TRANSPARENT),
            selected_shadow: self
                .hilited_shadow_color
                .map(decode)
                .unwrap_or(Color::TRANSPARENT),
            candidate_shadow: self
                .candidate_shadow_color
                .map(decode)
                .unwrap_or(Color::TRANSPARENT),
            highlighted_shadow: self
                .hilited_candidate_shadow_color
                .map(decode)
                .unwrap_or(Color::TRANSPARENT),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> ColorScheme {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn accepts_legacy_channel_orders_and_explicit_transparency() {
        let scheme: ColorScheme = parse(
            r##"
            color_format = "argb"
            text_color = "#112233"
            back_color = "#00000000"
            hilited_text_color = "#abcd"
        "##,
        );
        let palette = scheme.palette();
        assert_eq!(palette.text, Color(0x11, 0x22, 0x33, 255));
        assert_eq!(palette.background, Color::TRANSPARENT);
        assert_eq!(palette.selected_text, Color(0xbb, 0xcc, 0xdd, 0xaa));

        let scheme: ColorScheme = parse(
            r##"
            color_format = "rgba"
            text_color = "0x11223344"
            back_color = "0x00000000"
        "##,
        );
        let palette = scheme.palette();
        assert_eq!(palette.text, Color(0x11, 0x22, 0x33, 0x44));
        assert_eq!(palette.background, Color::TRANSPARENT);
    }

    #[test]
    fn short_hex_expands_each_nibble_and_defaults_six_digit_alpha() {
        let scheme: ColorScheme = parse(
            r##"
            color_format = "abgr"
            text_color = "#abc"
            back_color = "#abcd"
        "##,
        );
        let palette = scheme.palette();
        assert_eq!(palette.text, Color(0xcc, 0xbb, 0xaa, 255));
        assert_eq!(palette.background, Color(0xdd, 0xcc, 0xbb, 0xaa));
        for value in ["#12", "#12345", "#123456789", "123456", "#ggg"] {
            assert!(toml::from_str::<ColorScheme>(&format!("text_color='{value}'")).is_err());
        }
    }

    #[test]
    fn translucent_labels_use_source_over_and_transparent_blend_is_defined() {
        let scheme = parse(
            r#"
            color_format='rgba'
            candidate_text_color='0xff000080'
            candidate_back_color='0x0000ffff'
            hilited_candidate_text_color='0xffffff00'
            hilited_candidate_back_color='0x00000000'
        "#,
        );
        let p = scheme.palette();
        assert_eq!(p.label, Color(128, 0, 126, 255));
        assert_eq!(p.comment, p.label);
        assert_eq!(p.highlighted_label, Color::TRANSPARENT);
        assert_eq!(p.highlighted_comment, Color::TRANSPARENT);
        let encoded = toml::to_string(&scheme).unwrap();
        assert_eq!(parse(&encoded).palette(), p);
    }

    #[test]
    fn candidate_and_comment_colors_follow_legacy_fallbacks() {
        let scheme: ColorScheme = parse(
            r#"
            text_color = 0x112233
            candidate_back_color = 0x800000
            hilited_candidate_text_color = 0xaabbcc
            hilited_candidate_back_color = 0x010203
        "#,
        );
        let palette = scheme.palette();
        assert_eq!(palette.candidate, palette.text);
        assert_eq!(palette.label, palette.candidate);
        assert_eq!(palette.comment, palette.label);
        assert_eq!(palette.highlighted_label, palette.highlighted);
        assert_eq!(palette.highlighted_comment, palette.highlighted_label);
    }
}
