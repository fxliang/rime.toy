//! A compact Windows 10 style backend, independent of legacy layout and settings.
//! Visual proportions and colors reference weasel-rs's BSD-licensed ten theme.
mod windows;

use crate::protocol::model::{Rect, UiModel};
use crate::ui::{PointerEvent, UiAction, UiBackend};
use serde::Deserialize;
use std::io;
pub use windows::Win10Backend;
pub(crate) use windows::Win10Services;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub font_face: String,
    /// Typography points; all other dimensions use DIPs.
    pub font_point: f32,
    pub max_width: f32,
    pub theme: Theme,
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
            font_point: 14.0,
            max_width: 900.0,
            theme: Theme::System,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> io::Result<()> {
        if self.font_face.trim().is_empty()
            || self.font_face.contains('\0')
            || !self.font_point.is_finite()
            || !(6.0..=72.0).contains(&self.font_point)
            || !self.max_width.is_finite()
            || !(160.0..=8192.0).contains(&self.max_width)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "backends.win10: font_face must be nonempty without NUL; font_point must be 6..=72; max_width must be 160..=8192",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Candidate(usize),
    Previous,
    Next,
}

#[derive(Clone, Debug)]
struct Cell {
    hit: Hit,
    rect: Rect,
}

#[derive(Default)]
struct Layout {
    cells: Vec<Cell>,
    width: f32,
    height: f32,
    header: f32,
    row: f32,
}

impl Layout {
    /// Wrap whole candidate cells so every engine candidate remains reachable.
    /// A single overlong cell is clipped to the available width.
    fn new(widths: &[f32], header_width: f32, header_lines: usize, max: f32, row: f32) -> Self {
        let max = max.max(1.0);
        let header = header_lines as f32 * row;
        let mut result = Self {
            width: header_width.min(max),
            height: header,
            header,
            row,
            ..Default::default()
        };
        let mut x = 0.0;
        let mut y = header;
        for (index, width) in widths.iter().enumerate() {
            let width = width.max(63.0).min(max);
            if x > 0.0 && x + width > max {
                x = 0.0;
                y += row;
            }
            result.cells.push(Cell {
                hit: Hit::Candidate(index),
                rect: Rect {
                    x,
                    y,
                    width,
                    height: row,
                },
            });
            x += width;
            result.width = result.width.max(x);
        }
        if !widths.is_empty() {
            // Keep navigation together, on a new row only when necessary.
            let button = 33.0_f32.min(max / 2.0);
            if x > 0.0 && x + button * 2.0 > max {
                x = 0.0;
                y += row;
            }
            for hit in [Hit::Previous, Hit::Next] {
                result.cells.push(Cell {
                    hit,
                    rect: Rect {
                        x,
                        y,
                        width: button,
                        height: row,
                    },
                });
                x += button;
            }
            result.width = result.width.max(x);
            result.height = y + row;
        }
        result.width = result.width.max(1.0);
        result
    }

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.cells
            .iter()
            .find(|cell| {
                let r = cell.rect;
                x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
            })
            .map(|cell| cell.hit)
    }
}

fn enabled(model: &UiModel, hit: Hit) -> bool {
    match hit {
        Hit::Candidate(i) => i < model.context.candidates.len(),
        Hit::Previous => model.context.page > 0,
        Hit::Next => {
            model.context.total_pages == 0
                || model.context.page.saturating_add(1) < model.context.total_pages
        }
    }
}

#[derive(Default)]
struct Interaction {
    pressed: Option<usize>,
    hovered: Option<Hit>,
    repaint: bool,
}

impl Interaction {
    fn handle(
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
                    Hit::Candidate(i) => {
                        self.pressed = Some(i);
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
                    .filter(|i| hit == Some(Hit::Candidate(*i)))
                    .map(UiAction::SelectCandidate)
            }
            PointerEvent::LeftClick { .. } => match hit? {
                Hit::Candidate(i) => Some(UiAction::SelectCandidate(i)),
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

    #[test]
    fn wrapping_keeps_all_indices_and_navigation_inside_width() {
        let layout = Layout::new(&[80.0, 500.0, 80.0], 600.0, 2, 160.0, 46.0);
        assert_eq!(layout.cells.len(), 5);
        assert_eq!(layout.header, 92.0);
        assert!(layout.height > 138.0);
        for cell in &layout.cells {
            let r = cell.rect;
            assert!(r.x + r.width <= 160.0);
            assert_eq!(layout.hit(r.x + 1.0, r.y + 1.0), Some(cell.hit));
        }
        assert_eq!(layout.hit(-1.0, 100.0), None);
        assert_eq!(layout.hit(10.0, 10.0), None);
        assert_eq!(layout.hit(layout.width, layout.height), None);
    }

    #[test]
    fn press_highlights_release_commits_and_leaving_cancels() {
        let mut model = UiModel::default();
        model.context.candidates.push(Candidate::default());
        let mut state = Interaction::default();
        let press = PointerEvent::LeftPress { x: 0, y: 0 };
        let release = PointerEvent::LeftRelease { x: 0, y: 0 };
        assert_eq!(state.handle(press, Some(Hit::Candidate(0)), &model), None);
        assert_eq!(
            state.handle(release, Some(Hit::Candidate(0)), &model),
            Some(UiAction::SelectCandidate(0))
        );
        state.handle(press, Some(Hit::Candidate(0)), &model);
        state.handle(PointerEvent::Move { x: -1, y: -1 }, None, &model);
        assert_eq!(state.handle(release, Some(Hit::Candidate(0)), &model), None);
        assert_eq!(state.handle(press, Some(Hit::Previous), &model), None);
        model.context.total_pages = 1;
        assert_eq!(state.handle(press, Some(Hit::Next), &model), None);
    }

    #[test]
    fn leave_clears_hover_but_keeps_press() {
        let mut model = UiModel::default();
        model.context.candidates.push(Candidate::default());
        let mut state = Interaction::default();
        state.handle(
            PointerEvent::Move { x: 0, y: 0 },
            Some(Hit::Candidate(0)),
            &model,
        );
        state.repaint = false;
        state.handle(PointerEvent::Leave, None, &model);
        assert!(state.repaint && state.hovered.is_none());
        state.repaint = false;
        state.handle(PointerEvent::Leave, None, &model);
        assert!(!state.repaint, "repeated leave must not request repaint");
        let press = PointerEvent::LeftPress { x: 0, y: 0 };
        state.handle(press, Some(Hit::Candidate(0)), &model);
        state.handle(PointerEvent::Leave, None, &model);
        assert_eq!(state.pressed, Some(0));
    }
}
