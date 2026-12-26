//! Classic Intelligent ABC style backend, independent of legacy and win10.
//! Visual proportions and interaction reference weasel-rs's BSD-licensed abc theme.
mod windows;

use crate::protocol::model::{Rect, UiModel};
use crate::ui::backends::legacy::settings::{ColorFormat, ColorValue};
use serde::Deserialize;
use std::io;
pub use windows::AbcBackend;
pub(crate) use windows::AbcServices;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub font_face: String,
    pub font_point: f32,
    pub antialiasing: bool,
    pub show_comment: bool,
    /// Candidate highlight text color; uses legacy ColorValue syntax with
    /// standard RGBA channel order so `#RRGGBB` and `0xRRGGBB` stay intuitive.
    pub highlight_color: ColorValue,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_face: "SimSun".into(),
            font_point: 12.0,
            antialiasing: true,
            show_comment: true,
            highlight_color: ColorValue::rgb(0x00, 0x00, 0xff),
        }
    }
}

impl Settings {
    pub(crate) fn highlight_rgba(&self) -> (u8, u8, u8, u8) {
        let color = self.highlight_color.decode(ColorFormat::Rgba);
        (color.0, color.1, color.2, color.3)
    }

    pub fn validate(&self) -> io::Result<()> {
        if self.font_face.trim().is_empty()
            || self.font_face.contains('\0')
            || !self.font_point.is_finite()
            || !(6.0..=72.0).contains(&self.font_point)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "backends.abc: font_face must be nonempty without NUL; font_point must be 6..=72",
            ));
        }
        Ok(())
    }
}

/// Inset between the window border and content in DIPs.
pub const PAD: f32 = 4.0;
/// Gap between the input box and candidate window in DIPs.
pub const GAP: f32 = 8.0;
/// Smallest width for both arrow groups, the footer label and spacing.
pub const MIN_CANDIDATE_WIDTH: f32 = 104.0;
/// Smallest preedit input window width in DIPs.
pub const MIN_INPUT_WIDTH: f32 = 40.0;
/// Minimum candidate row height in DIPs.
pub const MIN_ROW_HEIGHT: f32 = 16.0;
/// Minimum preedit input window height in DIPs.
pub const MIN_INPUT_HEIGHT: f32 = 26.0;
/// Minimum square mode indicator size in DIPs.
pub const MIN_MODE_INDICATOR: f32 = 40.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Input,
    Candidates,
    ModeIndicator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Candidate(usize),
    Previous,
    Next,
    PreviousDecorative,
    NextDecorative,
}

#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub hit: Hit,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// Font-derived minimum metrics. The backend expands row, input and footer
/// heights using DirectWrite measurements before laying out visible text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub row: f32,
    pub input_height: f32,
    pub indicator_size: f32,
    pub label_height: f32,
    pub label_width: f32,
    pub controls_height: f32,
}

impl Metrics {
    pub fn from_font_point(point: f32) -> Self {
        let font_px = (point * 96.0 / 72.0).ceil().max(1.0);
        let label_px = (point * 0.75 * 96.0 / 72.0).ceil().max(1.0);
        let label_height = (label_px + 2.0).max(14.0);
        Self {
            row: font_px.max(MIN_ROW_HEIGHT),
            input_height: (font_px + 10.0).max(MIN_INPUT_HEIGHT),
            indicator_size: (font_px + 24.0).max(MIN_MODE_INDICATOR),
            label_height,
            label_width: (label_px * 2.0 + 8.0).max(32.0),
            controls_height: label_height + 10.0,
        }
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Self::from_font_point(12.0)
    }
}

#[derive(Default, Clone)]
pub struct Layout {
    pub cells: Vec<Cell>,
    pub width: f32,
    pub height: f32,
    pub label_rect: Rect,
}

impl Layout {
    pub fn input(width: f32, metrics: &Metrics) -> Self {
        Self {
            cells: Vec::new(),
            width,
            height: metrics.input_height,
            label_rect: Rect::default(),
        }
    }

    pub fn mode_indicator(metrics: &Metrics) -> Self {
        Self {
            cells: Vec::new(),
            width: metrics.indicator_size,
            height: metrics.indicator_size,
            label_rect: Rect::default(),
        }
    }

    /// Build the candidate layout from measured candidate text widths. The
    /// width follows the longest candidate (clamped to `max_width`) with a
    /// minimum that keeps both arrow groups and the footer label separate.
    pub fn candidates(text_widths: &[f32], max_width: f32, metrics: &Metrics) -> Self {
        let content = text_widths
            .iter()
            .copied()
            .filter(|width| width.is_finite() && *width > 0.0)
            .fold(0.0_f32, f32::max);
        // Each arrow group occupies 28 DIP plus a 4 DIP outer inset.
        // Reserve another 4 DIP between each group and the centered label.
        let minimum = MIN_CANDIDATE_WIDTH.max(2.0 * (32.0 + PAD) + metrics.label_width);
        let desired = (content + PAD + 15.0).max(minimum);
        let width = desired.min(max_width.max(minimum));
        let rows = text_widths.len().max(1);
        let text_bottom = metrics.row * rows as f32 + 1.0;
        let label_top = text_bottom + 6.0;
        let arrow_top = label_top + ((metrics.label_height - 14.0).max(0.0) / 2.0);
        let mut cells = Vec::new();
        for index in 0..text_widths.len() {
            cells.push(Cell {
                hit: Hit::Candidate(index),
                left: PAD,
                top: PAD + index as f32 * metrics.row,
                right: (width - PAD).max(PAD),
                bottom: PAD + (index + 1) as f32 * metrics.row,
            });
        }
        for (hit, left) in [
            (Hit::PreviousDecorative, PAD),
            (Hit::NextDecorative, 18.0),
            (Hit::Previous, width - 32.0),
            (Hit::Next, width - 18.0),
        ] {
            cells.push(Cell {
                hit,
                left,
                top: arrow_top,
                right: left + 14.0,
                bottom: arrow_top + 14.0,
            });
        }
        let label_width = metrics.label_width.min(width);
        Self {
            cells,
            width,
            height: text_bottom + metrics.controls_height,
            label_rect: Rect {
                x: (width - label_width) / 2.0,
                y: label_top,
                width: label_width,
                height: metrics.label_height,
            },
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.cells
            .iter()
            .find(|cell| x >= cell.left && x < cell.right && y >= cell.top && y < cell.bottom)
            .map(|cell| cell.hit)
    }
}

pub fn enabled(model: &UiModel, hit: Hit) -> bool {
    match hit {
        Hit::Candidate(index) => index < model.context.candidates.len(),
        Hit::Previous | Hit::PreviousDecorative => model.context.page > 0,
        Hit::Next | Hit::NextDecorative => {
            model.context.total_pages == 0
                || model.context.page.saturating_add(1) < model.context.total_pages
        }
    }
}

#[derive(Default)]
pub struct Gesture {
    pub pressed: Option<Hit>,
    pub hovered: Option<Hit>,
    pub repaint: bool,
}

impl Gesture {
    pub fn cancel(&mut self) {
        if self.pressed.is_some() || self.hovered.is_some() {
            self.repaint = true;
        }
        self.pressed = None;
        self.hovered = None;
    }
}

/// Convert a DIP dimension to physical pixels using the same rounding as the
/// renderer so backend-computed origins and renderer window sizes agree.
pub fn pixels(dip: f32, scale: f32) -> i32 {
    (dip * scale.max(0.01)).ceil().max(1.0) as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

pub fn work_rect(rect: Rect) -> PhysicalRect {
    PhysicalRect {
        left: rect.x as i32,
        top: rect.y as i32,
        right: (rect.x + rect.width) as i32,
        bottom: (rect.y + rect.height) as i32,
    }
}

pub fn anchor_rect(anchor: Rect) -> PhysicalRect {
    PhysicalRect {
        left: anchor.x as i32,
        top: anchor.y as i32,
        right: (anchor.x + anchor.width) as i32,
        bottom: (anchor.y + anchor.height) as i32,
    }
}

/// Place the candidate window to the right of the input box, flipping left
/// and clamping inside the work area when it would overflow.
pub fn candidate_position(
    input: (i32, i32),
    input_width: i32,
    size: (i32, i32),
    gap: i32,
    work: &PhysicalRect,
) -> (i32, i32) {
    let right = input.0.saturating_add(input_width).saturating_add(gap);
    let x = if right.saturating_add(size.0) > work.right {
        input.0.saturating_sub(size.0).saturating_sub(gap)
    } else {
        right
    };
    (
        x.min(work.right.saturating_sub(size.0)).max(work.left),
        input
            .1
            .min(work.bottom.saturating_sub(size.1))
            .max(work.top),
    )
}

/// Place a popup below the anchor, flipping above when it would overflow and
/// clamping inside the work area.
pub fn popup_position(anchor: &PhysicalRect, size: (i32, i32), work: &PhysicalRect) -> (i32, i32) {
    let y = if anchor.bottom.saturating_add(size.1) > work.bottom {
        anchor.top.saturating_sub(size.1)
    } else {
        anchor.bottom
    };
    let x = if anchor.left.saturating_add(size.0) > work.right {
        work.right.saturating_sub(size.0)
    } else {
        anchor.left
    };
    (x.max(work.left), y.max(work.top))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_window_sizes_follow_content_with_classic_minimums() {
        let metrics = Metrics::default();
        let input = Layout::input(173.0, &metrics);
        let candidates = Layout::candidates(&[108.0; 9], 1000.0, &metrics);
        let indicator = Layout::mode_indicator(&metrics);
        assert_eq!((input.width, input.height), (173.0, 26.0));
        assert_eq!((candidates.width, candidates.height), (127.0, 169.0));
        assert_eq!((indicator.width, indicator.height), (40.0, 40.0));
        assert!(input.cells.is_empty());
        assert!(indicator.cells.is_empty());
        assert_eq!(candidates.hit(5.0, 5.0), Some(Hit::Candidate(0)));
        assert_eq!(candidates.hit(5.0, 21.0), Some(Hit::Candidate(1)));
        assert_eq!(candidates.hit(96.0, 152.0), Some(Hit::Previous));
        assert_eq!(candidates.hit(110.0, 152.0), Some(Hit::Next));
        assert_eq!(candidates.hit(5.0, 152.0), Some(Hit::PreviousDecorative));
        assert_eq!(candidates.hit(19.0, 152.0), Some(Hit::NextDecorative));
        assert_eq!(candidates.hit(60.0, 152.0), None);
        assert_eq!(candidates.label_rect.x, (127.0 - 32.0) / 2.0);
        assert_eq!(candidates.label_rect.y, 151.0);
        assert_eq!(candidates.label_rect.width, 32.0);
        assert_eq!(candidates.label_rect.height, 14.0);
        let single = Layout::candidates(&[60.0], 1000.0, &metrics);
        assert_eq!(single.height, 16.0 + 1.0 + 24.0);
    }

    #[test]
    fn candidate_width_grows_with_longest_text_shrinks_and_clamps() {
        let metrics = Metrics::default();
        let short = Layout::candidates(&[10.0, 20.0], 1000.0, &metrics);
        assert_eq!(short.width, MIN_CANDIDATE_WIDTH);
        let wide = Layout::candidates(&[40.0, 150.0], 1000.0, &metrics);
        assert_eq!(wide.width, 169.0);
        assert_eq!(wide.cells[1].right, 165.0);
        assert_eq!(wide.label_rect.x, (169.0 - 32.0) / 2.0);
        let capped = Layout::candidates(&[500.0], 200.0, &metrics);
        assert_eq!(capped.width, 200.0);
        assert_eq!(capped.cells.last().unwrap().right, 200.0 - 4.0);
        let tiny_work = Layout::candidates(&[10.0], 20.0, &metrics);
        assert_eq!(tiny_work.width, MIN_CANDIDATE_WIDTH);
    }

    #[test]
    fn short_candidates_leave_space_between_footer_label_and_arrows() {
        for point in [6.0, 12.0, 24.0, 72.0] {
            let metrics = Metrics::from_font_point(point);
            for available in [20.0, 1000.0] {
                let layout = Layout::candidates(&[16.0], available, &metrics);
                let label = layout.label_rect;
                for cell in &layout.cells {
                    match cell.hit {
                        Hit::PreviousDecorative | Hit::NextDecorative => {
                            assert!(cell.right + PAD <= label.x);
                        }
                        Hit::Previous | Hit::Next => {
                            assert!(label.x + label.width + PAD <= cell.left);
                        }
                        Hit::Candidate(_) => {}
                    }
                }
            }
        }
    }

    #[test]
    fn font_point_scales_rows_and_window_heights() {
        let small = Metrics::from_font_point(12.0);
        let large = Metrics::from_font_point(24.0);
        assert_eq!(small.row, 16.0);
        assert_eq!(large.row, 32.0);
        assert_eq!(small.input_height, 26.0);
        assert_eq!(large.input_height, 42.0);
        assert!(large.indicator_size > small.indicator_size);
        assert!(large.label_height > small.label_height);
        let layout = Layout::candidates(&[100.0], 1000.0, &large);
        assert_eq!(layout.height, 32.0 + 1.0 + large.controls_height);
    }

    #[test]
    fn page_size_is_not_truncated_beyond_nine_rows() {
        let metrics = Metrics::default();
        let layout = Layout::candidates(&[50.0; 10], 1000.0, &metrics);
        assert_eq!(layout.hit(5.0, 149.0), Some(Hit::Candidate(9)));
        assert_eq!(layout.height, 185.0);
    }

    #[test]
    fn candidate_flips_left_and_clamps_on_negative_monitor() {
        let work = PhysicalRect {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        assert_eq!(
            candidate_position((-1800, 100), 173, (127, 169), 8, &work),
            (-1619, 100)
        );
        assert_eq!(
            candidate_position((-200, 1000), 173, (127, 169), 8, &work),
            (-335, 911)
        );
    }

    #[test]
    fn popup_flips_above_and_clamps_to_work_area() {
        let work = PhysicalRect {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        let anchor = PhysicalRect {
            left: 700,
            top: 580,
            right: 702,
            bottom: 600,
        };
        assert_eq!(popup_position(&anchor, (173, 26), &work), (627, 554));
        let anchor = PhysicalRect {
            left: -30,
            top: 10,
            right: -20,
            bottom: 30,
        };
        assert_eq!(popup_position(&anchor, (173, 26), &work), (0, 30));
    }

    #[test]
    fn gesture_presses_releases_and_cancels_on_leaving_pressed_cell() {
        let mut gesture = Gesture::default();
        gesture.pressed = Some(Hit::Candidate(0));
        gesture.repaint = false;
        gesture.hovered = Some(Hit::Candidate(1));
        gesture.cancel();
        assert_eq!(gesture.pressed, None);
        assert_eq!(gesture.hovered, None);
        assert!(gesture.repaint);
    }

    #[test]
    fn highlight_color_uses_legacy_color_syntax_with_rgba_order() {
        assert_eq!(
            Settings::default().highlight_rgba(),
            (0x00, 0x00, 0xff, 0xff)
        );
        for (config, expected) in [
            ("highlight_color = '#00f'", (0x00, 0x00, 0xff, 0xff)),
            ("highlight_color = '#123456'", (0x12, 0x34, 0x56, 0xff)),
            ("highlight_color = '#12345680'", (0x12, 0x34, 0x56, 0x80)),
            ("highlight_color = '0xabcdef'", (0xab, 0xcd, 0xef, 0xff)),
            ("highlight_color = 0x112233", (0x11, 0x22, 0x33, 0xff)),
        ] {
            let settings: Settings = toml::from_str(config).unwrap();
            assert_eq!(settings.highlight_rgba(), expected, "{config}");
        }
        for config in [
            "highlight_color = 'blue'",
            "highlight_color = '#12'",
            "highlight_color = '#123456789'",
            "highlight_color = true",
            "highlight_color = 1.5",
        ] {
            assert!(toml::from_str::<Settings>(config).is_err(), "{config}");
        }
    }
}
