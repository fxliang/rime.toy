use rime_toy_ui_sdk::{PointerKind, graphics as g, input_method::*};
use std::cell::RefCell;

fn color(rgb: u32) -> g::Color {
    g::Color {
        red: (rgb >> 16) as u8,
        green: (rgb >> 8) as u8,
        blue: rgb as u8,
        alpha: 255,
    }
}
fn measure(text: &str, font: &g::FontSpec) -> Result<g::TextMetrics, String> {
    rime_toy_ui_sdk::services::measure_layout(g::TextLayoutRequest {
        text: text.into(),
        font: font.clone(),
        ..Default::default()
    })
}
fn text(
    rect: g::Rect,
    value: &str,
    font: &g::FontSpec,
    rgb: u32,
    caret: Option<u32>,
) -> g::SceneNode {
    g::SceneNode::Text {
        rect,
        text: value.into(),
        font: font.clone(),
        color: color(rgb),
        flow: Default::default(),
        line_spacing: None,
        caret: caret.map(|position| g::TextCaret {
            position,
            color: color(rgb),
        }),
    }
}
fn string<'a>(value: &'a rime_toy_ui_sdk::__serde_json::Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}
fn number(value: &rime_toy_ui_sdk::__serde_json::Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or(0)
}

#[derive(Clone)]
struct Hit {
    rect: g::Rect,
    action: Action,
}
#[derive(Default)]
struct State {
    key: Option<Request>,
    revision: u64,
    highlighted: u32,
    vertical: bool,
    base: g::SceneOutput,
    graphics: g::SceneOutput,
    hits: Vec<Hit>,
    pressed: Option<Action>,
}
thread_local! {static STATE:RefCell<State>=RefCell::new(State::default());}
impl State {
    fn decorate(&self) -> g::SceneOutput {
        let mut graphics = self.base.clone();
        let Some(surface) = graphics.surfaces.first_mut() else {
            return graphics;
        };
        let key = self.key.as_ref().unwrap();
        let theme = key.settings["theme"].as_str().unwrap_or("system");
        let dark = theme == "dark" || (theme == "system" && key.dark);
        // Keep decoration inside the same clip as the text.
        let g::SceneNode::Clip { children, .. } = &mut surface.scene.nodes[0] else {
            unreachable!()
        };
        for hit in &self.hits {
            let pressed = self.pressed == Some(hit.action);
            if pressed || hit.action == Action::Select(self.highlighted) {
                children.insert(
                    0,
                    g::SceneNode::FillRect {
                        rect: hit.rect,
                        color: color(if pressed {
                            0x7098b8
                        } else if dark {
                            0x245878
                        } else {
                            0xc0dff4
                        }),
                        corner_radius: if self.vertical { 0.0 } else { 4.0 },
                    },
                );
            }
        }
        graphics
    }
}

pub fn render_scene(request: Request, vertical: bool) -> Result<g::SceneOutput, String> {
    let mut key = request.clone();
    key.model["revision"] = 0.into();
    key.model["context"]["highlighted"] = 0.into();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let changed = state.vertical != vertical || state.key.as_ref() != Some(&key);
        if changed {
            let (graphics, hits) = layout(&request, vertical)?;
            state.base = graphics;
            state.hits = hits;
            state.key = Some(key);
            state.vertical = vertical;
        }
        let revision = number(&request.model, "revision");
        if changed || state.revision != revision {
            state.pressed = None;
        }
        state.revision = revision;
        state.highlighted = number(&request.model["context"], "highlighted") as u32;
        state.graphics = state.decorate();
        Ok(state.graphics.clone())
    })
}

pub fn pointer_scene(request: PointerRequest) -> Result<PointerResponse, String> {
    if request.surface != g::SurfaceId::Main {
        return Ok(PointerResponse::default());
    }
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let before = state.pressed;
        let event = request.event;
        let mut action = None;
        if state.key.is_none() {
            return Ok(PointerResponse::default());
        }
        if event.revision != state.revision {
            state.pressed = None;
        } else {
            let hit = state
                .hits
                .iter()
                .find(|hit| {
                    let r = hit.rect;
                    event.x >= r.x
                        && event.y >= r.y
                        && event.x < r.x + r.width
                        && event.y < r.y + r.height
                })
                .map(|hit| hit.action);
            match event.kind {
                PointerKind::Press => state.pressed = hit,
                PointerKind::Release => {
                    action = state.pressed.take().filter(|pressed| Some(*pressed) == hit)
                }
                PointerKind::Click => action = hit,
                PointerKind::Cancel | PointerKind::Leave => state.pressed = None,
                PointerKind::Move if state.pressed != hit => state.pressed = None,
                PointerKind::Wheel(delta) if hit.is_some() && delta != 0 => {
                    let c = &request.context.model["context"];
                    let down = delta < 0;
                    if if down {
                        number(c, "total_pages") == 0
                            || number(c, "page") + 1 < number(c, "total_pages")
                    } else {
                        number(c, "page") > 0
                    } {
                        action = Some(Action::Page(down));
                    }
                }
                _ => {}
            }
        }
        let graphics = if before != state.pressed {
            let output = state.decorate();
            if output != state.graphics {
                state.graphics = output.clone();
                Some(output)
            } else {
                None
            }
        } else {
            None
        };
        Ok(PointerResponse { graphics, action })
    })
}

fn layout(request: &Request, vertical: bool) -> Result<(g::SceneOutput, Vec<Hit>), String> {
    let c = &request.model["context"];
    let preedit = string(&c["preedit"], "value");
    let auxiliary = string(&c["auxiliary"], "value");
    let candidates = c["candidates"].as_array().ok_or("missing candidate list")?;
    if request.model["status"]["disabled"]
        .as_bool()
        .unwrap_or(false)
        || (preedit.is_empty() && auxiliary.is_empty() && candidates.is_empty())
    {
        return Ok((g::SceneOutput::default(), Vec::new()));
    }
    let font = g::FontSpec {
        family: request.settings["font_face"]
            .as_str()
            .unwrap_or("Microsoft YaHei UI")
            .into(),
        point_size: request.settings["font_point"].as_f64().unwrap_or(14.0) as f32,
        ..Default::default()
    };
    let limit = (request.settings["max_width"].as_f64().unwrap_or(800.0) as f32)
        .min(request.max_width)
        .max(1.0);
    let theme = request.settings["theme"].as_str().unwrap_or("system");
    let dark = theme == "dark" || (theme == "system" && request.dark);
    let ink = if dark { 0xffffff } else { 0x202020 };
    let row = (measure("中文Ag", &font)?.height + 12.0).max(24.0);
    let (mut width, mut height, mut x, mut y) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut nodes = Vec::new();
    for (index, value) in [preedit, auxiliary].iter().enumerate() {
        if !value.is_empty() {
            let w = (measure(value, &font)?.width + 16.0).min(limit);
            width = width.max(w);
            let caret = if index == 0 {
                c["preedit"]["cursor"].as_u64().map(|offset| {
                    value
                        .char_indices()
                        .take_while(|(i, _)| *i < offset as usize)
                        .map(|(_, ch)| ch.len_utf16() as u32)
                        .sum()
                })
            } else {
                None
            };
            nodes.push(text(
                g::Rect {
                    x: 8.0,
                    y,
                    width: (w - 16.0).max(0.0),
                    height: row,
                },
                value,
                &font,
                ink,
                caret,
            ));
            y += row;
        }
    }
    let mut cells = Vec::new();
    for (i, candidate) in candidates.iter().enumerate() {
        let label = string(candidate, "label");
        let label = if label.is_empty() {
            (i + 1).to_string()
        } else {
            label.into()
        };
        let comment = string(candidate, "comment");
        let value = if comment.is_empty() {
            format!("{label} {}", string(candidate, "text"))
        } else {
            format!("{label} {}  {comment}", string(candidate, "text"))
        };
        cells.push((value, Action::Select(i as u32)));
    }
    if !cells.is_empty() {
        if number(c, "page") > 0 {
            cells.push(("‹".into(), Action::Page(false)));
        }
        if number(c, "total_pages") == 0 || number(c, "page") + 1 < number(c, "total_pages") {
            cells.push(("›".into(), Action::Page(true)));
        }
    }
    let cells = cells
        .into_iter()
        .map(|(value, action)| {
            let w = (measure(&value, &font)?.width + 20.0).max(40.0).min(limit);
            Ok((value, action, w))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let column_width = cells.iter().fold(width, |w, cell| w.max(cell.2));
    let mut hits = Vec::new();
    for (value, action, w) in cells {
        if !vertical && x > 0.0 && x + w > limit {
            x = 0.0;
            y += row;
        }
        if y + row > request.max_height {
            break;
        }
        let bounds = g::Rect {
            x,
            y,
            width: if vertical { column_width } else { w },
            height: row,
        };
        nodes.push(text(
            g::Rect {
                x: x + 8.0,
                width: (bounds.width - 16.0).max(0.0),
                ..bounds
            },
            &value,
            &font,
            ink,
            None,
        ));
        hits.push(Hit {
            rect: bounds,
            action,
        });
        width = width.max(x + bounds.width);
        height = height.max(y + row);
        if vertical {
            y += row;
        } else {
            x += w;
        }
    }
    height = height.max(y).min(request.max_height);
    let bounds = g::Rect {
        width,
        height,
        ..Default::default()
    };
    Ok((
        g::SceneOutput {
            surfaces: vec![g::RenderSurface {
                id: g::SurfaceId::Main,
                scene: g::RenderScene {
                    size: g::Size { width, height },
                    background: color(if dark { 0x202020 } else { 0xf4f4f4 }),
                    nodes: vec![g::SceneNode::Clip {
                        rect: bounds,
                        children: nodes,
                    }],
                    hit_regions: hits
                        .iter()
                        .enumerate()
                        .map(|(index, hit)| g::HitRegion {
                            id: index.to_string(),
                            rect: hit.rect,
                        })
                        .collect(),
                    ..Default::default()
                },
                presentation: g::RenderPresentation {
                    size: (width, height),
                    input_position: request.environment.anchor,
                    scale: Some(request.environment.scale),
                    panel_position: rime_toy_ui_sdk::__serde_json::from_value(
                        request.model["panel_position"].clone(),
                    )
                    .map_err(|e| e.to_string())?,
                    ..Default::default()
                },
            }],
        },
        hits,
    ))
}
