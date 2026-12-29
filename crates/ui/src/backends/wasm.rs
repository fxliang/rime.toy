//! Input-method model/action adapter for the current WASM scene protocol.
use crate::config::registry::Plugin;
use crate::protocol::model::UiModel;
use crate::render::*;
use crate::runtime::wasm::Runtime;
use crate::{PointerEvent, UiAction, UiBackend};
use rime_toy_ui_sdk::{PointerKind, input_method as sdk};
use std::rc::Rc;
type Error = Box<dyn std::error::Error>;

pub struct WasmBackend {
    pub resources: std::collections::HashMap<String, IconResource>,
    id: String,
    pub plugin: Plugin,
    runtime: Runtime,
    settings: serde_json::Value,
    model: UiModel,
    pub dark: bool,
    max_size: (f32, f32),
    repaint: bool,
    faulted: bool,
    recovery_attempted: bool,
    services: Rc<dyn RendererServices>,
    surfaces: Vec<RenderSurface>,
    environment: WindowEnvironment,
}
impl WasmBackend {
    pub fn new(
        plugin: Plugin,
        settings: serde_json::Value,
        services: Rc<dyn RendererServices>,
        platform: Rc<dyn PlatformServices>,
    ) -> Result<Self, Error> {
        let runtime = Runtime::load(
            &std::fs::read(&plugin.module)?,
            services.clone(),
            platform.clone(),
        )?;
        let environment = platform.environment(None)?;
        let mut result = Self {
            resources: plugin.resources()?,
            id: plugin.id(),
            plugin,
            runtime,
            settings,
            model: UiModel::default(),
            dark: false,
            max_size: (1920.0, 1080.0),
            repaint: false,
            faulted: false,
            recovery_attempted: false,
            services,
            surfaces: Vec::new(),
            environment,
        };
        result.invoke()?;
        Ok(result)
    }
    pub fn environment(&mut self, width: f32, height: f32, dark: bool) {
        self.max_size = (width.clamp(1.0, 8192.0), height.clamp(1.0, 8192.0));
        self.dark = dark;
    }
    pub fn set_environment(&mut self, environment: WindowEnvironment) {
        self.environment(
            environment.work_area.width / environment.scale,
            environment.work_area.height / environment.scale,
            self.dark,
        );
        self.environment = environment;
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
    fn request(&self) -> Result<sdk::Request, Error> {
        Ok(sdk::Request {
            model: super::snapshot::snapshot(&self.model)?,
            settings: self.settings.clone(),
            max_width: self.max_size.0,
            max_height: self.max_size.1,
            dark: self.dark,
            environment: self.environment,
        })
    }
    fn invoke(&mut self) -> Result<(), Error> {
        if self.faulted {
            return Err("WASM backend faulted; reload or switch backend".into());
        }
        let result = (|| {
            let output: SceneOutput = self.runtime.call(&self.request()?)?;
            self.apply_graphics(output)?;
            Ok(())
        })();
        if result.is_err() {
            self.presentation_failed();
        }
        result
    }
    fn apply_graphics(&mut self, output: SceneOutput) -> Result<bool, Error> {
        output.validate(
            self.services.capabilities()?,
            self.services.surface_capabilities()?,
        )?;
        let surfaces = if self.model.status.disabled {
            Vec::new()
        } else {
            output.surfaces
        };
        let changed = self.surfaces != surfaces;
        self.surfaces = surfaces;
        Ok(changed)
    }
    fn checked_action(&self, action: Option<sdk::Action>) -> Result<Option<UiAction>, Error> {
        let c = &self.model.context;
        Ok(match action {
            Some(sdk::Action::Select(index)) if (index as usize) < c.candidates.len() => {
                Some(UiAction::SelectCandidate(index as usize))
            }
            Some(sdk::Action::Highlight(index)) if (index as usize) < c.candidates.len() => {
                Some(UiAction::HighlightCandidate(index as usize))
            }
            Some(sdk::Action::Move(down)) if !c.candidates.is_empty() => {
                Some(UiAction::MoveCandidate { down })
            }
            Some(sdk::Action::Page(down))
                if !c.candidates.is_empty()
                    && if down {
                        c.total_pages == 0 || c.page.saturating_add(1) < c.total_pages
                    } else {
                        c.page > 0
                    } =>
            {
                Some(UiAction::ScrollCandidates { down })
            }
            Some(_) => return Err("invalid WASM candidate action".into()),
            None => None,
        })
    }
    #[cfg(test)]
    fn pointer(
        &mut self,
        event: PointerEvent,
        origin: (i32, i32),
        scale: f32,
    ) -> Result<Option<UiAction>, Error> {
        self.pointer_surface(SurfaceId::Main, event, origin, scale)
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
            let (kind, x, y) = match event {
                PointerEvent::LeftPress { x, y } => (PointerKind::Press, x, y),
                PointerEvent::LeftRelease { x, y } => (PointerKind::Release, x, y),
                PointerEvent::LeftClick { x, y } => (PointerKind::Click, x, y),
                PointerEvent::Move { x, y } => (PointerKind::Move, x, y),
                PointerEvent::Wheel { x, y, delta } => (PointerKind::Wheel(delta), x, y),
                PointerEvent::Leave => (PointerKind::Leave, 0, 0),
                PointerEvent::Cancel => (PointerKind::Cancel, 0, 0),
            };
            let request = sdk::PointerRequest {
                event: rime_toy_ui_sdk::PointerEvent {
                    revision: self.model.revision,
                    kind,
                    x: (x as f32 - origin.0 as f32) / scale,
                    y: (y as f32 - origin.1 as f32) / scale,
                },
                surface,
                context: self.request()?,
            };
            let reply: sdk::PointerResponse = self.runtime.pointer(&request)?;
            let action = self.checked_action(reply.action)?;
            if let Some(output) = reply.graphics {
                self.repaint |= self.apply_graphics(output)?;
            }
            Ok(action)
        })();
        if result.is_err() {
            self.presentation_failed();
        }
        result
    }
}
impl UiBackend for WasmBackend {
    type Error = Error;
    fn name(&self) -> &str {
        &self.id
    }
    fn update(&mut self, model: &UiModel) -> Result<(), Error> {
        self.model = model.clone();
        self.invoke()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::wasm::tests::{TestServices, escaped};
    fn output(id: SurfaceId, width: f32) -> SceneOutput {
        SceneOutput {
            surfaces: vec![RenderSurface {
                id,
                scene: RenderScene {
                    size: Size {
                        width,
                        height: 40.0,
                    },
                    ..Default::default()
                },
                presentation: RenderPresentation {
                    size: (width, 40.0),
                    explicit_origin: Some((200, 300)),
                    scale: Some(1.5),
                    ..Default::default()
                },
            }],
        }
    }
    fn module(
        output: &SceneOutput,
        pointer: Option<&sdk::PointerResponse>,
        extra: &str,
        invoke: &str,
    ) -> Vec<u8> {
        let render = serde_json::to_vec(&Ok::<_, String>(output)).unwrap();
        let pointer = pointer
            .map(|reply| {
                let bytes = serde_json::to_vec(&Ok::<_, String>(reply)).unwrap();
                format!(
                    r#"(data (i32.const 8192) "{}")
                (func (export "ui_pointer") (param i32 i32) (result i64) i64.const {})"#,
                    escaped(&bytes),
                    ((bytes.len() as u64) << 32) | 8192
                )
            })
            .unwrap_or_default();
        wat::parse_str(format!(
            r#"(module {extra} (memory (export "memory") 3)
            (data (i32.const 4096) "{}")
            (func (export "ui_abi_version") (result i32) i32.const 2)
            (func (export "ui_alloc") (param i32) (result i32) i32.const 1024)
            (func (export "ui_dealloc") (param i32 i32))
            (func (export "ui_call") (param i32 i32) (result i64) {invoke} i64.const {})
            {pointer})"#,
            escaped(&render),
            ((render.len() as u64) << 32) | 4096
        ))
        .unwrap()
    }
    fn backend(bytes: &[u8]) -> (crate::config::registry::Fixture, WasmBackend) {
        let fixture = crate::config::registry::Fixture::new();
        fixture.package(
            "test",
            include_str!("../../../../examples/wasm-backends/horizontal/backend.toml"),
            bytes,
        );
        let plugin = crate::config::registry::Registry::discover(&fixture.config())
            .unwrap()
            .plugin("wasm:example.horizontal")
            .unwrap();
        let backend = WasmBackend::new(
            plugin,
            serde_json::json!({}),
            Rc::new(TestServices),
            Rc::new(TestServices),
        )
        .unwrap();
        (fixture, backend)
    }
    #[test]
    fn pointer_preserves_unchanged_scenes_and_replaces_window_sets() {
        let first = output(SurfaceId::Main, 200.0);
        let (_fixture, mut view) = backend(&module(
            &first,
            Some(&sdk::PointerResponse::default()),
            "",
            "",
        ));
        for _ in 0..10 {
            assert_eq!(
                view.pointer(PointerEvent::Move { x: 10, y: 10 }, (0, 0), 1.0)
                    .unwrap(),
                None
            );
            assert!(!view.take_repaint_request());
        }
        let changed = output(SurfaceId::Custom(7), 240.0);
        let response = sdk::PointerResponse {
            graphics: Some(changed.clone()),
            action: None,
        };
        let (_fixture, mut view) = backend(&module(&first, Some(&response), "", ""));
        view.pointer(PointerEvent::Move { x: 10, y: 10 }, (0, 0), 1.0)
            .unwrap();
        assert!(view.take_repaint_request());
        assert_eq!(view.render_surfaces(), changed.surfaces);
        view.pointer_surface(
            SurfaceId::Custom(7),
            PointerEvent::Move { x: 10, y: 10 },
            (0, 0),
            1.0,
        )
        .unwrap();
        assert!(!view.take_repaint_request());
    }
    #[test]
    fn invalid_actions_scenes_and_pointer_exports_are_rejected() {
        for response in [
            sdk::PointerResponse {
                action: Some(sdk::Action::Select(0)),
                graphics: None,
            },
            sdk::PointerResponse {
                action: None,
                graphics: Some(output(SurfaceId::Main, 9000.0)),
            },
        ] {
            let (_fixture, mut view) = backend(&module(
                &output(SurfaceId::Main, 200.0),
                Some(&response),
                "",
                "",
            ));
            assert!(
                view.pointer(PointerEvent::Move { x: 10, y: 10 }, (0, 0), 1.0)
                    .is_err()
            );
            assert!(view.render_scene().is_none());
            assert!(view.update(&UiModel::default()).is_err());
            assert!(view.take_recovery_request());
            assert!(!view.take_recovery_request());
        }
        assert!(
            crate::runtime::wasm::tests::load(&module(&SceneOutput::default(), None, "", ""))
                .is_err()
        );
        let mut model = UiModel::default();
        model.context.candidates.push(Default::default());
        let (_fixture, mut view) = backend(&module(
            &output(SurfaceId::Main, 200.0),
            Some(&sdk::PointerResponse::default()),
            "",
            "",
        ));
        view.model = model;
        assert_eq!(
            view.checked_action(Some(sdk::Action::Highlight(0)))
                .unwrap(),
            Some(UiAction::HighlightCandidate(0))
        );
        assert!(view.checked_action(Some(sdk::Action::Select(1))).is_err());
    }
    #[test]
    fn full_scene_services_preserve_fonts_layout_and_multiple_surfaces() {
        let mut first = output(SurfaceId::Custom(1), 80.0);
        first.surfaces[0].scene.nodes = vec![SceneNode::Clip {
            rect: Rect {
                width: 80.0,
                height: 40.0,
                ..Default::default()
            },
            children: vec![SceneNode::Text {
                rect: Rect {
                    width: 80.0,
                    height: 40.0,
                    ..Default::default()
                },
                text: "ABC".into(),
                font: FontSpec {
                    weight: 700,
                    italic: true,
                    ..Default::default()
                },
                color: Color::TRANSPARENT,
                flow: Default::default(),
                line_spacing: Some(TextLineSpacing {
                    height: 30.0,
                    baseline: 20.0,
                }),
                caret: Some(TextCaret {
                    position: 2,
                    color: Color::TRANSPARENT,
                }),
            }],
        }];
        first
            .surfaces
            .extend(output(SurfaceId::Custom(2), 120.0).surfaces);
        let mut changed = output(SurfaceId::Custom(2), 160.0);
        changed
            .surfaces
            .extend(output(SurfaceId::Custom(3), 40.0).surfaces);
        let requests = [
            rime_toy_ui_sdk::services::ServiceRequest::Capabilities,
            rime_toy_ui_sdk::services::ServiceRequest::SurfaceCapabilities,
            rime_toy_ui_sdk::services::ServiceRequest::Environment(None),
            rime_toy_ui_sdk::services::ServiceRequest::MeasureLayout(TextLayoutRequest {
                text: "ABC".into(),
                ..Default::default()
            }),
        ];
        let mut extra = String::from(
            r#"(import "rime_ui_v2" "service" (func $service (param i32 i32 i32 i32) (result i32)))"#,
        );
        let mut invoke = String::new();
        for (index, request) in requests.iter().enumerate() {
            let bytes = serde_json::to_vec(request).unwrap();
            let offset = 16384 + index * 2048;
            extra.push_str(&format!(
                r#"(data (i32.const {offset}) "{}")"#,
                escaped(&bytes)
            ));
            invoke.push_str(&format!("i32.const {offset} i32.const {} i32.const 32768 i32.const 65536 call $service i32.const 0 i32.lt_s if unreachable end ",bytes.len()));
        }
        let reply = sdk::PointerResponse {
            graphics: Some(changed.clone()),
            action: None,
        };
        let (_fixture, mut view) = backend(&module(&first, Some(&reply), &extra, &invoke));
        assert_eq!(view.render_surfaces(), first.surfaces);
        view.pointer_surface(
            SurfaceId::Custom(2),
            PointerEvent::Move { x: 201, y: 301 },
            (200, 300),
            1.5,
        )
        .unwrap();
        assert_eq!(view.render_surfaces(), changed.surfaces);
        let request = view.request().unwrap();
        assert!(request.model.get("context").is_some());
        assert!(request.model.get("snapshot").is_none());
    }
    #[test]
    fn service_calls_are_bounded_and_reset_per_exchange() {
        let extra = r#"(import "rime_ui_v2" "service" (func $s (param i32 i32 i32 i32) (result i32)))
            (data (i32.const 16384) "{\"service\":\"capabilities\"}")"#;
        // A guest must observe a rejection for its 513th call.
        let invoke = r#"(local $n i32) (local $result i32) i32.const 0 local.set $n
            (loop $again
                i32.const 16384 i32.const 26 i32.const 32768 i32.const 65536 call $s
                local.set $result
                local.get $n i32.const 512 i32.lt_u
                if local.get $result i32.const 0 i32.lt_s if unreachable end
                else local.get $result i32.const -1 i32.ne if unreachable end end
                local.get $n i32.const 1 i32.add local.tee $n i32.const 513 i32.lt_u br_if $again)"#;
        let bytes = module(
            &SceneOutput::default(),
            Some(&sdk::PointerResponse::default()),
            extra,
            invoke,
        );
        let mut runtime = crate::runtime::wasm::tests::load(&bytes).unwrap();
        for _ in 0..2 {
            runtime
                .call::<_, SceneOutput>(&serde_json::json!({}))
                .unwrap();
        }
    }
}
