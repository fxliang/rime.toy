use rime_toy_ui_sdk::*;
use std::cell::RefCell;

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

#[derive(Default)]
struct State {
    key: Option<Request>,
    revision: u64,
    highlighted: u32,
    vertical: bool,
    base: Frame,
    frame: Frame,
    pressed: Option<Action>,
}

impl State {
    fn decorate(&self) -> Frame {
        let mut frame = self.base.clone();
        let key = self.key.as_ref().unwrap();
        let theme = key.settings["theme"].as_str().unwrap_or("system");
        let dark = theme == "dark" || (theme == "system" && key.dark);
        for hit in &self.base.hits {
            let pressed = self.pressed == Some(hit.action);
            if pressed || hit.action == Action::Select(self.highlighted) {
                frame.nodes.insert(
                    0,
                    Node::Rect {
                        rect: hit.rect,
                        color: if pressed {
                            0x7098b8
                        } else if dark {
                            0x245878
                        } else {
                            0xc0dff4
                        },
                        radius: if self.vertical { 0.0 } else { 4.0 },
                    },
                );
            }
        }
        frame
    }

    fn pointer(&mut self, request: PointerRequest) -> PointerResponse {
        let before = self.pressed;
        let mut action = None;
        if self.key.is_none() {
            return PointerResponse::default();
        }
        if request.revision != self.revision {
            self.pressed = None;
        } else {
            let hit = self
                .base
                .hits
                .iter()
                .find(|hit| hit.rect.contains(request.x, request.y))
                .map(|hit| hit.action);
            match request.kind {
                PointerKind::Press => self.pressed = hit,
                PointerKind::Release => {
                    action = self.pressed.take().filter(|pressed| Some(*pressed) == hit);
                }
                PointerKind::Click => action = hit,
                PointerKind::Cancel | PointerKind::Leave => self.pressed = None,
                PointerKind::Move => {
                    if self.pressed != hit {
                        self.pressed = None;
                    }
                }
                PointerKind::Wheel(delta) if hit.is_some() && delta != 0 => {
                    let down = delta < 0;
                    let model = &self.key.as_ref().unwrap().model;
                    if if down {
                        model.total_pages == 0 || model.page + 1 < model.total_pages
                    } else {
                        model.page > 0
                    } {
                        action = Some(Action::Page(down));
                    }
                }
                _ => {}
            }
        }
        let frame = if before != self.pressed {
            let frame = self.decorate();
            if frame != self.frame {
                self.frame = frame.clone();
                Some(frame)
            } else {
                None
            }
        } else {
            None
        };
        PointerResponse { frame, action }
    }
}

pub fn render(request: Request, vertical: bool) -> Result<Frame, String> {
    let mut key = request.clone();
    key.model.revision = 0;
    key.model.highlighted = 0;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let layout_changed = state.vertical != vertical || state.key.as_ref() != Some(&key);
        if layout_changed {
            state.base = layout(&request, vertical)?;
            state.key = Some(key);
            state.vertical = vertical;
        }
        if layout_changed || state.revision != request.model.revision {
            state.pressed = None;
        }
        state.revision = request.model.revision;
        state.highlighted = request.model.highlighted;
        state.frame = state.decorate();
        Ok(state.frame.clone())
    })
}

pub fn pointer(request: PointerRequest) -> Result<PointerResponse, String> {
    Ok(STATE.with(|state| state.borrow_mut().pointer(request)))
}

fn layout(request: &Request, vertical: bool) -> Result<Frame, String> {
    let mut frame = Frame::default();
    if request.model.disabled
        || (request.model.preedit.is_empty()
            && request.model.auxiliary.is_empty()
            && request.model.candidates.is_empty())
    {
        return Ok(frame);
    }
    let style = TextStyle {
        font_face: request.settings["font_face"]
            .as_str()
            .unwrap_or("Microsoft YaHei UI")
            .into(),
        font_point: request.settings["font_point"].as_f64().unwrap_or(14.0) as f32,
    };
    let limit = (request.settings["max_width"].as_f64().unwrap_or(800.0) as f32)
        .min(request.max_width)
        .max(1.0);
    let theme = request.settings["theme"].as_str().unwrap_or("system");
    let dark = theme == "dark" || (theme == "system" && request.dark);
    frame.background = if dark { 0x202020 } else { 0xf4f4f4 };
    let text_color = if dark { 0xffffff } else { 0x202020 };
    let row = (measure("中文Ag", &style)?.height + 12.0).max(24.0);
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    for text in [&request.model.preedit, &request.model.auxiliary] {
        if !text.is_empty() {
            let width = (measure(text, &style)?.width + 16.0).min(limit);
            frame.width = frame.width.max(width);
            frame.nodes.push(Node::Text {
                rect: Rect {
                    x: 8.0,
                    y,
                    width: (width - 16.0).max(0.0),
                    height: row,
                },
                text: text.clone(),
                style: style.clone(),
                color: text_color,
            });
            y += row;
        }
    }
    let mut cells = Vec::new();
    for (index, candidate) in request.model.candidates.iter().enumerate() {
        let label = if candidate.label.is_empty() {
            (index + 1).to_string()
        } else {
            candidate.label.clone()
        };
        let text = if candidate.comment.is_empty() {
            format!("{label} {}", candidate.text)
        } else {
            format!("{label} {}  {}", candidate.text, candidate.comment)
        };
        cells.push((text, Action::Select(index as u32)));
    }
    if !cells.is_empty() {
        if request.model.page > 0 {
            cells.push(("‹".into(), Action::Page(false)));
        }
        if request.model.total_pages == 0 || request.model.page + 1 < request.model.total_pages {
            cells.push(("›".into(), Action::Page(true)));
        }
    }
    let cells = cells
        .into_iter()
        .map(|(text, action)| {
            let width = (measure(&text, &style)?.width + 20.0).max(40.0).min(limit);
            Ok((text, action, width))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let column_width = cells
        .iter()
        .fold(frame.width, |width, cell| width.max(cell.2));
    for (text, action, width) in cells {
        if !vertical && x > 0.0 && x + width > limit {
            x = 0.0;
            y += row;
        }
        let rect = Rect {
            x,
            y,
            width: if vertical { column_width } else { width },
            height: row,
        };
        if y + row > request.max_height {
            break;
        }
        frame.nodes.push(Node::Text {
            rect: Rect {
                x: rect.x + 8.0,
                width: (rect.width - 16.0).max(0.0),
                ..rect
            },
            text,
            style: style.clone(),
            color: text_color,
        });
        frame.hits.push(Hit { rect, action });
        frame.width = frame.width.max(rect.x + rect.width);
        frame.height = frame.height.max(y + row);
        if vertical {
            y += row;
        } else {
            x += width;
        }
    }
    frame.height = frame.height.max(y).min(request.max_height);
    Ok(frame)
}
