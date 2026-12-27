//! Lua-backed UI layout execution.
//!
//! Lua only receives ordinary tables. It has no access to HWND, renderer,
//! Rime, IPC, files, or network.

use super::registry::Plugin;
use super::render::{
    Color, FontSpec, HitRegion, RenderPresentation, RenderScene, SceneNode, Size, TextFlowSpec,
    TextLineSpacing,
};
use super::{PointerEvent, UiAction, UiBackend};
use crate::protocol::model::UiModel;
use mlua::{Function, HookTriggers, Lua, LuaSerdeExt, Table, Value, VmState};
use serde::{Deserialize, Serialize};
use serde_json::{Value as JsonValue, json};
use std::{cell::RefCell, rc::Rc};

type Error = Box<dyn std::error::Error>;
pub type MeasureFn =
    Rc<dyn Fn(&super::render::TextMeasure) -> Result<super::render::TextMetrics, String>>;

const INSTRUCTION_BUDGET: usize = 2_000_000;
const MAX_SOURCE: usize = 1024 * 1024;
const MAX_NODES: usize = 2048;
const MAX_HITS: usize = 256;

#[derive(Debug, Deserialize)]
struct LuaFrame {
    width: f64,
    height: f64,
    background: u32,
    #[serde(default = "opaque_alpha")]
    background_alpha: u8,
    #[serde(default)]
    nodes: Vec<LuaNode>,
    #[serde(default)]
    hits: Vec<LuaHit>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind")]
enum LuaNode {
    #[serde(rename = "fill")]
    Fill {
        rect: LuaRect,
        color: u32,
        #[serde(default)]
        radius: f64,
        #[serde(default = "opaque_alpha")]
        alpha: u8,
    },
    #[serde(rename = "shadow")]
    Shadow {
        rect: LuaRect,
        color: u32,
        #[serde(default = "default_shadow_blur")]
        blur: f64,
        #[serde(default)]
        offset_x: f64,
        #[serde(default)]
        offset_y: f64,
        #[serde(default)]
        radius: f64,
        #[serde(default = "opaque_alpha")]
        alpha: u8,
    },
    #[serde(rename = "text")]
    Text {
        rect: LuaRect,
        text: String,
        style: LuaTextStyle,
    },
}

#[derive(Clone, Copy, Debug, Deserialize)]
struct LuaRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug, Deserialize)]
struct LuaTextStyle {
    font_face: String,
    font_point: f64,
    color: u32,
    #[serde(default)]
    baseline: Option<f64>,
    #[serde(default)]
    line_height: Option<f64>,
    #[serde(default = "opaque_alpha")]
    alpha: u8,
}

#[derive(Debug, Deserialize)]
struct LuaHit {
    #[serde(default)]
    id: String,
    rect: LuaRect,
    action: Option<LuaAction>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct LuaAction {
    kind: String,
    #[serde(default)]
    index: Option<u64>,
    #[serde(default)]
    down: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct LuaPointerResponse {
    #[serde(default)]
    frame: Option<LuaFrame>,
    #[serde(default)]
    action: Option<LuaAction>,
}

pub struct LuaBackend {
    id: String,
    lua: Lua,
    settings: serde_json::Value,
    measure: MeasureFn,
    model: UiModel,
    scene: RenderScene,
    hit_actions: Vec<(LuaRect, LuaAction)>,
    presentation: Option<RenderPresentation>,
    pub dark: bool,
    max_size: (f32, f32),
    repaint: bool,
    faulted: bool,
    budget: Rc<RefCell<usize>>,
}

impl LuaBackend {
    pub fn new(
        plugin: Plugin,
        settings: serde_json::Value,
        measure: MeasureFn,
    ) -> Result<Self, Error> {
        let source = std::fs::read_to_string(&plugin.module)?;
        if source.len() > MAX_SOURCE {
            return Err("Lua source is too large".into());
        }

        let lua = Lua::new();
        let globals = lua.globals();
        globals.set("io", Value::Nil)?;
        globals.set("os", Value::Nil)?;
        globals.set("package", Value::Nil)?;
        globals.set("debug", Value::Nil)?;
        globals.set("dofile", Value::Nil)?;
        globals.set("loadfile", Value::Nil)?;
        globals.set("require", Value::Nil)?;

        let budget = Rc::new(RefCell::new(0usize));
        let hook_budget = Rc::clone(&budget);
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(1000),
            move |_lua, _debug| {
                let mut used = hook_budget.borrow_mut();
                *used += 1000;
                if *used > INSTRUCTION_BUDGET {
                    Err(mlua::Error::RuntimeError(
                        "Lua instruction budget exceeded".into(),
                    ))
                } else {
                    Ok(VmState::Continue)
                }
            },
        )?;

        let measure_for_lua = measure.clone();
        let measure_text = lua.create_function(move |_, request: Table| {
            let text: String = request.get("text")?;
            let font_face: String = request.get("font_face")?;
            let font_point: f64 = request.get("font_point")?;
            let max_width: Option<f64> = request.get("max_width")?;
            let metrics = (measure_for_lua)(&super::render::TextMeasure {
                text,
                font: FontSpec {
                    family: font_face,
                    point_size: font_point as f32,
                    ..Default::default()
                },
                max_width: max_width.map(|value| value as f32),
            })
            .map_err(mlua::Error::external)?;
            Ok(metrics.width as f64)
        })?;
        globals.set("measure_text", measure_text)?;
        lua.load(&source)
            .set_name(plugin.module.to_string_lossy())
            .exec()?;
        let _: Function = globals.get("render")?;
        let _: Function = globals.get("pointer")?;

        let mut result = Self {
            id: plugin.id(),
            lua,
            settings,
            measure,
            model: UiModel::default(),
            scene: RenderScene::default(),
            hit_actions: Vec::new(),
            presentation: None,
            dark: false,
            max_size: (1920.0, 1080.0),
            repaint: false,
            faulted: false,
            budget,
        };
        result.invoke_render()?;
        Ok(result)
    }

    pub fn environment(&mut self, width: f32, height: f32, dark: bool) {
        self.max_size = (width.max(1.0).min(8192.0), height.max(1.0).min(8192.0));
        self.dark = dark;
    }

    fn request_model(&self) -> JsonValue {
        let context = &self.model.context;
        let font_point = self.font_point();
        let mut candidates = Vec::with_capacity(context.candidates.len());
        for candidate in &context.candidates {
            let text_metrics = self.measure_metrics(&candidate.text, font_point);
            let comment_metrics = self.measure_metrics(&candidate.comment, 11.0);
            candidates.push(json!({
                "label": candidate.label,
                "text": candidate.text,
                "comment": candidate.comment,
                "text_width": text_metrics.0,
                "text_height": text_metrics.1,
                "text_baseline": text_metrics.2,
                "comment_width": comment_metrics.0,
                "comment_height": comment_metrics.1,
                "comment_baseline": comment_metrics.2,
            }));
        }
        let preedit_metrics = self.measure_metrics(&context.preedit.value, font_point);
        let auxiliary_metrics = self.measure_metrics(&context.auxiliary.value, 11.0);
        json!({
            "revision": self.model.revision,
            "preedit": context.preedit.value,
            "auxiliary": context.auxiliary.value,
            "candidates": candidates,
            "highlighted": context.highlighted,
            "page": context.page,
            "total_pages": context.total_pages,
            "disabled": self.model.status.disabled,
            "font_point": font_point,
            "preedit_width": preedit_metrics.0,
            "preedit_height": preedit_metrics.1,
            "preedit_baseline": preedit_metrics.2,
            "auxiliary_width": auxiliary_metrics.0,
            "auxiliary_height": auxiliary_metrics.1,
            "auxiliary_baseline": auxiliary_metrics.2,
        })
    }

    fn font_point(&self) -> f64 {
        self.setting_f64("font_point", 14.0)
    }

    fn setting_f64(&self, key: &str, default: f64) -> f64 {
        self.settings
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .filter(|value| value.is_finite())
            .unwrap_or(default)
    }

    fn measure_metrics(&self, text: &str, point_size: f64) -> (f64, f64, f64) {
        (self.measure)(&super::render::TextMeasure {
            text: text.to_owned(),
            font: FontSpec {
                family: "Microsoft YaHei UI".into(),
                point_size: point_size as f32,
                ..Default::default()
            },
            max_width: None,
        })
        .map(|metrics| {
            (
                metrics.width as f64,
                metrics.height as f64,
                metrics.baseline as f64,
            )
        })
        .unwrap_or((0.0, point_size * 1.35, point_size))
    }

    fn request_context(&self) -> JsonValue {
        json!({
            "max_width": self.max_size.0,
            "max_height": self.max_size.1,
            "dark": self.dark,
            "font_point": self.font_point(),
        })
    }

    fn call_render(&self) -> Result<LuaFrame, Error> {
        *self.budget.borrow_mut() = 0;
        let model = self.lua.to_value(&self.request_model())?;
        let context = self.lua.to_value(&self.request_context())?;
        let value: Value = self
            .lua
            .globals()
            .get::<Function>("render")?
            .call((model, context))?;
        let mut value: JsonValue = self.lua.from_value(value)?;
        normalize_frame_arrays(&mut value);
        Ok(serde_json::from_value(value)?)
    }

    fn invoke_render(&mut self) -> Result<(), Error> {
        if self.faulted {
            return Err("Lua backend faulted; reload or switch backend".into());
        }
        let result = (|| -> Result<(), Error> {
            let frame = self.call_render()?;
            let scene = convert_frame(&frame, self.max_size, self.model.context.candidates.len())?;
            self.hit_actions = frame
                .hits
                .iter()
                .filter_map(|hit| hit.action.clone().map(|action| (hit.rect, action)))
                .collect();
            let presentation =
                if frame.width > 0.0 && frame.height > 0.0 && !self.model.status.disabled {
                    Some(RenderPresentation {
                        size: (frame.width as f32, frame.height as f32),
                        input_position: self.model.input_position.unwrap_or_default(),
                        panel_position: self.model.panel_position,
                        ..Default::default()
                    })
                } else {
                    None
                };
            self.repaint |= self.scene != scene || self.presentation != presentation;
            self.scene = scene;
            self.presentation = presentation;
            Ok(())
        })();
        if result.is_err() {
            self.faulted = true;
            self.presentation = None;
        }
        result
    }

    pub fn pointer(
        &mut self,
        event: PointerEvent,
        origin: (i32, i32),
        scale: f32,
    ) -> Result<Option<UiAction>, Error> {
        if self.presentation.is_none() {
            return Ok(None);
        }
        let (kind, x, y, delta) = match event {
            PointerEvent::LeftPress { x, y } => ("press", x, y, 0),
            PointerEvent::LeftRelease { x, y } => ("release", x, y, 0),
            PointerEvent::LeftClick { x, y } => ("click", x, y, 0),
            PointerEvent::Move { x, y } => ("move", x, y, 0),
            PointerEvent::Wheel { x, y, delta } => ("wheel", x, y, delta as i64),
            PointerEvent::Leave => ("leave", 0, 0, 0),
            PointerEvent::Cancel => ("cancel", 0, 0, 0),
        };
        *self.budget.borrow_mut() = 0;
        let model = self.lua.to_value(&self.request_model())?;
        let context = self.lua.to_value(&self.request_context())?;
        let lua_event = self.lua.to_value(&json!({
            "kind": kind,
            "x": (x - origin.0) as f64 / scale as f64,
            "y": (y - origin.1) as f64 / scale as f64,
            "delta": delta,
        }))?;
        let value: Value = self
            .lua
            .globals()
            .get::<Function>("pointer")?
            .call((model, lua_event, context))?;
        let value: JsonValue = self.lua.from_value(value)?;
        let response: LuaPointerResponse = serde_json::from_value(value)?;
        if let Some(frame) = response.frame {
            let scene = convert_frame(&frame, self.max_size, self.model.context.candidates.len())?;
            self.repaint |= self.scene != scene;
            self.scene = scene;
        }
        let action = response.action.or_else(|| {
            matches!(
                event,
                PointerEvent::LeftPress { .. }
                    | PointerEvent::LeftRelease { .. }
                    | PointerEvent::LeftClick { .. }
            )
            .then(|| {
                let (x, y) = match event {
                    PointerEvent::LeftPress { x, y }
                    | PointerEvent::LeftRelease { x, y }
                    | PointerEvent::LeftClick { x, y } => (
                        (x - origin.0) as f64 / scale as f64,
                        (y - origin.1) as f64 / scale as f64,
                    ),
                    _ => unreachable!(),
                };
                self.hit_actions
                    .iter()
                    .rev()
                    .find(|(rect, _)| {
                        x >= rect.x
                            && y >= rect.y
                            && x < rect.x + rect.width
                            && y < rect.y + rect.height
                    })
                    .map(|(_, action)| action.clone())
            })
            .flatten()
        });
        checked_action(action, &self.model)
    }
}

fn normalize_frame_arrays(value: &mut JsonValue) {
    if let JsonValue::Object(object) = value {
        for key in ["nodes", "hits"] {
            if object
                .get(key)
                .is_some_and(|item| item.as_object().is_some_and(|map| map.is_empty()))
            {
                object.insert(key.into(), JsonValue::Array(Vec::new()));
            }
        }
    }
}

impl UiBackend for LuaBackend {
    type Error = Error;

    fn name(&self) -> &str {
        &self.id
    }

    fn update(&mut self, model: &UiModel) -> Result<(), Error> {
        self.model = model.clone();
        self.invoke_render()
    }

    fn take_repaint_request(&mut self) -> bool {
        std::mem::take(&mut self.repaint)
    }
    fn render_scene(&self) -> Option<RenderScene> {
        self.presentation.map(|_| self.scene.clone())
    }
    fn render_presentation(&self) -> Option<RenderPresentation> {
        self.presentation
    }
}

fn checked_action(action: Option<LuaAction>, model: &UiModel) -> Result<Option<UiAction>, Error> {
    match action {
        Some(action) if action.kind == "select" => {
            let index = action.index.ok_or("Lua select action has no index")? as usize;
            if index < model.context.candidates.len() {
                Ok(Some(UiAction::SelectCandidate(index)))
            } else {
                Err("invalid Lua candidate action".into())
            }
        }
        Some(action) if action.kind == "page" => {
            let down = action.down.ok_or("Lua page action has no direction")?;
            let valid = !model.context.candidates.is_empty()
                && if down {
                    model.context.total_pages == 0
                        || model.context.page + 1 < model.context.total_pages
                } else {
                    model.context.page > 0
                };
            if valid {
                Ok(Some(UiAction::ScrollCandidates { down }))
            } else {
                Err("invalid Lua page action".into())
            }
        }
        Some(_) => Err("unknown Lua candidate action".into()),
        None => Ok(None),
    }
}

fn convert_frame(
    frame: &LuaFrame,
    max: (f32, f32),
    candidates: usize,
) -> Result<RenderScene, Error> {
    if !frame.width.is_finite()
        || !frame.height.is_finite()
        || frame.width < 0.0
        || frame.height < 0.0
        || frame.width > max.0 as f64
        || frame.height > max.1 as f64
        || frame.nodes.len() > MAX_NODES
        || frame.hits.len() > MAX_HITS
    {
        return Err("Lua frame exceeds limits".into());
    }
    let mut scene = RenderScene {
        size: Size {
            width: frame.width as f32,
            height: frame.height as f32,
        },
        background: convert_color(frame.background, frame.background_alpha),
        ..Default::default()
    };
    for node in &frame.nodes {
        scene.nodes.push(match node {
            LuaNode::Fill {
                rect,
                color,
                radius,
                alpha,
            } => SceneNode::FillRect {
                rect: convert_rect(*rect)?,
                color: convert_color(*color, *alpha),
                corner_radius: finite(*radius, "Lua corner radius")? as f32,
            },
            LuaNode::Shadow {
                rect,
                color,
                blur,
                offset_x,
                offset_y,
                radius,
                alpha,
            } => SceneNode::Shadow {
                rect: convert_rect(*rect)?,
                color: convert_color(*color, *alpha),
                blur: nonnegative(*blur, "Lua shadow blur")? as f32,
                offset: (
                    finite(*offset_x, "Lua shadow offset")? as f32,
                    finite(*offset_y, "Lua shadow offset")? as f32,
                ),
                corner_radius: finite(*radius, "Lua shadow radius")? as f32,
            },
            LuaNode::Text { rect, text, style } => SceneNode::Text {
                rect: convert_rect(*rect)?,
                text: text.clone(),
                font: FontSpec {
                    family: style.font_face.clone(),
                    point_size: finite(style.font_point, "Lua font size")? as f32,
                    ..Default::default()
                },
                color: convert_color(style.color, style.alpha),
                flow: TextFlowSpec::default(),
                line_spacing: match style.line_height.zip(style.baseline) {
                    Some((height, baseline)) => Some(TextLineSpacing {
                        height: finite(height, "Lua line height")? as f32,
                        baseline: finite(baseline, "Lua baseline")? as f32,
                    }),
                    None => None,
                },
                caret: None,
            },
        });
    }
    for (index, hit) in frame.hits.iter().enumerate() {
        if let Some(action) = &hit.action
            && action.kind == "select"
            && action.index.unwrap_or(u64::MAX) as usize >= candidates
        {
            return Err("invalid Lua hit candidate".into());
        }
        scene.hit_regions.push(HitRegion {
            id: if hit.id.is_empty() {
                index.to_string()
            } else {
                hit.id.clone()
            },
            rect: convert_rect(hit.rect)?,
        });
    }
    Ok(scene)
}

fn convert_rect(value: LuaRect) -> Result<crate::protocol::model::Rect, Error> {
    Ok(crate::protocol::model::Rect {
        x: finite(value.x, "Lua rectangle")? as f32,
        y: finite(value.y, "Lua rectangle")? as f32,
        width: nonnegative(value.width, "Lua rectangle")? as f32,
        height: nonnegative(value.height, "Lua rectangle")? as f32,
    })
}

fn finite(value: f64, message: &str) -> Result<f64, Error> {
    value
        .is_finite()
        .then_some(value)
        .ok_or_else(|| message.into())
}

fn nonnegative(value: f64, message: &str) -> Result<f64, Error> {
    let value = finite(value, message)?;
    (!value.is_sign_negative())
        .then_some(value)
        .ok_or_else(|| message.into())
}

fn opaque_alpha() -> u8 {
    255
}

fn default_shadow_blur() -> f64 {
    12.0
}

fn convert_color(rgb: u32, alpha: u8) -> Color {
    Color {
        red: (rgb >> 16) as u8,
        green: (rgb >> 8) as u8,
        blue: rgb as u8,
        alpha,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::Candidate;
    use std::path::PathBuf;

    #[test]
    fn example_script_renders_model_and_pointer_action() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let plugin = Plugin {
            manifest: toml::from_str(include_str!(
                "../../examples/lua-backends/example.lua/backend.toml"
            ))
            .unwrap(),
            module: root.join("examples/lua-backends/example.lua/backend.lua"),
        };
        let measure: MeasureFn = Rc::new(|_| {
            Ok(super::super::render::TextMetrics {
                width: 20.0,
                height: 20.0,
                baseline: 15.0,
            })
        });
        let settings = plugin.settings(&json!({"font_point": 14})).unwrap();
        let mut backend = LuaBackend::new(plugin, settings, measure).unwrap();
        let mut model = UiModel::default();
        model.context.preedit.value = "abc".into();
        model.context.candidates.push(Candidate {
            label: "1.".into(),
            text: "candidate".into(),
            comment: "note".into(),
            ..Default::default()
        });
        backend.update(&model).unwrap();
        assert!(backend.render_presentation().is_some());
        assert_eq!(backend.scene.background.alpha, 0);
        assert!(backend.scene.nodes.iter().any(|node| matches!(
            node,
            SceneNode::FillRect { rect, color, .. }
                if color.alpha == 168
                    && rect.x == 0.0
                    && rect.y == 0.0
                    && rect.width == backend.scene.size.width
                    && rect.height == backend.scene.size.height
        )));
        assert_eq!(
            backend
                .pointer(
                    PointerEvent::Wheel {
                        x: 0,
                        y: 0,
                        delta: -120
                    },
                    (0, 0),
                    1.0
                )
                .unwrap(),
            Some(UiAction::ScrollCandidates { down: true })
        );
        model.context.candidates.clear();
        backend.update(&model).unwrap();
        assert!(backend.render_presentation().is_some());
        model.context.preedit.value.clear();
        backend.update(&model).unwrap();
        assert!(backend.render_presentation().is_none());
    }
}
