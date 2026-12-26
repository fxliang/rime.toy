//! Bounded WASM layout execution; native rendering stays in the UI shell.
use super::registry::Plugin;
use super::render::*;
use super::{PointerEvent, UiAction, UiBackend};
use crate::protocol::model::UiModel;
use rime_toy_ui_sdk as sdk;
use std::{collections::HashMap, rc::Rc};
use wasmi::{
    Caller, Config, Engine, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
    TypedFunc,
};

type Error = Box<dyn std::error::Error>;
const FUEL: u64 = 5_000_000;
pub type MeasureFn = Rc<dyn Fn(&TextMeasure) -> Result<TextMetrics, String>>;

struct State {
    limits: StoreLimits,
    measure: MeasureFn,
    measurements: usize,
    measure_cache: HashMap<Vec<u8>, TextMetrics>,
    cache_bytes: usize,
}

pub struct Runtime {
    store: Store<State>,
    memory: Memory,
    alloc: TypedFunc<u32, u32>,
    free: TypedFunc<(u32, u32), ()>,
    call: TypedFunc<(u32, u32), u64>,
    pointer: TypedFunc<(u32, u32), u64>,
    input: Vec<u8>,
    output: Vec<u8>,
}

impl Runtime {
    pub fn load(bytes: &[u8], measure: MeasureFn) -> Result<Self, Error> {
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("WASM module too large".into());
        }
        let mut config = Config::default();
        config.consume_fuel(true);
        config.enforced_limits(wasmi::EnforcedLimits::strict());
        config.set_max_recursion_depth(256);
        config.set_max_stack_height(1024 * 1024);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, bytes)?;
        let mut store = Store::new(
            &engine,
            State {
                limits: StoreLimitsBuilder::new()
                    .memory_size(16 * 1024 * 1024)
                    .table_elements(1024)
                    .instances(1)
                    .memories(1)
                    .tables(1)
                    .build(),
                measure,
                measurements: 0,
                measure_cache: HashMap::new(),
                cache_bytes: 0,
            },
        );
        store.limiter(|state| &mut state.limits);
        store.set_fuel(FUEL)?;
        let mut linker = Linker::new(&engine);
        linker.func_wrap(
            "rime_ui_v1",
            "measure_text",
            |mut caller: Caller<'_, State>, ptr: u32, len: u32, output: u32| -> i32 {
                let result = (|| -> Result<(), Error> {
                    if len > 65536 || caller.data().measurements >= 512 {
                        return Err("measurement limit".into());
                    }
                    caller.data_mut().measurements += 1;
                    let memory = caller
                        .get_export("memory")
                        .and_then(|e| e.into_memory())
                        .ok_or("missing memory")?;
                    let mut input = vec![0u8; len as usize];
                    memory.read(&caller, ptr as usize, &mut input)?;
                    let metrics = if let Some(metrics) = caller.data().measure_cache.get(&input) {
                        *metrics
                    } else {
                        let request: sdk::Measure = serde_json::from_slice(&input)?;
                        validate_style(&request.style)?;
                        let metrics = (caller.data().measure)(&TextMeasure {
                            text: request.text,
                            font: font(&request.style),
                            max_width: None,
                        })
                        .map_err(|e| -> Error { e.into() })?;
                        if [metrics.width, metrics.height, metrics.baseline]
                            .iter()
                            .any(|v| !v.is_finite())
                        {
                            return Err("invalid native text metrics".into());
                        }
                        let state = caller.data_mut();
                        if state.measure_cache.len() >= 256
                            || state.cache_bytes + input.len() > 256 * 1024
                        {
                            state.measure_cache.clear();
                            state.cache_bytes = 0;
                        }
                        state.cache_bytes += input.len();
                        state.measure_cache.insert(input, metrics);
                        metrics
                    };
                    let mut result = [0u8; 12];
                    for (chunk, value) in result.chunks_exact_mut(4).zip([
                        metrics.width,
                        metrics.height,
                        metrics.baseline,
                    ]) {
                        if !value.is_finite() {
                            return Err("invalid native text metrics".into());
                        }
                        chunk.copy_from_slice(&value.to_le_bytes());
                    }
                    memory.write(&mut caller, output as usize, &result)?;
                    Ok(())
                })();
                if result.is_ok() { 0 } else { -1 }
            },
        )?;
        let instance = linker.instantiate_and_start(&mut store, &module)?;
        let abi = instance
            .get_typed_func::<(), u32>(&store, "ui_abi_version")?
            .call(&mut store, ())?;
        if abi != sdk::ABI_VERSION {
            return Err("unsupported exported WASM ABI".into());
        }
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or("missing exported memory")?;
        let alloc = instance.get_typed_func(&store, "ui_alloc")?;
        let free = instance.get_typed_func(&store, "ui_dealloc")?;
        let call = instance.get_typed_func(&store, "ui_call")?;
        let pointer = instance.get_typed_func(&store, "ui_pointer")?;
        Ok(Self {
            store,
            memory,
            alloc,
            free,
            call,
            pointer,
            input: Vec::new(),
            output: Vec::new(),
        })
    }

    pub fn call(&mut self, request: &sdk::Request) -> Result<sdk::Frame, Error> {
        self.exchange(request, self.call)
    }

    pub fn pointer(
        &mut self,
        request: &sdk::PointerRequest,
    ) -> Result<sdk::PointerResponse, Error> {
        self.exchange(request, self.pointer)
    }

    pub fn clear_measure_cache(&mut self) {
        self.store.data_mut().measure_cache.clear();
        self.store.data_mut().cache_bytes = 0;
    }

    fn exchange<I: serde::Serialize, O: serde::de::DeserializeOwned>(
        &mut self,
        request: &I,
        call: TypedFunc<(u32, u32), u64>,
    ) -> Result<O, Error> {
        self.input.clear();
        serde_json::to_writer(&mut self.input, request)?;
        if self.input.len() > sdk::MAX_MESSAGE {
            return Err("WASM request too large".into());
        }
        self.store.set_fuel(FUEL)?;
        self.store.data_mut().measurements = 0;
        let ptr = self.alloc.call(&mut self.store, self.input.len() as u32)?;
        if ptr == 0 {
            return Err("WASM input allocation failed".into());
        }
        self.memory
            .write(&mut self.store, ptr as usize, &self.input)?;
        let packed = call.call(&mut self.store, (ptr, self.input.len() as u32))?;
        let (reply, len) = (packed as u32, (packed >> 32) as u32);
        if reply == 0 || len as usize > sdk::MAX_MESSAGE {
            return Err("invalid WASM reply buffer".into());
        }
        self.output.resize(len as usize, 0);
        self.memory
            .read(&self.store, reply as usize, &mut self.output)?;
        self.free
            .call(&mut self.store, (ptr, self.input.len() as u32))?;
        self.free.call(&mut self.store, (reply, len))?;
        let result: Result<O, String> = serde_json::from_slice(&self.output)?;
        result.map_err(Into::into)
    }
}

pub struct WasmBackend {
    id: String,
    pub plugin: Plugin,
    runtime: Runtime,
    settings: serde_json::Value,
    model: UiModel,
    scene: RenderScene,
    presentation: Option<RenderPresentation>,
    pub dark: bool,
    max_size: (f32, f32),
    repaint: bool,
    faulted: bool,
}

impl WasmBackend {
    pub fn new(
        plugin: Plugin,
        settings: serde_json::Value,
        measure: MeasureFn,
    ) -> Result<Self, Error> {
        let runtime = Runtime::load(&std::fs::read(&plugin.module)?, measure)?;
        let mut result = Self {
            id: plugin.id(),
            plugin,
            runtime,
            settings,
            model: UiModel::default(),
            scene: Default::default(),
            presentation: None,
            dark: false,
            max_size: (1920.0, 1080.0),
            repaint: false,
            faulted: false,
        };
        result.invoke()?;
        Ok(result)
    }

    pub fn environment(&mut self, width: f32, height: f32, dark: bool) {
        let max_size = (width.max(1.0).min(8192.0), height.max(1.0).min(8192.0));
        if self.max_size != max_size {
            self.runtime.clear_measure_cache();
        }
        self.max_size = max_size;
        self.dark = dark;
    }

    fn invoke(&mut self) -> Result<(), Error> {
        if self.faulted {
            return Err("WASM backend faulted; reload or switch backend".into());
        }
        let result = (|| -> Result<_, Error> {
            let context = &self.model.context;
            let frame = self.runtime.call(&sdk::Request {
                model: sdk::Model {
                    revision: self.model.revision,
                    preedit: context.preedit.value.clone(),
                    auxiliary: context.auxiliary.value.clone(),
                    candidates: context
                        .candidates
                        .iter()
                        .map(|c| sdk::Candidate {
                            label: c.label.clone(),
                            text: c.text.clone(),
                            comment: c.comment.clone(),
                        })
                        .collect(),
                    highlighted: context.highlighted as u32,
                    page: context.page as u32,
                    total_pages: context.total_pages as u32,
                    disabled: self.model.status.disabled,
                },
                settings: self.settings.clone(),
                max_width: self.max_size.0,
                max_height: self.max_size.1,
                dark: self.dark,
            })?;
            self.apply_frame(&frame)?;
            Ok(())
        })();
        if result.is_err() {
            self.faulted = true;
            self.presentation = None;
        }
        result
    }

    fn checked_action(&self, action: Option<sdk::Action>) -> Result<Option<UiAction>, Error> {
        let context = &self.model.context;
        match action {
            Some(sdk::Action::Select(index)) if (index as usize) < context.candidates.len() => {
                Ok(Some(UiAction::SelectCandidate(index as usize)))
            }
            Some(sdk::Action::Page(down))
                if !context.candidates.is_empty()
                    && (if down {
                        context.total_pages == 0 || context.page + 1 < context.total_pages
                    } else {
                        context.page > 0
                    }) =>
            {
                Ok(Some(UiAction::ScrollCandidates { down }))
            }
            Some(_) => Err("invalid WASM candidate action".into()),
            None => Ok(None),
        }
    }

    fn apply_frame(&mut self, frame: &sdk::Frame) -> Result<bool, Error> {
        let scene = scene(frame, self.max_size, self.model.context.candidates.len())?;
        let presentation = if frame.width > 0.0 && frame.height > 0.0 && !self.model.status.disabled
        {
            Some(RenderPresentation {
                size: (frame.width, frame.height),
                input_position: self.model.input_position.unwrap_or_default(),
                panel_position: self.model.panel_position,
                ..Default::default()
            })
        } else {
            None
        };
        let changed = self.scene != scene || self.presentation != presentation;
        self.scene = scene;
        self.presentation = presentation;
        Ok(changed)
    }

    pub fn pointer(
        &mut self,
        event: PointerEvent,
        origin: (i32, i32),
        scale: f32,
    ) -> Result<Option<UiAction>, Error> {
        let (kind, x, y) = match event {
            PointerEvent::LeftPress { x, y } => (sdk::PointerKind::Press, x, y),
            PointerEvent::LeftRelease { x, y } => (sdk::PointerKind::Release, x, y),
            PointerEvent::LeftClick { x, y } => (sdk::PointerKind::Click, x, y),
            PointerEvent::Move { x, y } => (sdk::PointerKind::Move, x, y),
            PointerEvent::Wheel { x, y, delta } => (sdk::PointerKind::Wheel(delta), x, y),
            PointerEvent::Leave => (sdk::PointerKind::Leave, 0, 0),
            PointerEvent::Cancel => (sdk::PointerKind::Cancel, 0, 0),
        };
        if self.presentation.is_none() {
            return Ok(None);
        }
        let request = sdk::PointerRequest {
            revision: self.model.revision,
            kind,
            x: (x as f32 - origin.0 as f32) / scale,
            y: (y as f32 - origin.1 as f32) / scale,
        };
        let result = (|| -> Result<_, Error> {
            let reply = self.runtime.pointer(&request)?;
            let action = self.checked_action(reply.action)?;
            if let Some(frame) = reply.frame {
                let changed = self.apply_frame(&frame)?;
                self.repaint |= changed;
            }
            Ok(action)
        })();
        if result.is_err() {
            self.faulted = true;
            self.presentation = None;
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
        self.presentation.map(|_| self.scene.clone())
    }
    fn render_presentation(&self) -> Option<RenderPresentation> {
        self.presentation
    }
}

fn validate_style(style: &sdk::TextStyle) -> Result<(), Error> {
    if style.font_face.is_empty()
        || style.font_face.len() > 256
        || style.font_face.contains('\0')
        || !style.font_point.is_finite()
        || !(6.0..=72.0).contains(&style.font_point)
    {
        return Err("invalid WASM text style".into());
    }
    Ok(())
}
fn font(style: &sdk::TextStyle) -> FontSpec {
    FontSpec {
        family: style.font_face.clone(),
        point_size: style.font_point,
        ..Default::default()
    }
}
fn color(rgb: u32) -> Color {
    Color {
        red: (rgb >> 16) as u8,
        green: (rgb >> 8) as u8,
        blue: rgb as u8,
        alpha: 255,
    }
}
fn rect(rect: sdk::Rect) -> crate::protocol::model::Rect {
    crate::protocol::model::Rect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}
fn scene(frame: &sdk::Frame, max: (f32, f32), candidates: usize) -> Result<RenderScene, Error> {
    if !frame.width.is_finite()
        || !frame.height.is_finite()
        || frame.width < 0.0
        || frame.height < 0.0
        || frame.width > max.0
        || frame.height > max.1
        || frame.nodes.len() > 2048
        || frame.hits.len() > 256
    {
        return Err("WASM frame exceeds limits".into());
    }
    let mut scene = RenderScene {
        size: Size {
            width: frame.width,
            height: frame.height,
        },
        background: color(frame.background),
        ..Default::default()
    };
    for node in &frame.nodes {
        scene.nodes.push(match node {
            sdk::Node::Rect {
                rect: bounds,
                color: rgb,
                radius,
            } => SceneNode::FillRect {
                rect: rect(*bounds),
                color: color(*rgb),
                corner_radius: *radius,
            },
            sdk::Node::Text {
                rect: bounds,
                text,
                style,
                color: rgb,
            } => {
                validate_style(style)?;
                if text.len() > 65536 {
                    return Err("WASM text exceeds limits".into());
                }
                SceneNode::Text {
                    rect: rect(*bounds),
                    text: text.clone(),
                    font: font(style),
                    color: color(*rgb),
                    flow: Default::default(),
                    line_spacing: None,
                    caret: None,
                }
            }
        });
    }
    for (index, hit) in frame.hits.iter().enumerate() {
        if let sdk::Action::Select(i) = hit.action
            && i as usize >= candidates
        {
            return Err("invalid WASM hit candidate".into());
        }
        scene.hit_regions.push(HitRegion {
            id: index.to_string(),
            rect: rect(hit.rect),
        });
    }
    scene.validate(RendererCapabilities::default())?;
    let bounded = |r: &crate::protocol::model::Rect| {
        r.x.abs() <= 8192.0 && r.y.abs() <= 8192.0 && r.width <= 8192.0 && r.height <= 8192.0
    };
    if scene.nodes.iter().any(|n| match n {
        SceneNode::FillRect { rect, .. } | SceneNode::Text { rect, .. } => !bounded(rect),
        _ => false,
    }) || scene.hit_regions.iter().any(|hit| !bounded(&hit.rect))
    {
        return Err("WASM geometry exceeds limits".into());
    }
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn escaped(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("\\{byte:02x}")).collect()
    }

    fn frame_module(pointer_reply: Option<&sdk::PointerResponse>) -> Vec<u8> {
        let frame = sdk::Frame {
            width: 200.0,
            height: 40.0,
            ..Default::default()
        };
        let reply = serde_json::to_vec(&Ok::<_, String>(frame)).unwrap();
        let mut extra = String::new();
        if let Some(pointer) = pointer_reply {
            let bytes = serde_json::to_vec(&Ok::<_, String>(pointer)).unwrap();
            extra = format!(
                r#"(data (i32.const 8192) "{}")
                (func (export "ui_pointer") (param i32 i32) (result i64) i64.const {})"#,
                escaped(&bytes),
                ((bytes.len() as u64) << 32) | 8192
            );
        }
        wat::parse_str(format!(
            r#"(module
            (memory (export "memory") 1)
            (data (i32.const 4096) "{}")
            (func (export "ui_abi_version") (result i32) i32.const 1)
            (func (export "ui_alloc") (param i32) (result i32) i32.const 1024)
            (func (export "ui_dealloc") (param i32 i32))
            (func (export "ui_call") (param i32 i32) (result i64) i64.const {})
            {extra}
        )"#,
            escaped(&reply),
            ((reply.len() as u64) << 32) | 4096
        ))
        .unwrap()
    }

    fn backend(bytes: &[u8]) -> (super::super::registry::Fixture, WasmBackend) {
        let fixture = super::super::registry::Fixture::new();
        fixture.package(
            "test",
            include_str!("../../examples/wasm-backends/horizontal/backend.toml"),
            bytes,
        );
        let plugin = super::super::registry::Registry::discover(&fixture.config())
            .unwrap()
            .plugin("wasm:example.horizontal")
            .unwrap();
        let backend = WasmBackend::new(plugin, serde_json::json!({}), measure()).unwrap();
        (fixture, backend)
    }

    #[test]
    fn pointer_plugins_skip_unchanged_scenes() {
        let bytes = frame_module(Some(&sdk::PointerResponse::default()));
        let (_fixture, mut view) = backend(&bytes);
        for _ in 0..10 {
            assert_eq!(
                view.pointer(PointerEvent::Move { x: 10, y: 10 }, (0, 0), 1.0)
                    .unwrap(),
                None
            );
            assert!(!view.take_repaint_request());
        }
        assert!(view.render_presentation().is_some());
        let bytes = frame_module(Some(&sdk::PointerResponse {
            frame: Some(sdk::Frame {
                width: 240.0,
                height: 40.0,
                ..Default::default()
            }),
            action: None,
        }));
        let (_fixture, mut backend) = backend(&bytes);
        backend
            .pointer(PointerEvent::Move { x: 10, y: 10 }, (0, 0), 1.0)
            .unwrap();
        assert!(backend.take_repaint_request());
        assert_eq!(backend.render_presentation().unwrap().size.0, 240.0);
        backend
            .pointer(PointerEvent::Move { x: 10, y: 10 }, (0, 0), 1.0)
            .unwrap();
        assert!(!backend.take_repaint_request());
    }

    #[test]
    fn pointer_rejects_invalid_actions_frames_and_export_types() {
        for response in [
            sdk::PointerResponse {
                action: Some(sdk::Action::Select(0)),
                frame: None,
            },
            sdk::PointerResponse {
                action: None,
                frame: Some(sdk::Frame {
                    width: 9000.0,
                    ..Default::default()
                }),
            },
        ] {
            let (_fixture, mut backend) = backend(&frame_module(Some(&response)));
            assert!(
                backend
                    .pointer(PointerEvent::Move { x: 10, y: 10 }, (0, 0), 1.0)
                    .is_err()
            );
            assert!(backend.render_presentation().is_none());
            assert!(backend.update(&UiModel::default()).is_err());
        }
        let wat = r#"(module (memory (export "memory") 1)
            (func (export "ui_abi_version") (result i32) i32.const 1)
            (func (export "ui_alloc") (param i32) (result i32) i32.const 1024)
            (func (export "ui_dealloc") (param i32 i32))
            (func (export "ui_call") (param i32 i32) (result i64) i64.const 0)
            (func (export "ui_pointer") (result i32) i32.const 0))"#;
        assert!(Runtime::load(&wat::parse_str(wat).unwrap(), measure()).is_err());
        assert!(Runtime::load(&frame_module(None), measure()).is_err());
    }

    #[test]
    fn measurement_cache_includes_style_and_can_be_invalidated() {
        let first = serde_json::to_vec(&sdk::Measure {
            text: "中文".into(),
            style: sdk::TextStyle {
                font_face: "Microsoft YaHei UI".into(),
                font_point: 14.0,
            },
        })
        .unwrap();
        let second = serde_json::to_vec(&sdk::Measure {
            text: "中文".into(),
            style: sdk::TextStyle {
                font_face: "Microsoft YaHei UI".into(),
                font_point: 18.0,
            },
        })
        .unwrap();
        let reply = serde_json::to_vec(&Ok::<_, String>(sdk::Frame::default())).unwrap();
        let bytes = wat::parse_str(format!(
            r#"(module
            (import "rime_ui_v1" "measure_text" (func $measure (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 2048) "{}") (data (i32.const 3072) "{}")
            (data (i32.const 4096) "{}")
            (func (export "ui_abi_version") (result i32) i32.const 1)
            (func (export "ui_alloc") (param i32) (result i32) i32.const 1024)
            (func (export "ui_dealloc") (param i32 i32))
            (func (export "ui_pointer") (param i32 i32) (result i64) i64.const 0)
            (func (export "ui_call") (param i32 i32) (result i64)
                i32.const 2048 i32.const {} i32.const 512 call $measure drop
                i32.const 3072 i32.const {} i32.const 512 call $measure drop
                i64.const {})
        )"#,
            escaped(&first),
            escaped(&second),
            escaped(&reply),
            first.len(),
            second.len(),
            ((reply.len() as u64) << 32) | 4096
        ))
        .unwrap();
        let calls = Rc::new(std::cell::Cell::new(0));
        let counter = calls.clone();
        let mut runtime = Runtime::load(
            &bytes,
            Rc::new(move |_| {
                counter.set(counter.get() + 1);
                Ok(TextMetrics {
                    width: 10.0,
                    height: 20.0,
                    baseline: 15.0,
                })
            }),
        )
        .unwrap();
        for _ in 0..3 {
            runtime.call(&request()).unwrap();
        }
        assert_eq!(calls.get(), 2);
        runtime.clear_measure_cache();
        runtime.call(&request()).unwrap();
        assert_eq!(calls.get(), 4);
    }

    fn request() -> sdk::Request {
        sdk::Request {
            model: Default::default(),
            settings: serde_json::json!({}),
            max_width: 800.0,
            max_height: 600.0,
            dark: false,
        }
    }
    fn measure() -> MeasureFn {
        Rc::new(|_| {
            Ok(TextMetrics {
                width: 10.0,
                height: 20.0,
                baseline: 15.0,
            })
        })
    }
    fn module(body: &str) -> Vec<u8> {
        wat::parse_str(format!(
            r#"(module
            (memory (export "memory") 1)
            (func (export "ui_abi_version") (result i32) i32.const 1)
            (func (export "ui_alloc") (param i32) (result i32) i32.const 1024)
            (func (export "ui_dealloc") (param i32 i32))
            (func (export "ui_pointer") (param i32 i32) (result i64) i64.const 0)
            (func (export "ui_call") (param i32 i32) (result i64) {body})
        )"#
        ))
        .unwrap()
    }

    #[test]
    fn fuel_bounds_infinite_calls_and_start_functions() {
        let mut runtime =
            Runtime::load(&module("(loop $again br $again) i64.const 0"), measure()).unwrap();
        let error = runtime.call(&request()).unwrap_err().to_string();
        assert!(error.to_lowercase().contains("fuel"), "{error}");
        let start = wat::parse_str("(module (func $start (loop $again br $again)) (start $start))")
            .unwrap();
        assert!(Runtime::load(&start, measure()).is_err());
    }

    #[test]
    fn rejects_unbounded_memory_bad_imports_and_guest_reply_ranges() {
        for bytes in [
            wat::parse_str("(module (memory 257))").unwrap(),
            wat::parse_str(r#"(module (import "wasi_snapshot_preview1" "fd_write" (func)))"#)
                .unwrap(),
            module("i64.const 8589934591"), // two-byte reply begins outside memory
            module("i64.const 9007199254740992"), // output length exceeds ABI cap
        ] {
            match Runtime::load(&bytes, measure()) {
                Ok(mut runtime) => assert!(runtime.call(&request()).is_err()),
                Err(_) => {}
            }
        }
    }

    #[test]
    fn validates_scene_limits_and_candidate_references() {
        let mut frame = sdk::Frame {
            width: 200.0,
            height: 40.0,
            ..Default::default()
        };
        frame.hits.push(sdk::Hit {
            rect: sdk::Rect::default(),
            action: sdk::Action::Select(5),
        });
        assert!(scene(&frame, (800.0, 600.0), 2).is_err());
        frame.hits.clear();
        frame.width = f32::NAN;
        assert!(scene(&frame, (800.0, 600.0), 2).is_err());
        frame.width = 200.0;
        frame.nodes.push(sdk::Node::Rect {
            rect: sdk::Rect {
                x: 1e30,
                ..Default::default()
            },
            color: 0,
            radius: 0.0,
        });
        assert!(scene(&frame, (800.0, 600.0), 2).is_err());
    }
}
