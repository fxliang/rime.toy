//! Legacy-compatible color primitive; text primitives live in the shared
//! Windows renderer layer.

pub use crate::ui::renderers::text::{Insets, LineSpacing, TextFlow, TextMetrics, TextWrap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusIcon {
    Chinese,
    Ascii,
    Full,
    Half,
    Reload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

impl Color {
    pub const TRANSPARENT: Self = Self(0, 0, 0, 0);

    pub fn is_transparent(self) -> bool {
        self.3 == 0
    }
}
