use super::{
    Hit, Interaction, Layout, PointerEvent, Rect, Settings, Theme, UiAction, UiBackend, UiModel,
    enabled,
};
use crate::ui::render::{
    Color as SceneColor, FontSpec, HitRegion, RenderScene, SceneNode, TextLayoutRequest,
    TextMetrics,
};
use crate::ui::renderers::HwndDirect2DRenderer;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

pub struct Win10Backend {
    settings: Settings,
    dark: bool,
    layout: Layout,
    model: UiModel,
    interaction: Interaction,
    scale: f32,
    visible: bool,
    splits: Vec<(f32, f32)>,
    presentation: Option<crate::ui::render::RenderPresentation>,
    services: Box<dyn Win10LayoutServices>,
}

pub(crate) trait Win10LayoutServices {
    fn measure_text(&self, request: &TextLayoutRequest) -> windows::core::Result<TextMetrics>;
    fn environment(&self, anchor: Rect) -> windows::core::Result<(f32, RECT)>;
    fn window_origin(&self) -> (i32, i32);
}

/// Backend-facing Win10 measurement and monitor services. The shell owns the
/// renderer handle; this service never presents a scene.
pub(crate) struct Win10Services {
    renderer: Weak<RefCell<HwndDirect2DRenderer>>,
}

impl Win10Services {
    pub(crate) fn from_renderer(renderer: Rc<RefCell<HwndDirect2DRenderer>>) -> Self {
        Self {
            renderer: Rc::downgrade(&renderer),
        }
    }

    fn renderer(&self) -> windows::core::Result<Rc<RefCell<HwndDirect2DRenderer>>> {
        self.renderer.upgrade().ok_or_else(|| {
            windows::core::Error::new(
                windows::core::HRESULT(0x80004003u32 as i32),
                "win10 renderer is no longer owned by the UI shell",
            )
        })
    }
}

impl Win10LayoutServices for Win10Services {
    fn measure_text(&self, request: &TextLayoutRequest) -> windows::core::Result<TextMetrics> {
        let renderer = self.renderer()?;
        let renderer = renderer.borrow();
        renderer.measure_layout(request)
    }

    fn environment(&self, anchor: Rect) -> windows::core::Result<(f32, RECT)> {
        crate::ui::environment::legacy_environment(anchor)
    }

    fn window_origin(&self) -> (i32, i32) {
        self.renderer()
            .map(|renderer| renderer.borrow().window_origin())
            .unwrap_or_default()
    }
}

impl Win10Backend {
    pub(crate) fn new(
        settings: Settings,
        services: impl Win10LayoutServices + 'static,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        settings.validate()?;
        Ok(Self {
            settings,
            dark: crate::ui::theme::apps_use_dark_mode(),
            layout: Layout::default(),
            model: UiModel::default(),
            interaction: Interaction::default(),
            scale: 1.0,
            visible: false,
            splits: Vec::new(),
            presentation: None,
            services: Box::new(services),
        })
    }

    pub fn configure(&mut self, settings: Settings) -> Result<(), Box<dyn std::error::Error>> {
        settings.validate()?;
        self.settings = settings;
        self.interaction = Interaction::default();
        Ok(())
    }

    pub fn set_dark_mode(&mut self, dark: bool) -> bool {
        let changed = self.dark != dark;
        self.dark = dark;
        changed && self.settings.theme == Theme::System
    }

    pub fn window_origin(&self) -> (f32, f32) {
        let (x, y) = self.services.window_origin();
        (x as f32, y as f32)
    }

    fn measure(&self, value: &str, small: bool) -> windows::core::Result<f32> {
        let metrics = self.services.measure_text(&TextLayoutRequest {
            text: value.into(),
            font: FontSpec {
                family: self.settings.font_face.clone(),
                point_size: if small {
                    self.settings.font_point * 0.75
                } else {
                    self.settings.font_point
                },
                ..Default::default()
            },
            max_width: None,
            ..Default::default()
        })?;
        Ok(metrics.width)
    }

    fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        if !self.visible {
            return None;
        }
        let (origin_x, origin_y) = self.services.window_origin();
        self.layout.hit(
            (x as f32 - origin_x as f32) / self.scale,
            (y as f32 - origin_y as f32) / self.scale,
        )
    }

    /// Builds the platform-neutral scene from the backend layout data.
    /// This is intentionally side-effect free.
    pub fn render_scene(&self) -> RenderScene {
        let dark = match self.settings.theme {
            Theme::System => self.dark,
            Theme::Light => false,
            Theme::Dark => true,
        };
        let (background, border, active, hover, text, secondary, disabled) = if dark {
            (
                0x202020, 0x484848, 0x164e70, 0x383838, 0xf5f5f5, 0xbebebe, 0x777777,
            )
        } else {
            (
                0xf8f8f8, 0xd9d9d9, 0xa6d8ff, 0xdcdcdc, 0x111111, 0x555555, 0xa5a5a5,
            )
        };
        let mut scene = RenderScene {
            size: crate::ui::render::Size {
                width: self.layout.width,
                height: self.layout.height,
            },
            background: scene_color(background),
            ..Default::default()
        };
        let normal_font = || FontSpec {
            family: self.settings.font_face.clone(),
            point_size: self.settings.font_point,
            ..Default::default()
        };
        let small_font = || FontSpec {
            family: self.settings.font_face.clone(),
            point_size: (self.settings.font_point * 0.85).max(1.0),
            ..Default::default()
        };
        let mut y = 0.0;
        for value in [
            &self.model.context.preedit.value,
            &self.model.context.auxiliary.value,
        ] {
            if !value.is_empty() {
                scene.nodes.push(SceneNode::Text {
                    rect: Rect {
                        x: 10.0,
                        y,
                        width: (self.layout.width - 20.0).max(0.0),
                        height: self.layout.row,
                    },
                    text: value.clone(),
                    font: normal_font(),
                    color: scene_color(text),
                    flow: Default::default(),
                    line_spacing: None,
                    caret: None,
                });
                y += self.layout.row;
            }
        }
        for cell in &self.layout.cells {
            let usable = enabled(&self.model, cell.hit);
            let selected =
                matches!(cell.hit, Hit::Candidate(i) if i == self.model.context.highlighted);
            if selected || (usable && self.interaction.hovered == Some(cell.hit)) {
                scene.nodes.push(SceneNode::FillRect {
                    rect: cell.rect,
                    color: scene_color(if selected { active } else { hover }),
                    corner_radius: 0.0,
                });
            }
            scene.hit_regions.push(HitRegion {
                id: match cell.hit {
                    Hit::Candidate(index) => format!("candidate:{index}"),
                    Hit::Previous => "page:previous".into(),
                    Hit::Next => "page:next".into(),
                },
                rect: cell.rect,
            });
            let mut bounds = cell.rect;
            bounds.x += 10.0;
            bounds.width = (bounds.width - 20.0).max(0.0);
            match cell.hit {
                Hit::Candidate(index) => {
                    let candidate = &self.model.context.candidates[index];
                    let (label_width, primary_width) = self.splits[index];
                    let label = format!("{} ", candidate.label);
                    let mut label_bounds = bounds;
                    label_bounds.width = label_bounds.width.min(label_width);
                    scene.nodes.push(SceneNode::Text {
                        rect: label_bounds,
                        text: label,
                        font: small_font(),
                        color: scene_color(secondary),
                        flow: Default::default(),
                        line_spacing: None,
                        caret: None,
                    });
                    bounds.x += label_width;
                    bounds.width = (bounds.width - label_width).max(0.0);
                    let mut primary_bounds = bounds;
                    primary_bounds.width = primary_bounds.width.min(primary_width);
                    scene.nodes.push(SceneNode::Text {
                        rect: primary_bounds,
                        text: candidate.text.clone(),
                        font: normal_font(),
                        color: scene_color(text),
                        flow: Default::default(),
                        line_spacing: None,
                        caret: None,
                    });
                    bounds.x += primary_width + 8.0;
                    bounds.width = (bounds.width - primary_width - 8.0).max(0.0);
                    if bounds.width > 0.0 {
                        scene.nodes.push(SceneNode::Text {
                            rect: bounds,
                            text: candidate.comment.clone(),
                            font: small_font(),
                            color: scene_color(secondary),
                            flow: Default::default(),
                            line_spacing: None,
                            caret: None,
                        });
                    }
                }
                Hit::Previous | Hit::Next => {
                    scene.nodes.push(SceneNode::Text {
                        rect: bounds,
                        text: if cell.hit == Hit::Previous {
                            "‹".into()
                        } else {
                            "›".into()
                        },
                        font: normal_font(),
                        color: scene_color(if usable { text } else { disabled }),
                        flow: Default::default(),
                        line_spacing: None,
                        caret: None,
                    });
                }
            }
            if cell.hit == Hit::Previous {
                scene.nodes.push(SceneNode::StrokeLine {
                    start: (cell.rect.x, cell.rect.y),
                    end: (cell.rect.x, cell.rect.y + cell.rect.height),
                    color: scene_color(border),
                    width: 1.0,
                });
            }
        }
        scene.nodes.push(SceneNode::StrokeLine {
            start: (0.5, 0.5),
            end: (self.layout.width - 0.5, 0.5),
            color: scene_color(border),
            width: 1.0,
        });
        scene.nodes.push(SceneNode::StrokeLine {
            start: (0.5, 0.5),
            end: (0.5, self.layout.height - 0.5),
            color: scene_color(border),
            width: 1.0,
        });
        scene.nodes.push(SceneNode::StrokeLine {
            start: (self.layout.width - 0.5, 0.5),
            end: (self.layout.width - 0.5, self.layout.height - 0.5),
            color: scene_color(border),
            width: 1.0,
        });
        scene.nodes.push(SceneNode::StrokeLine {
            start: (0.5, self.layout.height - 0.5),
            end: (self.layout.width - 0.5, self.layout.height - 0.5),
            color: scene_color(border),
            width: 1.0,
        });
        if self.layout.header > 0.0 && !self.model.context.candidates.is_empty() {
            scene.nodes.push(SceneNode::StrokeLine {
                start: (0.0, self.layout.header),
                end: (self.layout.width, self.layout.header),
                color: scene_color(border),
                width: 1.0,
            });
        }
        scene
    }
}

fn scene_color(rgb: u32) -> SceneColor {
    SceneColor {
        red: ((rgb >> 16) & 0xff) as u8,
        green: ((rgb >> 8) & 0xff) as u8,
        blue: (rgb & 0xff) as u8,
        alpha: 255,
    }
}

impl UiBackend for Win10Backend {
    type Error = windows::core::Error;
    fn name(&self) -> &'static str {
        "win10"
    }
    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
        // A highlight response to our own press also refreshes provisional
        // fields such as commit_preview. Only a change to the candidate/page
        // mapping or anchor/target invalidates an in-flight press.
        if self.model.context.candidates != model.context.candidates
            || self.model.context.page != model.context.page
            || self.model.status.schema_id != model.status.schema_id
            || self.model.application != model.application
            || self.model.input_position != model.input_position
            || self.model.panel_position != model.panel_position
        {
            self.interaction = Interaction::default();
        }
        self.model = model.clone();
        if model.status.disabled || model.context.is_empty() {
            self.visible = false;
            self.layout = Layout::default();
            self.interaction = Interaction::default();
            self.presentation = None;
            return Ok(());
        }
        let anchor = model.input_position.unwrap_or_else(|| {
            let mut point = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut point);
            }
            Rect {
                x: point.x as f32,
                y: point.y as f32,
                ..Default::default()
            }
        });
        let (scale, work) = self.services.environment(anchor)?;
        self.scale = scale;
        let max = self
            .settings
            .max_width
            .min((work.right - work.left) as f32 / self.scale);
        let row = 46.0_f32.max(self.settings.font_point * 96.0 / 72.0 * 1.8);
        let mut widths = Vec::new();
        self.splits.clear();
        for candidate in &model.context.candidates {
            let label = self.measure(&format!("{} ", candidate.label), true)?;
            let primary = self.measure(&candidate.text, false)?;
            let comment = if candidate.comment.is_empty() {
                0.0
            } else {
                self.measure(&candidate.comment, true)? + 8.0
            };
            widths.push(20.0 + label + primary + comment);
            self.splits.push((label, primary));
        }
        let mut header_width = 0.0_f32;
        let mut lines = 0;
        for value in [&model.context.preedit.value, &model.context.auxiliary.value] {
            if !value.is_empty() {
                header_width = header_width.max(self.measure(value, false)? + 20.0);
                lines += 1;
            }
        }
        self.layout = Layout::new(&widths, header_width, lines, max, row);
        let height = (self.layout.height * self.scale)
            .ceil()
            .max(1.0)
            .min((work.bottom - work.top) as f32) as i32;
        // Restrict hit geometry to the actual surface when the monitor is too short.
        self.layout.height = height as f32 / self.scale;
        self.presentation = Some(crate::ui::render::RenderPresentation {
            size: (self.layout.width, self.layout.height),
            input_position: anchor,
            panel_position: model.panel_position,
            placement_above: None,
            fullscreen: false,
            antialias_mode: Default::default(),
            corner_style: Default::default(),
            explicit_origin: None,
            scale: Some(self.scale),
        });
        self.visible = true;
        Ok(())
    }
    fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
        let hit = match event {
            PointerEvent::LeftPress { x, y }
            | PointerEvent::LeftRelease { x, y }
            | PointerEvent::Move { x, y }
            | PointerEvent::LeftClick { x, y }
            | PointerEvent::Wheel { x, y, .. } => {
                let local_y = (y as f32 - self.services.window_origin().1 as f32) / self.scale;
                if local_y >= self.layout.height {
                    None
                } else {
                    self.hit(x, y)
                }
            }
            PointerEvent::Cancel | PointerEvent::Leave => None,
        };
        if matches!(event, PointerEvent::Wheel { .. }) && hit.is_none() {
            return None;
        }
        self.interaction.handle(event, hit, &self.model)
    }

    fn render_scene(&self) -> Option<RenderScene> {
        Some(Win10Backend::render_scene(self))
    }

    fn render_presentation(&self) -> Option<crate::ui::render::RenderPresentation> {
        self.presentation
    }

    fn take_repaint_request(&mut self) -> bool {
        std::mem::take(&mut self.interaction.repaint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::{Candidate, Text};
    use crate::protocol::view::HostUiPort;
    use crate::transport::local::local_ui_link;
    use crate::ui::UiSession;
    use crate::ui::render::SurfaceId;
    use crate::ui::render::UiRenderer;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindow, IsWindowVisible, MSG, PM_NOREMOVE, PeekMessageW, WM_APP,
    };

    struct TestShell {
        view: Win10Backend,
        renderer: Rc<RefCell<HwndDirect2DRenderer>>,
    }

    impl TestShell {
        fn new(
            settings: Settings,
            thread: u32,
            theme: u32,
            repaint: u32,
        ) -> Result<Self, Box<dyn std::error::Error>> {
            let renderer = Rc::new(RefCell::new(HwndDirect2DRenderer::new(
                &settings.font_face,
                settings.font_point,
                thread,
                theme,
                repaint,
            )?));
            let services = Win10Services::from_renderer(Rc::clone(&renderer));
            let view = Win10Backend::new(settings, services)?;
            Ok(Self { view, renderer })
        }

        fn configure(&mut self, settings: Settings) -> Result<(), Box<dyn std::error::Error>> {
            Win10Backend::configure(&mut self.view, settings.clone())?;
            self.renderer
                .borrow_mut()
                .configure(&settings.font_face, settings.font_point)?;
            Ok(())
        }
    }

    impl UiBackend for TestShell {
        type Error = windows::core::Error;

        fn name(&self) -> &str {
            UiBackend::name(&self.view)
        }

        fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
            UiBackend::update(&mut self.view, model)?;
            if let Some(presentation) = UiBackend::render_presentation(&self.view) {
                let scene = self.view.render_scene();
                let mut renderer = self.renderer.borrow_mut();
                scene.validate(renderer.capabilities()).map_err(|message| {
                    windows::core::Error::new(windows::core::HRESULT(0x80004005u32 as i32), message)
                })?;
                UiRenderer::present(&mut *renderer, SurfaceId::Main, &scene, presentation)?;
            } else {
                UiRenderer::hide(&mut *self.renderer.borrow_mut(), SurfaceId::Main)?;
            }
            Ok(())
        }

        fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
            UiBackend::handle_pointer(&mut self.view, event)
        }

        fn render_scene(&self) -> Option<RenderScene> {
            UiBackend::render_scene(&self.view)
        }

        fn render_presentation(&self) -> Option<crate::ui::render::RenderPresentation> {
            UiBackend::render_presentation(&self.view)
        }

        fn take_repaint_request(&mut self) -> bool {
            UiBackend::take_repaint_request(&mut self.view)
        }
    }

    #[test]
    fn hidden_native_target_presents_models_and_roundtrips_press_highlight_release()
    -> Result<(), Box<dyn std::error::Error>> {
        unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
            .ok()?;
        }
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe {
                    windows::Win32::System::Com::CoUninitialize();
                }
            }
        }
        let _com = Com;
        let mut message = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        }
        let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let shell = TestShell::new(
            Settings {
                max_width: 200.0,
                ..Default::default()
            },
            thread,
            WM_APP + 80,
            WM_APP + 81,
        )?;
        shell.renderer.borrow_mut().set_suppress_show(true);
        let hwnd = shell.renderer.borrow().hwnd();
        let (mut host, link) = local_ui_link();
        let mut session = UiSession::new(link, shell);
        let mut model = UiModel {
            revision: 1,
            ..Default::default()
        };
        model.input_position = Some(Rect {
            x: -100.0,
            y: 100.0,
            width: 1.0,
            height: 20.0,
        });
        model.context.preedit = Text::new("ni hao");
        model.context.auxiliary = Text::new("辅助提示");
        model.context.commit_preview = Some("你好".into());
        model.context.total_pages = 1;
        model.context.candidates = vec![
            Candidate {
                label: "a".into(),
                text: "你好😀".into(),
                comment: "hello".into(),
            },
            Candidate {
                label: "b".into(),
                text: "很长的候选文本用于宽度约束".into(),
                comment: String::new(),
            },
        ];
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        let backend = session.ui().backend();
        assert!(backend.renderer.borrow().has_target());
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        let view = &backend.view;
        assert_eq!(view.layout.header, view.layout.row * 2.0);
        assert!(view.layout.width <= 200.0);
        let mut scene = view.render_scene();
        assert_eq!(scene.size.width, view.layout.width);
        assert_eq!(scene.hit_regions.len(), view.layout.cells.len());
        assert!(scene.nodes.iter().any(|node| matches!(
            node,
            crate::ui::render::SceneNode::Text { text, .. } if text == "你好😀"
        )));
        scene.nodes.insert(
            0,
            SceneNode::Shadow {
                rect: Rect {
                    x: 2.0,
                    y: 2.0,
                    width: 32.0,
                    height: 18.0,
                },
                color: SceneColor {
                    red: 0,
                    green: 0,
                    blue: 0,
                    alpha: 100,
                },
                blur: 4.0,
                offset: (1.0, 2.0),
                corner_radius: 4.0,
            },
        );
        let image_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resource/zh.ico")
            .to_string_lossy()
            .into_owned();
        scene.nodes.push(SceneNode::Image {
            rect: Rect {
                x: 8.0,
                y: 8.0,
                width: 18.0,
                height: 18.0,
            },
            resource: image_path.clone(),
            opacity: 0.8,
        });
        let cell = view
            .layout
            .cells
            .iter()
            .find(|c| c.hit == Hit::Candidate(1))
            .unwrap()
            .rect;
        let (origin_x, origin_y) = view.window_origin();
        let x = origin_x as i32 + ((cell.x + 3.0) * view.scale) as i32;
        let y = origin_y as i32 + ((cell.y + 3.0) * view.scale) as i32;
        let presentation = UiBackend::render_presentation(view).unwrap();
        {
            let mut renderer = session.ui_mut().backend_mut().renderer.borrow_mut();
            renderer.configure_icon_resources(std::collections::HashMap::from([(
                image_path.clone(),
                crate::ui::render::IconResource {
                    path: Some(image_path.clone().into()),
                    fallback: &[],
                    revision: 0,
                },
            )]));
            scene.validate(renderer.capabilities()).unwrap();
            UiRenderer::present(&mut *renderer, SurfaceId::Main, &scene, presentation)?;
            assert!(renderer.has_image(&image_path));
        }
        assert!(
            !session
                .handle_pointer(PointerEvent::LeftPress { x, y })
                .unwrap()
        );
        assert_eq!(session.ui().backend().view.interaction.pressed, Some(1));
        assert!(
            session
                .handle_pointer(PointerEvent::LeftRelease { x, y })
                .unwrap()
        );
        let selected = host.try_intent().unwrap().unwrap();
        assert_eq!(selected.revision, 1);
        assert_eq!(selected.action, UiAction::SelectCandidate(1));
        session.flush_ui().unwrap();

        // Fast release and cancellation must work before a local repaint flush.
        session
            .handle_pointer(PointerEvent::LeftPress { x, y })
            .unwrap();
        assert!(session.ui().needs_refresh());
        session
            .handle_pointer(PointerEvent::LeftRelease { x, y })
            .unwrap();
        assert_eq!(
            host.try_intent().unwrap().unwrap().action,
            UiAction::SelectCandidate(1)
        );
        session.flush_ui().unwrap();
        session
            .handle_pointer(PointerEvent::LeftPress { x, y })
            .unwrap();
        host.try_intent().unwrap();
        session.handle_pointer(PointerEvent::Cancel).unwrap();
        session.flush_ui().unwrap();
        session
            .handle_pointer(PointerEvent::LeftRelease { x, y })
            .unwrap();
        assert!(host.try_intent().unwrap().is_none());

        session
            .handle_pointer(PointerEvent::LeftPress { x, y })
            .unwrap();
        host.try_intent().unwrap();
        model.revision = 3;
        session.ui_mut().stage_model(model.clone());
        session
            .handle_pointer(PointerEvent::LeftRelease { x, y })
            .unwrap();
        assert_eq!(session.ui().backend().view.interaction.pressed, None);
        assert!(host.try_intent().unwrap().is_none());
        session.flush_ui().unwrap();

        // Candidate/page mapping changes cancel an in-flight press.
        session
            .handle_pointer(PointerEvent::LeftPress { x, y })
            .unwrap();
        host.try_intent().unwrap();
        model.context.page = 1;
        model.revision = 4;
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().backend().view.interaction.pressed, None);
        session
            .handle_pointer(PointerEvent::LeftRelease { x, y })
            .unwrap();
        assert!(host.try_intent().unwrap().is_none());
        model.context.page = 0;
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();

        // Target recreation and settings replacement while the HWND stays hidden.
        session
            .ui_mut()
            .backend_mut()
            .renderer
            .borrow_mut()
            .clear_target();
        session.ui_mut().backend_mut().configure(Settings {
            theme: Theme::Dark,
            ..Default::default()
        })?;
        let settings = session.ui().backend().view.settings.clone();
        assert!(
            session
                .ui_mut()
                .backend_mut()
                .configure(Settings {
                    font_point: 0.0,
                    ..Default::default()
                })
                .is_err()
        );
        assert_eq!(session.ui().backend().view.settings, settings);
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();
        assert!(session.ui().backend().renderer.borrow().has_target());
        model.context = Default::default();
        model.revision = 5;
        host.publish_model(model).unwrap();
        session.flush_ui().unwrap();
        assert!(!session.ui().backend().view.visible);
        assert!(session.ui().backend().view.layout.cells.is_empty());
        drop(session);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
        Ok(())
    }
}
