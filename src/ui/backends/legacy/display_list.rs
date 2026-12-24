//! Display commands used only by the DirectComposition implementation.

use super::settings::{AntialiasMode, CornerStyle, FontFace};
use crate::protocol::model::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

impl Color {
    pub const TRANSPARENT: Self = Self(0, 0, 0, 0);

    pub fn is_transparent(self) -> bool {
        self.3 == 0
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
    pub(super) fn automatic_box(size: f32, vertical: bool) -> (f32, f32) {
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
    pub(super) fn uniform(self, size: f32, line_count: u32) -> Option<(f32, f32)> {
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

/// The renderer owns L. Keeping it with the measured run makes the final
/// frame its cache; unused wrap and fullscreen trials drop their layouts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextMetrics<L = ()> {
    pub extent: (f32, f32),
    pub baseline: f32,
    pub line_count: u32,
    pub overhang: Insets,
    pub layout: L,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DrawCommand<L = ()> {
    Clear(Color),
    StatusIcon {
        icon: StatusIcon,
        rect: Rect,
    },
    FillRoundedRect {
        rect: Rect,
        radius: f32,
        color: Color,
    },
    StrokeRoundedRect {
        rect: Rect,
        radius: f32,
        width: f32,
        color: Color,
    },
    Shadow {
        rect: Rect,
        radius: f32,
        blur: f32,
        offset: (f32, f32),
        color: Color,
    },
    Text {
        origin: (f32, f32),
        value: String,
        size: f32,
        faces: Vec<FontFace>,
        metrics: TextMetrics<L>,
        flow: TextFlow,
        color: Color,
        /// Run-local UTF-16 position and color; painted after the glyphs.
        caret: Option<(u32, Color)>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame<L = ()> {
    pub panel_position: crate::protocol::model::PanelPosition,
    pub antialias_mode: AntialiasMode,
    pub corner_style: CornerStyle,
    pub fullscreen: bool,
    /// UI-local placement decision shared with automatic row reversal.
    /// None allows standalone frames to use automatic placement.
    pub placement_above: Option<bool>,
    pub size: (f32, f32),
    pub commands: Vec<DrawCommand<L>>,
    /// Candidate hit boxes in frame-local coordinates, carrying Rime's
    /// zero-based current-page candidate index.
    pub candidate_hits: Vec<(usize, Rect)>,
    /// Enabled page buttons only; true means next page. Glyph-local bounds,
    /// never candidate indices or a backend style in the IPC model.
    pub page_hits: Vec<(bool, Rect)>,
}

impl<L> Default for Frame<L> {
    fn default() -> Self {
        Self {
            panel_position: Default::default(),
            antialias_mode: AntialiasMode::default(),
            corner_style: CornerStyle::default(),
            fullscreen: false,
            placement_above: None,
            size: (0.0, 0.0),
            commands: Vec::new(),
            candidate_hits: Vec::new(),
            page_hits: Vec::new(),
        }
    }
}
