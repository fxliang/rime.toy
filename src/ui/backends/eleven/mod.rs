//! Windows 11 style backend referenced from weasel-rs's eleven theme.
//!
//! Layout, hit testing and interaction stay platform-neutral here; the UI
//! shell presents the resulting scene through the XAML Island renderer.
mod windows;

use crate::protocol::model::{Rect, UiModel};
use crate::ui::PointerEvent;
use crate::ui::UiAction;
use crate::ui::backends::legacy::settings::{ColorFormat, ColorValue};
use crate::ui::render::Color as SceneColor;
use serde::Deserialize;
use std::io;
pub use windows::ElevenBackend;
pub(crate) use windows::ElevenServices;

pub const PANEL_MARGIN: f32 = 4.0;
pub const ROW_GAP: f32 = 4.0;
pub const ROW_MIN_WIDTH: f32 = 62.0;
pub const ROW_MIN_HEIGHT: f32 = 24.0;
pub const ROW_PADDING_X: f32 = 6.0;
pub const INDICATOR_WIDTH: f32 = 3.0;
pub const INDICATOR_HEIGHT: f32 = 16.0;
pub const INDICATOR_GAP: f32 = 6.0;
pub const ORDINAL_GAP: f32 = 6.0;
pub const COMMENT_GAP: f32 = 8.0;
pub const QUICK_BORDER: f32 = 1.0;
pub const QUICK_PADDING: f32 = 2.0;
pub const ACTION_MARGIN: f32 = 2.0;
pub const ACTION_MIN: f32 = 24.0;
pub const ACTION_STRIDE: f32 = ACTION_MIN + ACTION_MARGIN * 2.0;
pub const QUICK_WIDTH: f32 = QUICK_BORDER + QUICK_PADDING * 2.0 + ACTION_STRIDE * 2.0;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub font_face: String,
    /// Typography points; XAML and measurement convert to DIPs.
    pub font_point: f32,
    pub max_width: f32,
    pub theme: Theme,
    /// "system" or the legacy ColorValue hex syntax in RGBA order.
    pub accent_color: String,
    /// "system" (acrylic fallback palette) or a fixed RGBA colour.
    pub background_color: String,
    /// "system" palette or a fixed light/dark foreground override.
    pub text_color: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_face: "Microsoft YaHei UI".into(),
            font_point: 10.5,
            max_width: 900.0,
            theme: Theme::System,
            accent_color: "system".into(),
            background_color: "system".into(),
            text_color: "system".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ThemeColor {
    System,
    Fixed(SceneColor),
}

pub(crate) fn parse_theme_color(value: &str) -> Result<ThemeColor, ()> {
    if value == "system" {
        return Ok(ThemeColor::System);
    }
    let parsed = ColorValue::parse_hex(value).ok_or(())?;
    let color = parsed.decode(ColorFormat::Rgba);
    let (red, green, blue, alpha) = (color.0, color.1, color.2, color.3);
    Ok(ThemeColor::Fixed(SceneColor {
        red,
        green,
        blue,
        alpha,
    }))
}

impl Settings {
    pub fn validate(&self) -> io::Result<()> {
        let font_ok = !self.font_face.trim().is_empty()
            && self.font_face.trim() == self.font_face
            && self.font_face.len() <= 256
            && !self.font_face.contains('\0');
        if !font_ok
            || !self.font_point.is_finite()
            || !(6.0..=72.0).contains(&self.font_point)
            || !self.max_width.is_finite()
            || !(160.0..=8192.0).contains(&self.max_width)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "backends.eleven: font_face must be a nonempty trimmed family without NUL; font_point must be 6..=72; max_width must be 160..=8192",
            ));
        }
        for (name, value) in [
            ("accent_color", &self.accent_color),
            ("background_color", &self.background_color),
            ("text_color", &self.text_color),
        ] {
            if parse_theme_color(value).is_err() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "backends.eleven.{name}: expected \"system\" or #/0x hexadecimal RGBA colour"
                    ),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Candidate(usize),
    Previous,
    Next,
}

#[derive(Clone, Debug)]
pub struct CandidateSpec {
    pub label: String,
    pub primary: String,
    pub comment: String,
    pub label_width: f32,
    pub primary_width: f32,
    pub comment_width: f32,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub hit: Hit,
    pub rect: Rect,
    pub label_width: f32,
    pub primary_width: f32,
    pub comment_width: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub cells: Vec<Cell>,
    pub width: f32,
    pub height: f32,
    pub row_height: f32,
    pub quick_left: f32,
    pub previous: Rect,
    pub next: Rect,
}

impl Layout {
    pub fn new(specs: &[CandidateSpec], max_width: f32, row_height: f32) -> Self {
        let max_width = max_width.max(ROW_MIN_WIDTH + QUICK_WIDTH + PANEL_MARGIN * 2.0);
        let max_candidate_area = (max_width - QUICK_WIDTH).max(ROW_MIN_WIDTH + PANEL_MARGIN * 2.0);
        let available_row = (max_candidate_area - PANEL_MARGIN * 2.0).max(ROW_MIN_WIDTH);
        let row_height = row_height.max(ROW_MIN_HEIGHT);
        let mut cells = Vec::with_capacity(specs.len());
        let mut x = PANEL_MARGIN;
        let mut y = PANEL_MARGIN;
        let mut candidate_right = PANEL_MARGIN;
        for (index, spec) in specs.iter().enumerate() {
            let mut row_width = ROW_PADDING_X * 2.0
                + INDICATOR_WIDTH
                + INDICATOR_GAP
                + spec.label_width
                + ORDINAL_GAP
                + spec.primary_width;
            if spec.comment_width > 0.0 {
                row_width += COMMENT_GAP + spec.comment_width;
            }
            let row_width = row_width.max(ROW_MIN_WIDTH).min(available_row);
            if x > PANEL_MARGIN && x + row_width > max_candidate_area - PANEL_MARGIN {
                x = PANEL_MARGIN;
                y += row_height + ROW_GAP;
            }
            cells.push(Cell {
                hit: Hit::Candidate(index),
                rect: Rect {
                    x,
                    y,
                    width: row_width,
                    height: row_height,
                },
                label_width: spec.label_width,
                primary_width: spec.primary_width,
                comment_width: spec.comment_width,
            });
            candidate_right = candidate_right.max(x + row_width + PANEL_MARGIN);
            x += row_width + ROW_GAP;
        }
        let candidate_area = candidate_right.max(PANEL_MARGIN + ROW_MIN_WIDTH + ROW_GAP);
        let width = candidate_area + QUICK_WIDTH;
        let height = y + row_height + PANEL_MARGIN;
        let quick_left = candidate_area;
        let action_y = ((height - ACTION_MIN) / 2.0).max(0.0);
        let action_x = quick_left + QUICK_BORDER + QUICK_PADDING + ACTION_MARGIN;
        let previous = Rect {
            x: action_x,
            y: action_y,
            width: ACTION_MIN,
            height: ACTION_MIN,
        };
        let next = Rect {
            x: action_x + ACTION_STRIDE,
            y: action_y,
            width: ACTION_MIN,
            height: ACTION_MIN,
        };
        Self {
            cells,
            width,
            height,
            row_height,
            quick_left,
            previous,
            next,
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let contains = |rect: &Rect| {
            x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
        };
        self.cells
            .iter()
            .find(|cell| contains(&cell.rect))
            .map(|cell| cell.hit)
            .or_else(|| contains(&self.previous).then_some(Hit::Previous))
            .or_else(|| contains(&self.next).then_some(Hit::Next))
    }
}

pub fn enabled(model: &UiModel, hit: Hit) -> bool {
    match hit {
        Hit::Candidate(index) => index < model.context.candidates.len(),
        Hit::Previous => model.context.page > 0,
        Hit::Next => {
            model.context.total_pages == 0
                || model.context.page.saturating_add(1) < model.context.total_pages
        }
    }
}

#[derive(Default)]
pub struct Interaction {
    pub pressed: Option<usize>,
    pub hovered: Option<Hit>,
    pub repaint: bool,
}

impl Interaction {
    pub fn handle(
        &mut self,
        event: PointerEvent,
        hit: Option<Hit>,
        model: &UiModel,
    ) -> Option<UiAction> {
        let hit = hit.filter(|h| enabled(model, *h));
        match event {
            PointerEvent::Move { .. } => {
                if self.hovered != hit {
                    self.hovered = hit;
                    self.repaint = true;
                }
                if self.pressed.is_some() && hit != self.pressed.map(Hit::Candidate) {
                    self.pressed = None;
                    self.repaint = true;
                }
                None
            }
            PointerEvent::LeftPress { .. } => {
                self.repaint = hit.is_some();
                match hit? {
                    Hit::Candidate(index) => {
                        self.pressed = Some(index);
                        None
                    }
                    Hit::Previous => Some(UiAction::ScrollCandidates { down: false }),
                    Hit::Next => Some(UiAction::ScrollCandidates { down: true }),
                }
            }
            PointerEvent::LeftRelease { .. } => {
                let pressed = self.pressed.take();
                self.repaint |= pressed.is_some();
                pressed
                    .filter(|index| hit == Some(Hit::Candidate(*index)))
                    .map(UiAction::SelectCandidate)
            }
            PointerEvent::LeftClick { .. } => match hit? {
                Hit::Candidate(index) => Some(UiAction::SelectCandidate(index)),
                Hit::Previous => Some(UiAction::ScrollCandidates { down: false }),
                Hit::Next => Some(UiAction::ScrollCandidates { down: true }),
            },
            PointerEvent::Leave => {
                if self.hovered.take().is_some() {
                    self.repaint = true;
                }
                None
            }
            PointerEvent::Cancel => {
                self.repaint |= self.pressed.is_some() || self.hovered.is_some();
                self.pressed = None;
                self.hovered = None;
                None
            }
            PointerEvent::Wheel { delta, .. } => (delta != 0
                && !model.context.candidates.is_empty())
            .then_some(UiAction::MoveCandidate { down: delta < 0 }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::Candidate;

    fn spec(
        label: &str,
        primary: &str,
        comment: &str,
        label_w: f32,
        primary_w: f32,
        comment_w: f32,
    ) -> CandidateSpec {
        CandidateSpec {
            label: label.into(),
            primary: primary.into(),
            comment: comment.into(),
            label_width: label_w,
            primary_width: primary_w,
            comment_width: comment_w,
        }
    }

    #[test]
    fn settings_defaults_validate_and_reject_bad_values() {
        let settings = Settings::default();
        settings.validate().unwrap();
        assert_eq!(settings.font_face, "Microsoft YaHei UI");
        assert_eq!(settings.font_point, 10.5);
        assert_eq!(parse_theme_color("system"), Ok(ThemeColor::System));
        let fixed = parse_theme_color("#123456").unwrap();
        assert!(
            matches!(fixed, ThemeColor::Fixed(c) if (c.red, c.green, c.blue, c.alpha) == (0x12, 0x34, 0x56, 255))
        );
        for bad in [
            "accent_color = 'blue'",
            "background_color = '#12'",
            "text_color = ''",
            "font_face = ''",
            "font_point = 5",
            "max_width = 100",
            "theme = 'purple'",
            "unknown = true",
        ] {
            let result: Result<Settings, _> = toml::from_str(bad);
            assert!(
                result.is_err() || result.unwrap().validate().is_err(),
                "{bad}"
            );
        }
        let parsed: Settings = toml::from_str(
            "font_face='SimSun'\nfont_point=12\nmax_width=500\ntheme='dark'\naccent_color='#ff8000'\nbackground_color='#112233cc'\ntext_color='system'",
        )
        .unwrap();
        parsed.validate().unwrap();
        assert_eq!(parsed.theme, Theme::Dark);
    }

    #[test]
    fn layout_wraps_candidates_inside_max_width_and_keeps_actions_hit_testable() {
        let specs = vec![
            spec("1", "candidate", "", 8.0, 90.0, 0.0),
            spec("2", "long candidate", "note", 8.0, 160.0, 45.0),
            spec("3", "third", "", 8.0, 60.0, 0.0),
        ];
        let layout = Layout::new(&specs, 600.0, ROW_MIN_HEIGHT);
        assert!(layout.width <= 600.0);
        assert!(layout.height >= ROW_MIN_HEIGHT + PANEL_MARGIN * 2.0);
        assert!(layout.cells.len() == 3);
        for cell in &layout.cells {
            let r = cell.rect;
            assert!(r.x >= PANEL_MARGIN && r.x + r.width <= layout.quick_left);
            assert!(r.y >= PANEL_MARGIN && r.y + r.height <= layout.height);
            assert_eq!(layout.hit(r.x + 1.0, r.y + 1.0), Some(cell.hit));
        }
        assert_eq!(
            layout.hit(layout.previous.x + 1.0, layout.previous.y + 1.0),
            Some(Hit::Previous)
        );
        assert_eq!(
            layout.hit(layout.next.x + 1.0, layout.next.y + 1.0),
            Some(Hit::Next)
        );
        assert_eq!(layout.hit(layout.width + 1.0, 1.0), None);
        // A long candidate row wraps instead of overflowing the max width.
        let wrapped = Layout::new(&specs, 230.0, ROW_MIN_HEIGHT);
        assert!(wrapped.height > layout.height);
        for width in [160.0, 230.0, 330.0, 600.0, 900.0] {
            let layout = Layout::new(&specs, width, ROW_MIN_HEIGHT);
            assert!(layout.width <= width, "{} > {width}", layout.width);
            assert!(layout.next.x + layout.next.width <= layout.width);
        }
    }

    #[test]
    fn interaction_commits_on_release_only_over_the_pressed_candidate() {
        let mut model = UiModel::default();
        model.context.candidates.push(Candidate::default());
        model.context.candidates.push(Candidate::default());
        model.context.page = 1;
        let mut state = Interaction::default();
        let press = PointerEvent::LeftPress { x: 0, y: 0 };
        let release = PointerEvent::LeftRelease { x: 0, y: 0 };
        assert_eq!(state.handle(press, Some(Hit::Candidate(0)), &model), None);
        assert_eq!(
            state.handle(
                PointerEvent::Move { x: 1, y: 1 },
                Some(Hit::Candidate(1)),
                &model
            ),
            None
        );
        assert_eq!(state.handle(release, Some(Hit::Candidate(1)), &model), None);
        state.handle(press, Some(Hit::Candidate(0)), &model);
        assert_eq!(
            state.handle(release, Some(Hit::Candidate(0)), &model),
            Some(UiAction::SelectCandidate(0))
        );
        assert_eq!(
            state.handle(press, Some(Hit::Previous), &model),
            Some(UiAction::ScrollCandidates { down: false })
        );
        assert_eq!(
            state.handle(press, Some(Hit::Next), &model),
            Some(UiAction::ScrollCandidates { down: true })
        );
    }
}
