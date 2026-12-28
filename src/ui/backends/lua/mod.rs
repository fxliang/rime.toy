//! Input-method data/actions for a Lua backend; graphics use the shared scene contract.
use crate::protocol::model::UiModel;
use crate::ui::environment::{PlatformServices, WindowEnvironment};
use crate::ui::lua::LuaRuntime;
use crate::ui::registry::Plugin;
use crate::ui::render::{
    RenderPresentation, RenderScene, RenderSurface, RendererServices, SceneOutput, SurfaceId,
};
use crate::ui::{PointerEvent, UiAction, UiBackend};
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};
use std::rc::Rc;

type Error = Box<dyn std::error::Error>;
pub type EnvironmentFn =
    Rc<dyn Fn(Option<crate::protocol::model::Rect>) -> Result<WindowEnvironment, String>>;

struct ScriptPlatform(EnvironmentFn);
impl PlatformServices for ScriptPlatform {
    fn environment(
        &self,
        reference: Option<crate::protocol::model::Rect>,
    ) -> Result<WindowEnvironment, String> {
        (self.0)(reference)
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Select { index: usize },
    Highlight { index: usize },
    Page { down: bool },
    Move { down: bool },
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PointerResponse {
    #[serde(default)]
    graphics: Option<SceneOutput>,
    #[serde(default)]
    action: Option<Action>,
}

pub struct LuaBackend {
    pub resources: std::collections::HashMap<String, crate::ui::render::IconResource>,
    id: String,
    runtime: LuaRuntime,
    settings: JsonValue,
    services: Rc<dyn RendererServices>,
    model: UiModel,
    surfaces: Vec<RenderSurface>,
    pub dark: bool,
    max_size: (f32, f32),
    repaint: bool,
    faulted: bool,
    recovery_attempted: bool,
    environment_provider: EnvironmentFn,
    environment_snapshot: WindowEnvironment,
}

impl LuaBackend {
    pub fn new(
        plugin: Plugin,
        settings: JsonValue,
        services: Rc<dyn RendererServices>,
        environment_provider: EnvironmentFn,
    ) -> Result<Self, Error> {
        let runtime = LuaRuntime::load_with_platform(
            &plugin.module,
            Rc::clone(&services),
            Rc::new(ScriptPlatform(environment_provider.clone())),
        )?;
        let environment_snapshot = environment_provider(None)?;
        let mut result = Self {
            resources: plugin.resources()?,
            id: plugin.id(),
            runtime,
            settings,
            services,
            model: UiModel::default(),
            surfaces: Vec::new(),
            dark: false,
            max_size: (1920.0, 1080.0),
            repaint: false,
            faulted: false,
            recovery_attempted: false,
            environment_provider,
            environment_snapshot,
        };
        result.invoke_render()?;
        Ok(result)
    }
    pub fn environment(&mut self, width: f32, height: f32, dark: bool) {
        self.max_size = (width.clamp(1.0, 8192.0), height.clamp(1.0, 8192.0));
        self.dark = dark;
    }
    pub fn environment_scale(&self) -> f32 {
        self.environment_snapshot.scale
    }
    pub fn take_recovery_request(&mut self) -> bool {
        let pending = self.faulted && !self.recovery_attempted;
        self.recovery_attempted |= pending;
        pending
    }
    pub fn presentation_failed(&mut self) {
        self.faulted = true;
        self.surfaces.clear();
    }
    fn request_model(&self) -> Result<JsonValue, Error> {
        Ok(super::snapshot::snapshot(&self.model)?)
    }
    fn request_context(&self) -> Result<JsonValue, Error> {
        let env = self.environment_snapshot;
        if !env.scale.is_finite() || env.scale <= 0.0 {
            return Err("invalid environment scale".into());
        }
        Ok(
            json!({"max_width":self.max_size.0.min(env.work_area.width/env.scale),
            "max_height":self.max_size.1.min(env.work_area.height/env.scale),
            "dark":self.dark,"settings":self.settings,"environment":env}),
        )
    }
    fn invoke_render(&mut self) -> Result<(), Error> {
        if self.faulted {
            return Err("Lua backend faulted; reload or switch backend".into());
        }
        // Secure-desktop transitions can temporarily deny cursor/monitor
        // queries. They are platform failures, not a broken script: leave the
        // controller dirty so the next refresh can retry the selected backend.
        self.environment_snapshot = match (self.environment_provider)(self.model.input_position) {
            Ok(environment) => environment,
            Err(error) => {
                self.surfaces.clear();
                crate::startup::event(format_args!(
                    "UI ENVIRONMENT UNAVAILABLE backend={} retryable=true error={error}",
                    self.id
                ));
                return Err(error.into());
            }
        };
        let result = (|| {
            let mut value = self
                .runtime
                .render(&self.request_model()?, &self.request_context()?)?;
            normalize_scene_arrays(&mut value);
            self.apply_output(serde_json::from_value(value)?)
        })();
        if result.is_err() {
            self.presentation_failed();
        }
        result
    }
    fn apply_output(&mut self, output: SceneOutput) -> Result<(), Error> {
        output.validate(
            self.services.capabilities()?,
            self.services.surface_capabilities()?,
        )?;
        let surfaces = if self.model.status.disabled {
            Vec::new()
        } else {
            output.surfaces
        };
        self.repaint |= self.surfaces != surfaces;
        self.surfaces = surfaces;
        Ok(())
    }
    #[cfg(test)]
    fn pointer(
        &mut self,
        event: PointerEvent,
        origin: (i32, i32),
        scale: f32,
    ) -> Result<Option<UiAction>, Error> {
        let surface = self.surfaces.first().map(|s| s.id).unwrap_or_default();
        self.pointer_surface(surface, event, origin, scale)
    }
    pub fn pointer_surface(
        &mut self,
        surface: SurfaceId,
        event: PointerEvent,
        origin: (i32, i32),
        scale: f32,
    ) -> Result<Option<UiAction>, Error> {
        if !self.surfaces.iter().any(|s| s.id == surface) {
            return Ok(None);
        }
        let result = (|| {
            if !scale.is_finite() || scale <= 0.0 {
                return Err("invalid pointer scale".into());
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
            let event = json!({"kind":kind,"surface":surface,
                "x":(x as f64-origin.0 as f64)/scale as f64,"y":(y as f64-origin.1 as f64)/scale as f64,"delta":delta});
            let mut value =
                self.runtime
                    .pointer(&self.request_model()?, &event, &self.request_context()?)?;
            normalize_scene_arrays(&mut value);
            let response: PointerResponse = serde_json::from_value(value)?;
            let action = checked_action(response.action, &self.model)?;
            if let Some(graphics) = response.graphics {
                self.apply_output(graphics)?;
            }
            Ok(action)
        })();
        if result.is_err() {
            self.presentation_failed();
        }
        result
    }
}

// Lua's empty table has no sequence identity. Normalize only common scene arrays,
// never model data or an arbitrary payload interpreted by the runtime.
fn normalize_scene_arrays(value: &mut JsonValue) {
    if let JsonValue::Object(object) = value {
        for key in ["nodes", "children", "surfaces", "hit_regions", "faces"] {
            if object
                .get(key)
                .is_some_and(|v| v.as_object().is_some_and(|m| m.is_empty()))
            {
                object.insert(key.into(), JsonValue::Array(Vec::new()));
            }
        }
        for value in object.values_mut() {
            normalize_scene_arrays(value);
        }
    } else if let JsonValue::Array(values) = value {
        for value in values {
            normalize_scene_arrays(value);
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
        self.surfaces.first().map(|s| s.scene.clone())
    }
    fn render_presentation(&self) -> Option<RenderPresentation> {
        self.surfaces.first().map(|s| s.presentation)
    }
    fn render_surfaces(&self) -> Vec<RenderSurface> {
        self.surfaces.clone()
    }
}
fn checked_action(action: Option<Action>, model: &UiModel) -> Result<Option<UiAction>, Error> {
    let context = &model.context;
    Ok(match action {
        Some(Action::Select { index }) if index < context.candidates.len() => {
            Some(UiAction::SelectCandidate(index))
        }
        Some(Action::Highlight { index }) if index < context.candidates.len() => {
            Some(UiAction::HighlightCandidate(index))
        }
        Some(Action::Move { down }) if !context.candidates.is_empty() => {
            Some(UiAction::MoveCandidate { down })
        }
        Some(Action::Page { down })
            if !context.candidates.is_empty()
                && if down {
                    context.total_pages == 0 || context.page.saturating_add(1) < context.total_pages
                } else {
                    context.page > 0
                } =>
        {
            Some(UiAction::ScrollCandidates { down })
        }
        Some(_) => return Err("invalid Lua candidate action".into()),
        None => None,
    })
}

#[cfg(test)]
mod tests;
