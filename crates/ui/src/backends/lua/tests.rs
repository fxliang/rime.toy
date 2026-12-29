use super::*;
use crate::protocol::model::{AuxiliaryKind, Candidate, Rect};
use crate::render::*;
use std::path::PathBuf;

struct TestServices;
impl RendererServices for TestServices {
    fn capabilities(&self) -> Result<RendererCapabilities, String> {
        Ok(RecordingRenderer::default().capabilities())
    }
    fn surface_capabilities(&self) -> Result<SurfaceCapabilities, String> {
        Ok(RecordingRenderer::default().surface_capabilities())
    }
    fn measure_layout(&self, request: &TextLayoutRequest) -> Result<TextMetrics, String> {
        Ok(RecordingRenderer::default()
            .measure_layout(request)
            .unwrap())
    }
}
fn environment() -> EnvironmentFn {
    Rc::new(|reference| {
        Ok(WindowEnvironment {
            scale: 1.0,
            anchor: reference.unwrap_or_default(),
            work_area: Rect {
                width: 1920.0,
                height: 1080.0,
                ..Default::default()
            },
        })
    })
}
fn abc(patch: JsonValue) -> Result<LuaBackend, Error> {
    abc_using(patch, environment())
}
fn abc_using(patch: JsonValue, environment: EnvironmentFn) -> Result<LuaBackend, Error> {
    let plugin = Plugin {
        manifest: toml::from_str(include_str!(
            "../../../../../examples/lua-backends/abc.lua/backend.toml"
        ))?,
        module: PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/lua-backends/abc.lua/backend.lua"),
    };
    let settings = plugin.settings(&patch)?;
    LuaBackend::new(plugin, settings, Rc::new(TestServices), environment)
}
#[test]
fn unavailable_desktop_environment_can_retry_without_faulting_plugin() -> Result<(), Error> {
    let unavailable = Rc::new(std::cell::Cell::new(false));
    let state = unavailable.clone();
    let normal = environment();
    let backend = abc_using(
        json!({}),
        Rc::new(move |reference| {
            if state.get() {
                Err("desktop temporarily unavailable".into())
            } else {
                normal(reference)
            }
        }),
    )?;
    let mut model = UiModel::default();
    model.revision = 1;
    model.context.preedit.value = "ni".into();
    model.context.candidates.push(Candidate {
        text: "你".into(),
        ..Default::default()
    });
    let mut controller = crate::controller::UiController::new(backend);
    controller.stage_model(model.clone());
    controller.flush()?;
    assert_eq!(controller.backend().render_surfaces().len(), 2);
    unavailable.set(true);
    model.revision += 1;
    controller.stage_model(model.clone());
    assert!(controller.flush().is_err());
    assert!(controller.needs_refresh());
    assert!(controller.backend().render_surfaces().is_empty());
    assert!(!controller.backend_mut().take_recovery_request());
    unavailable.set(false);
    controller.flush()?;
    assert!(!controller.needs_refresh());
    assert_eq!(controller.model().revision, model.revision);
    assert_eq!(controller.backend().name(), "lua:abc.lua");
    assert_eq!(controller.backend().render_surfaces().len(), 2);
    assert!(!controller.backend_mut().take_recovery_request());
    Ok(())
}
fn output(id: u16, width: f32) -> SceneOutput {
    SceneOutput {
        surfaces: vec![RenderSurface {
            id: SurfaceId::Custom(id),
            scene: RenderScene {
                size: Size {
                    width,
                    height: 24.0,
                },
                ..Default::default()
            },
            presentation: RenderPresentation {
                size: (width, 24.0),
                ..Default::default()
            },
        }],
    }
}
fn texts(nodes: &[SceneNode]) -> Vec<(&str, Color, TextAlign)> {
    let mut result = Vec::new();
    for node in nodes {
        match node {
            SceneNode::Text {
                text, color, font, ..
            } => result.push((text.as_str(), *color, font.align)),
            SceneNode::Clip { children, .. } => result.extend(texts(children)),
            _ => {}
        }
    }
    result
}
#[test]
fn complete_model_and_scene_preserve_fonts_without_implicit_measurements() -> Result<(), Error> {
    let mut backend = abc(json!({}))?;
    backend.runtime.exec(
        r#"
        function render(model, context)
            assert(model.snapshot == nil and model.preedit == nil)
            assert(model.context.preedit.highlight[1] == 0)
            assert(model.context.commit_preview == "preview")
            assert(model.status.schema_id == "test")
            assert(model.schema_icons.chinese == "status:Chinese")
            assert(platform.environment(context.environment.anchor).scale == 1)
            assert(measure_text == nil and ui_api_version == nil)
            return {surfaces={{id={custom=9},scene={
                size={width=80,height=24},background={red=0,green=0,blue=0,alpha=255},nodes={{Text={
                    rect={x=0,y=0,width=80,height=24},text="bold",
                    font={family="Arial",point_size=12,weight=700,italic=true},
                    color={red=0,green=0,blue=0,alpha=255}}}}},
                presentation={size={80,24},explicit_origin={200,240},scale=1}}}}
        end
        function pointer() return {} end
    "#,
    )?;
    struct NoMeasure;
    impl RendererServices for NoMeasure {
        fn capabilities(&self) -> Result<RendererCapabilities, String> {
            TestServices.capabilities()
        }
        fn surface_capabilities(&self) -> Result<SurfaceCapabilities, String> {
            TestServices.surface_capabilities()
        }
        fn measure_layout(&self, _: &TextLayoutRequest) -> Result<TextMetrics, String> {
            panic!("implicit measurement")
        }
    }
    backend.services = Rc::new(NoMeasure);
    let mut model = UiModel::default();
    model.context.preedit.highlight = Some((0, 1));
    model.context.commit_preview = Some("preview".into());
    model.status.schema_id = "test".into();
    model.schema_icons.chinese = Some("private-local-path.ico".into());
    model.context.candidates = vec![
        Candidate {
            text: "test".into(),
            ..Default::default()
        };
        9
    ];
    backend.update(&model)?;
    let SceneNode::Text { font, .. } = &backend.surfaces[0].scene.nodes[0] else {
        panic!("text")
    };
    assert_eq!(font.weight, 700);
    assert!(font.italic);
    backend.pointer(PointerEvent::Move { x: 1, y: 1 }, (0, 0), 1.0)?;
    assert!(!serde_json::to_string(&backend.request_model()?)?.contains("private-local-path"));
    Ok(())
}
#[test]
fn multi_surface_limits_and_pointer_replacement_are_validated() -> Result<(), Error> {
    let mut backend = abc(json!({}))?;
    let mut duplicate = output(1, 40.0);
    duplicate.surfaces.push(duplicate.surfaces[0].clone());
    assert!(backend.apply_output(duplicate).is_err());
    let mut large = output(1, 40.0);
    let node = SceneNode::FillRect {
        rect: Rect {
            width: 1.0,
            height: 1.0,
            ..Default::default()
        },
        color: Color::TRANSPARENT,
        corner_radius: 0.0,
    };
    large.surfaces[0].scene.nodes = vec![node; 1100];
    let mut second = large.surfaces[0].clone();
    second.id = SurfaceId::Custom(2);
    large.surfaces.push(second);
    assert!(backend.apply_output(large).is_err());
    let mut deep = output(1, 40.0);
    let mut node = SceneNode::FillRect {
        rect: Rect::default(),
        color: Color::TRANSPARENT,
        corner_radius: 0.0,
    };
    for _ in 0..10 {
        node = SceneNode::Clip {
            rect: Rect::default(),
            children: vec![node],
        };
    }
    deep.surfaces[0].scene.nodes.push(node);
    assert!(backend.apply_output(deep).is_err());
    backend.apply_output(output(1, 40.0))?;
    backend.runtime.exec(r#"function pointer() return {graphics={surfaces={
        {id={custom=2},scene={size={width=80,height=24},background={red=0,green=0,blue=0,alpha=255}},presentation={size={80,24},antialias_mode="aliased"}}
    }}} end"#)?;
    backend.pointer(PointerEvent::Move { x: 0, y: 0 }, (0, 0), 1.0)?;
    assert_eq!(backend.surfaces[0].id, SurfaceId::Custom(2));
    assert_eq!(backend.render_presentation().unwrap().size, (80.0, 24.0));
    backend
        .runtime
        .exec("function pointer() return {action={kind='select',index=999}} end")?;
    assert!(
        backend
            .pointer(PointerEvent::Move { x: 0, y: 0 }, (0, 0), 1.0)
            .is_err()
    );
    assert!(backend.render_scene().is_none());
    assert!(backend.update(&UiModel::default()).is_err());
    assert!(backend.take_recovery_request());
    assert!(!backend.take_recovery_request());
    Ok(())
}
#[test]
fn abc_layout_clamps_flips_and_uses_physical_dpi_coordinates() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let env = WindowEnvironment {
            scale,
            work_area: Rect {
                x: -1600.0,
                y: -200.0,
                width: 1200.0,
                height: 900.0,
            },
            anchor: Rect {
                x: -410.0,
                y: 680.0,
                width: 1.0,
                height: 20.0,
            },
        };
        let mut backend = abc_using(json!({}), Rc::new(move |_| Ok(env))).unwrap();
        let mut model = UiModel::default();
        model.context.preedit.value = "ni".into();
        model.context.candidates.push(Candidate {
            text: "你".into(),
            ..Default::default()
        });
        backend.update(&model).unwrap();
        assert_eq!(backend.surfaces.len(), 2);
        for surface in &backend.surfaces {
            let (x, y) = surface.presentation.explicit_origin.unwrap();
            assert!(x >= -1600 && y >= -200);
            assert!(x + (surface.scene.size.width * scale).ceil() as i32 <= -400);
            assert!(y + (surface.scene.size.height * scale).ceil() as i32 <= 700);
        }
        assert!(
            backend.surfaces[0].presentation.explicit_origin.unwrap().0
                < backend.surfaces[1].presentation.explicit_origin.unwrap().0
        );
        assert_eq!(
            backend
                .pointer_surface(
                    SurfaceId::Custom(1),
                    PointerEvent::LeftClick { x: 5, y: 5 },
                    (0, 0),
                    1.0
                )
                .unwrap(),
            None
        );
    }
}
#[test]
fn abc_owns_style_and_complete_pointer_gestures() {
    let mut backend =
        abc(json!({"highlight_color":"#12345680","font_face":"Arial","antialiasing":false}))
            .unwrap();
    let mut model = UiModel::default();
    model.context.preedit.value = "你a".into();
    model.context.preedit.cursor = Some(3);
    model.context.total_pages = 2;
    model.context.candidates = vec![
        Candidate {
            text: "一".into(),
            comment: "comment".into(),
            ..Default::default()
        },
        Candidate {
            text: "二".into(),
            ..Default::default()
        },
    ];
    backend.update(&model).unwrap();
    assert_eq!(
        backend.render_presentation().unwrap().antialias_mode,
        AntialiasMode::Aliased
    );
    let scene = backend.render_scene().unwrap();
    assert!(
        texts(&scene.nodes)
            .iter()
            .any(|(text, c, _)| *text == "1:一" && c.red == 0x12 && c.alpha == 128)
    );
    assert!(
        texts(&scene.nodes)
            .iter()
            .any(|(text, _, a)| *text == "comment" && *a == TextAlign::Trailing)
    );
    let hit = scene
        .hit_regions
        .iter()
        .find(|h| h.id == "candidate:1")
        .unwrap()
        .rect;
    let (x, y) = ((hit.x + 1.0) as i32, (hit.y + 1.0) as i32);
    let press = PointerEvent::LeftPress {
        x: x * 2 + 100,
        y: y * 2 + 200,
    };
    let release = PointerEvent::LeftRelease {
        x: x * 2 + 100,
        y: y * 2 + 200,
    };
    assert_eq!(backend.pointer(press, (100, 200), 2.0).unwrap(), None);
    assert!(backend.take_repaint_request());
    assert_eq!(
        backend.pointer(release, (100, 200), 2.0).unwrap(),
        Some(UiAction::SelectCandidate(1))
    );
    for cancel in [
        PointerEvent::Cancel,
        PointerEvent::Leave,
        PointerEvent::Move { x: -100, y: -100 },
    ] {
        backend.pointer(press, (100, 200), 2.0).unwrap();
        backend.pointer(cancel, (100, 200), 2.0).unwrap();
        assert_eq!(backend.pointer(release, (100, 200), 2.0).unwrap(), None);
    }
    assert_eq!(
        backend
            .pointer(PointerEvent::Wheel { x, y, delta: -120 }, (0, 0), 1.0)
            .unwrap(),
        Some(UiAction::MoveCandidate { down: true })
    );
    let next = scene
        .hit_regions
        .iter()
        .find(|h| h.id == "page:4")
        .unwrap()
        .rect;
    let click = PointerEvent::LeftClick {
        x: (next.x + 2.0) as i32,
        y: (next.y + 2.0) as i32,
    };
    assert_eq!(
        backend.pointer(click, (0, 0), 1.0).unwrap(),
        Some(UiAction::ScrollCandidates { down: true })
    );
    model.context.page = 1;
    backend.update(&model).unwrap();
    assert_eq!(backend.pointer(click, (0, 0), 1.0).unwrap(), None);
}
#[test]
fn abc_mode_settings_and_invalid_colors() {
    let mut backend = abc(json!({})).unwrap();
    let mut model = UiModel::default();
    model.context.auxiliary.value = "mode".into();
    model.context.auxiliary_kind = Some(AuxiliaryKind::Option);
    backend.update(&model).unwrap();
    assert!(backend.render_scene().is_none());
    model.context.auxiliary_kind = Some(AuxiliaryKind::AsciiMode);
    model.status.ascii_mode = true;
    backend.update(&model).unwrap();
    assert!(
        texts(&backend.render_scene().unwrap().nodes)
            .iter()
            .any(|(s, _, _)| *s == "英")
    );
    model.status.disabled = true;
    backend.update(&model).unwrap();
    assert!(backend.render_scene().is_none());
    for c in ["blue", "#12", "#123456789", "123456"] {
        assert!(abc(json!({"highlight_color":c})).is_err());
    }
    for c in ["#00f", "#00f8", "0x123456", "0X12345680"] {
        assert!(abc(json!({"highlight_color":c})).is_ok());
    }
    assert!(abc(json!({"unknown":true})).is_err());
}
#[test]
fn old_scene_and_pointer_formats_are_rejected() -> Result<(), Error> {
    let mut backend = abc(json!({}))?;
    backend
        .runtime
        .exec("function render() return {width=40,height=24,background=0} end")?;
    assert!(backend.update(&UiModel::default()).is_err());
    let mut backend = abc(json!({}))?;
    backend.apply_output(output(1, 40.0))?;
    backend
        .runtime
        .exec("function pointer() return {frame={width=40,height=24},handled=true} end")?;
    assert!(
        backend
            .pointer(PointerEvent::Move { x: 0, y: 0 }, (0, 0), 1.0)
            .is_err()
    );
    Ok(())
}
#[test]
fn example_renders_model_and_owns_press_release_actions() -> Result<(), Error> {
    let plugin = Plugin {
        manifest: toml::from_str(include_str!(
            "../../../../../examples/lua-backends/example.lua/backend.toml"
        ))?,
        module: PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/lua-backends/example.lua/backend.lua"),
    };
    let settings = plugin.settings(&json!({"font_point":14}))?;
    let mut backend = LuaBackend::new(plugin, settings, Rc::new(TestServices), environment())?;
    let mut model = UiModel::default();
    model.context.preedit.value = "abc".into();
    model.context.candidates.push(Candidate {
        label: "1.".into(),
        text: "candidate".into(),
        comment: "note".into(),
    });
    backend.update(&model)?;
    let scene = backend.render_scene().unwrap();
    assert_eq!(scene.background.alpha, 0);
    let hit = scene.hit_regions[0].rect;
    let (x, y) = ((hit.x + 1.0) as i32, (hit.y + 1.0) as i32);
    backend.pointer(PointerEvent::LeftPress { x, y }, (0, 0), 1.0)?;
    assert_eq!(
        backend.pointer(PointerEvent::LeftRelease { x, y }, (0, 0), 1.0)?,
        Some(UiAction::SelectCandidate(0))
    );
    assert_eq!(
        backend.pointer(PointerEvent::Wheel { x, y, delta: -120 }, (0, 0), 1.0)?,
        Some(UiAction::ScrollCandidates { down: true })
    );
    model.context.candidates.clear();
    backend.update(&model)?;
    assert!(backend.render_scene().is_some());
    model.context.preedit.value.clear();
    backend.update(&model)?;
    assert!(backend.render_scene().is_none());
    Ok(())
}
