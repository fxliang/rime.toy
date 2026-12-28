use super::{
    ACTION_STRIDE, COMMENT_GAP, CandidateSpec, Hit, INDICATOR_GAP, INDICATOR_HEIGHT,
    INDICATOR_WIDTH, Interaction, Layout, ORDINAL_GAP, PANEL_MARGIN, QUICK_BORDER, ROW_MIN_HEIGHT,
    ROW_PADDING_X, Settings, Theme, ThemeColor, enabled, parse_theme_color,
};
use crate::protocol::model::{AuxiliaryKind, Rect, UiModel};
use crate::ui::render::{
    AntialiasMode, BackgroundMaterial, Color as SceneColor, FontSpec, HitRegion,
    RenderPresentation, RenderScene, SceneNode, Size, TextAlign, TextLayoutRequest, TextMetrics,
};
use crate::ui::renderers::XamlIslandRenderer;
use crate::ui::{PointerEvent, UiAction, UiBackend};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

pub struct ElevenBackend {
    settings: Settings,
    dark: bool,
    model: UiModel,
    layout: Layout,
    interaction: Interaction,
    scale: f32,
    anchor: Rect,
    origin: Option<(i32, i32)>,
    visible: bool,
    indicator: Option<IndicatorState>,
    presentation: Option<RenderPresentation>,
    services: Box<dyn ElevenLayoutServices>,
}

#[derive(Clone, Copy, Debug)]
struct IndicatorState {
    size: f32,
    label_height: f32,
}

pub(crate) trait ElevenLayoutServices {
    fn environment(&self, anchor: Rect) -> windows::core::Result<(f32, RECT)>;
    fn measure_text(&self, request: &TextLayoutRequest) -> windows::core::Result<TextMetrics>;
    fn window_origin(&self) -> (i32, i32);
    fn panel_corner_radius(&self) -> f32;
}

/// Backend-facing measurement, monitor and renderer-origin service. The shell
/// owns the XAML Island renderer and never passes it to backend style logic.
pub(crate) struct ElevenServices {
    renderer: Weak<RefCell<XamlIslandRenderer>>,
}

impl ElevenServices {
    pub(crate) fn from_renderer(renderer: Rc<RefCell<XamlIslandRenderer>>) -> Self {
        Self {
            renderer: Rc::downgrade(&renderer),
        }
    }

    fn renderer(&self) -> windows::core::Result<Rc<RefCell<XamlIslandRenderer>>> {
        self.renderer.upgrade().ok_or_else(|| {
            windows::core::Error::new(
                windows::core::HRESULT(0x80004003u32 as i32),
                "eleven renderer is no longer owned by the UI shell",
            )
        })
    }
}

impl ElevenLayoutServices for ElevenServices {
    fn panel_corner_radius(&self) -> f32 {
        self.renderer()
            .map(|renderer| renderer.borrow().panel_corner_radius())
            .unwrap_or(0.0)
    }

    fn environment(&self, anchor: Rect) -> windows::core::Result<(f32, RECT)> {
        crate::ui::environment::legacy_environment(anchor)
    }

    fn measure_text(&self, request: &TextLayoutRequest) -> windows::core::Result<TextMetrics> {
        let renderer = self.renderer()?;
        let renderer = renderer.borrow();
        crate::ui::render::UiRenderer::measure_layout(&*renderer, request)
    }

    fn window_origin(&self) -> (i32, i32) {
        self.renderer()
            .map(|renderer| renderer.borrow().window_origin())
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
struct Palette {
    background: SceneColor,
    material: BackgroundMaterial,
    text: SceneColor,
    accent: SceneColor,
    secondary: SceneColor,
    disabled: SceneColor,
    border: SceneColor,
    selection: SceneColor,
    hover: SceneColor,
    pressed: SceneColor,
    pressed_text: SceneColor,
}

fn scene_color(red: u8, green: u8, blue: u8, alpha: u8) -> SceneColor {
    SceneColor {
        red,
        green,
        blue,
        alpha,
    }
}

fn with_alpha(mut color: SceneColor, alpha: u8) -> SceneColor {
    color.alpha = alpha;
    color
}

fn normal_font(family: &str, point: f32, align: TextAlign) -> FontSpec {
    FontSpec {
        family: family.into(),
        point_size: point,
        weight: 400,
        italic: false,
        faces: Vec::new(),
        align,
    }
}

fn pixels(dip: f32, scale: f32) -> i32 {
    (dip * scale.max(0.01)).ceil().max(1.0) as i32
}

fn cursor_fallback() -> Rect {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    Rect {
        x: point.x as f32,
        y: point.y as f32,
        width: 0.0,
        height: 0.0,
    }
}

impl ElevenBackend {
    pub(crate) fn new(
        settings: Settings,
        services: impl ElevenLayoutServices + 'static,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        settings.validate()?;
        Ok(Self {
            settings,
            dark: crate::ui::backends::legacy::apps_use_dark_mode(),
            model: UiModel::default(),
            layout: Layout::default(),
            interaction: Interaction::default(),
            scale: 1.0,
            anchor: Rect::default(),
            origin: None,
            visible: false,
            indicator: None,
            presentation: None,
            services: Box::new(services),
        })
    }

    pub(crate) fn configure(
        &mut self,
        settings: Settings,
    ) -> Result<(), Box<dyn std::error::Error>> {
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

    fn dark(&self) -> bool {
        match self.settings.theme {
            Theme::System => self.dark,
            Theme::Light => false,
            Theme::Dark => true,
        }
    }

    fn palette(&self) -> Palette {
        let dark = self.dark();
        let (background, tint_opacity) = match parse_theme_color(&self.settings.background_color) {
            Ok(ThemeColor::Fixed(color)) => (with_alpha(color, 255), color.alpha as f32 / 255.0),
            _ if dark => (scene_color(0x1c, 0x1c, 0x1c, 255), 0.75),
            _ => (scene_color(0xf3, 0xf3, 0xf3, 255), 0.0),
        };
        let text = match parse_theme_color(&self.settings.text_color) {
            Ok(ThemeColor::Fixed(color)) => color,
            _ if dark => scene_color(0xff, 0xff, 0xff, 0xff),
            _ => scene_color(0x20, 0x20, 0x20, 0xff),
        };
        let accent = match parse_theme_color(&self.settings.accent_color) {
            Ok(ThemeColor::Fixed(color)) => color,
            _ => {
                let (red, green, blue, alpha) = crate::ui::theme::system_accent_color();
                scene_color(red, green, blue, alpha)
            }
        };
        Palette {
            background,
            material: BackgroundMaterial::Acrylic {
                tint: background,
                tint_opacity,
                luminosity_opacity: if dark { 0.92 } else { 0.9 },
            },
            text,
            accent,
            secondary: with_alpha(text, 0xa0),
            disabled: with_alpha(text, 0x5c),
            border: with_alpha(text, 0x24),
            selection: with_alpha(text, 0x0f),
            hover: with_alpha(text, 0x20),
            pressed: with_alpha(text, 0x34),
            pressed_text: with_alpha(text, 0x70),
        }
    }

    fn clear_geometry(&mut self) {
        self.layout = Layout::default();
        self.origin = None;
        self.indicator = None;
        self.presentation = None;
        self.visible = false;
    }

    fn hide(&mut self) {
        self.clear_geometry();
        self.interaction = Interaction::default();
    }

    pub(crate) fn update(&mut self, model: &UiModel) -> windows::core::Result<()> {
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
        self.clear_geometry();
        if model.status.disabled {
            self.hide();
            return Ok(());
        }
        let candidates_visible = !model.context.candidates.is_empty();
        let indicator_visible = !candidates_visible
            && model.context.preedit.value.is_empty()
            && model.context.auxiliary_kind == Some(AuxiliaryKind::AsciiMode)
            && !model.context.auxiliary.value.is_empty();
        if !candidates_visible && !indicator_visible {
            self.interaction = Interaction::default();
            return Ok(());
        }
        let anchor = model.input_position.unwrap_or_else(cursor_fallback);
        self.anchor = anchor;
        let (scale, work) = self.services.environment(anchor)?;
        self.scale = scale;
        let work_width = (work.right - work.left).max(1) as f32 / scale;
        let work_height = (work.bottom - work.top).max(1) as f32 / scale;

        if candidates_visible {
            let family = self.settings.font_face.clone();
            let point = self.settings.font_point;
            let label_font = normal_font(&family, point, TextAlign::Leading);
            let mut specs = Vec::with_capacity(model.context.candidates.len());
            let mut max_text_height = 0.0_f32;
            for (index, candidate) in model.context.candidates.iter().enumerate() {
                let label = if candidate.label.is_empty() {
                    (index + 1).to_string()
                } else {
                    candidate.label.clone()
                };
                let label_metrics = self.services.measure_text(&TextLayoutRequest {
                    text: label.clone(),
                    font: label_font.clone(),
                    max_width: None,
                    ..Default::default()
                })?;
                let primary_metrics = self.services.measure_text(&TextLayoutRequest {
                    text: candidate.text.clone(),
                    font: label_font.clone(),
                    max_width: None,
                    ..Default::default()
                })?;
                max_text_height = max_text_height
                    .max(label_metrics.height)
                    .max(primary_metrics.height);
                let comment_width = if candidate.comment.is_empty() {
                    0.0
                } else {
                    let comment_metrics = self.services.measure_text(&TextLayoutRequest {
                        text: candidate.comment.clone(),
                        font: label_font.clone(),
                        max_width: None,
                        ..Default::default()
                    })?;
                    max_text_height = max_text_height.max(comment_metrics.height);
                    comment_metrics.width
                };
                specs.push(CandidateSpec {
                    label,
                    primary: candidate.text.clone(),
                    comment: candidate.comment.clone(),
                    label_width: label_metrics.width,
                    primary_width: primary_metrics.width,
                    comment_width,
                });
            }
            let row_height = ROW_MIN_HEIGHT.max(max_text_height.ceil() + 2.0);
            let max_width = self.settings.max_width.min(work_width).max(
                crate::ui::backends::eleven::ROW_MIN_WIDTH
                    + crate::ui::backends::eleven::QUICK_WIDTH
                    + PANEL_MARGIN * 2.0,
            );
            let mut layout = Layout::new(&specs, max_width, row_height);
            let width_px = pixels(layout.width, scale);
            let height_px = pixels(layout.height, scale).min((work.bottom - work.top).max(1));
            layout.height = height_px as f32 / scale;
            let origin = self.place(anchor, (width_px, height_px), &work);
            self.origin = Some(origin);
            self.layout = layout;
            self.visible = true;
            self.presentation = Some(RenderPresentation {
                size: (self.layout.width, self.layout.height),
                input_position: anchor,
                panel_position: model.panel_position,
                placement_above: None,
                fullscreen: false,
                antialias_mode: AntialiasMode::Default,
                corner_style: Default::default(),
                explicit_origin: Some(origin),
                scale: Some(self.scale),
            });
        } else {
            let font_size_dip = self.settings.font_point * 96.0 / 72.0;
            let label = if model.status.ascii_mode {
                "英"
            } else {
                "中"
            };
            let label_font = normal_font(
                &self.settings.font_face,
                self.settings.font_point,
                TextAlign::Center,
            );
            let metrics = self.services.measure_text(&TextLayoutRequest {
                text: label.into(),
                font: label_font,
                max_width: None,
                ..Default::default()
            })?;
            let label_height = metrics.height.ceil().max(1.0);
            let mut side = (font_size_dip * 1.8 + 10.0).max(label_height + 2.0 + 3.0 + 8.0);
            side = side.min(work_width.min(work_height)).max(1.0);
            let side_px = pixels(side, scale).min((work.bottom - work.top).max(1));
            side = side_px as f32 / scale;
            let origin = self.place(anchor, (side_px, side_px), &work);
            self.origin = Some(origin);
            self.indicator = Some(IndicatorState {
                size: side,
                label_height: label_height.min(side),
            });
            self.visible = true;
            self.presentation = Some(RenderPresentation {
                size: (side, side),
                input_position: anchor,
                panel_position: model.panel_position,
                placement_above: None,
                fullscreen: false,
                antialias_mode: AntialiasMode::Default,
                corner_style: Default::default(),
                explicit_origin: Some(origin),
                scale: Some(self.scale),
            });
        }
        Ok(())
    }

    fn place(&self, anchor: Rect, size: (i32, i32), work: &RECT) -> (i32, i32) {
        crate::ui::renderers::placement::place_position(
            self.model.panel_position,
            anchor,
            (size.0 as f32, size.1 as f32),
            Rect {
                x: work.left as f32,
                y: work.top as f32,
                width: (work.right - work.left) as f32,
                height: (work.bottom - work.top) as f32,
            },
            None,
        )
    }

    fn push_text(
        scene: &mut RenderScene,
        rect: Rect,
        text: String,
        font: &FontSpec,
        color: SceneColor,
    ) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        scene.nodes.push(SceneNode::Text {
            rect,
            text,
            font: font.clone(),
            color,
            flow: Default::default(),
            line_spacing: None,
            caret: None,
        });
    }

    fn indicator_scene(&self, state: IndicatorState, palette: Palette) -> RenderScene {
        let size = state.size;
        let mut scene = RenderScene {
            size: Size {
                width: size,
                height: size,
            },
            background: palette.background,
            background_material: Some(palette.material),
            ..Default::default()
        };
        scene.nodes.push(SceneNode::StrokeRect {
            rect: Rect {
                x: 0.5,
                y: 0.5,
                width: (size - 1.0).max(0.0),
                height: (size - 1.0).max(0.0),
            },
            color: palette.border,
            width: 1.0,
            corner_radius: self.services.panel_corner_radius(),
        });
        let bar_height = 3.0;
        let bar_width = (self.settings.font_point * 96.0 / 72.0 * 1.15)
            .max(16.0)
            .min((size - 8.0).max(1.0));
        let content = state.label_height + 2.0 + bar_height;
        let top = ((size - content) / 2.0).max(0.0);
        let label = if self.model.status.ascii_mode {
            "英"
        } else {
            "中"
        };
        Self::push_text(
            &mut scene,
            Rect {
                x: 0.0,
                y: top,
                width: size,
                height: state.label_height,
            },
            label.into(),
            &normal_font(
                &self.settings.font_face,
                self.settings.font_point,
                TextAlign::Center,
            ),
            palette.text,
        );
        scene.nodes.push(SceneNode::FillRect {
            rect: Rect {
                x: (size - bar_width) / 2.0,
                y: top + state.label_height + 2.0,
                width: bar_width,
                height: bar_height,
            },
            color: palette.accent,
            corner_radius: 1.5,
        });
        scene
    }

    /// Builds the platform-neutral eleven scene. The XAML Island renderer turns
    /// these nodes into WinRT controls under the panel's rounded background.
    pub fn render_scene(&self) -> RenderScene {
        let palette = self.palette();
        if let Some(state) = self.indicator {
            return self.indicator_scene(state, palette);
        }
        let (width, height) = (self.layout.width, self.layout.height);
        let mut scene = RenderScene {
            size: Size { width, height },
            background: palette.background,
            background_material: Some(palette.material),
            ..Default::default()
        };
        if width <= 0.0 || height <= 0.0 {
            return scene;
        }
        scene.nodes.push(SceneNode::StrokeRect {
            rect: Rect {
                x: 0.5,
                y: 0.5,
                width: (width - 1.0).max(0.0),
                height: (height - 1.0).max(0.0),
            },
            color: palette.border,
            width: 1.0,
            corner_radius: self.services.panel_corner_radius(),
        });
        let quick_left = self.layout.quick_left;
        scene.nodes.push(SceneNode::FillRect {
            rect: Rect {
                x: quick_left + QUICK_BORDER * 0.5,
                y: 2.0,
                width: QUICK_BORDER,
                height: (height - 4.0).max(0.0),
            },
            color: palette.border,
            corner_radius: 0.0,
        });
        let family = self.settings.font_face.clone();
        let point = self.settings.font_point;
        let text_font = normal_font(&family, point, TextAlign::Leading);
        let centered_font = normal_font(&family, point, TextAlign::Center);

        for cell in &self.layout.cells {
            let Hit::Candidate(index) = cell.hit else {
                continue;
            };
            let usable = enabled(&self.model, cell.hit);
            let selected = index == self.model.context.highlighted;
            let hovered = self.interaction.hovered == Some(cell.hit);
            let pressed = self.interaction.pressed == Some(index);
            if pressed {
                scene.nodes.push(SceneNode::FillRect {
                    rect: cell.rect,
                    color: palette.pressed,
                    corner_radius: 2.0,
                });
            } else if selected {
                scene.nodes.push(SceneNode::FillRect {
                    rect: cell.rect,
                    color: palette.selection,
                    corner_radius: 2.0,
                });
            } else if hovered {
                scene.nodes.push(SceneNode::FillRect {
                    rect: cell.rect,
                    color: palette.hover,
                    corner_radius: 2.0,
                });
            }
            scene.hit_regions.push(HitRegion {
                id: format!("candidate:{index}"),
                rect: cell.rect,
            });
            let Some(candidate) = self.model.context.candidates.get(index) else {
                continue;
            };
            if selected {
                let bar_height = if pressed {
                    INDICATOR_HEIGHT - 6.0
                } else {
                    INDICATOR_HEIGHT
                };
                scene.nodes.push(SceneNode::FillRect {
                    rect: Rect {
                        x: cell.rect.x + ROW_PADDING_X,
                        y: cell.rect.y + (cell.rect.height - bar_height) / 2.0,
                        width: INDICATOR_WIDTH,
                        height: bar_height,
                    },
                    color: palette.accent,
                    corner_radius: 2.0,
                });
            }
            let inner_left = cell.rect.x + ROW_PADDING_X;
            let inner_right = cell.rect.x + cell.rect.width - ROW_PADDING_X;
            let label_x = inner_left + INDICATOR_WIDTH + INDICATOR_GAP;
            let label_width = cell.label_width.min((inner_right - label_x).max(0.0));
            let text_color = if !usable {
                palette.disabled
            } else if pressed {
                palette.pressed_text
            } else {
                palette.text
            };
            let label_color = if !usable {
                palette.disabled
            } else if pressed {
                palette.pressed_text
            } else {
                palette.secondary
            };
            let label = if candidate.label.is_empty() {
                (index + 1).to_string()
            } else {
                candidate.label.clone()
            };
            Self::push_text(
                &mut scene,
                Rect {
                    x: label_x,
                    y: cell.rect.y,
                    width: label_width,
                    height: cell.rect.height,
                },
                label,
                &text_font,
                label_color,
            );
            let primary_x = label_x + cell.label_width + ORDINAL_GAP;
            let primary_available = (inner_right - primary_x).max(0.0);
            let primary_width = cell.primary_width.min(primary_available);
            Self::push_text(
                &mut scene,
                Rect {
                    x: primary_x,
                    y: cell.rect.y,
                    width: primary_width,
                    height: cell.rect.height,
                },
                candidate.text.clone(),
                &text_font,
                text_color,
            );
            let comment_x = primary_x + cell.primary_width + COMMENT_GAP;
            if cell.comment_width > 0.0
                && cell.primary_width <= primary_available + 0.01
                && comment_x < inner_right
            {
                let comment_width = cell.comment_width.min(inner_right - comment_x);
                Self::push_text(
                    &mut scene,
                    Rect {
                        x: comment_x,
                        y: cell.rect.y,
                        width: comment_width,
                        height: cell.rect.height,
                    },
                    candidate.comment.clone(),
                    &text_font,
                    if !usable {
                        palette.disabled
                    } else if pressed {
                        palette.pressed_text
                    } else {
                        palette.secondary
                    },
                );
            }
        }

        for (hit, rect, glyph, id) in [
            (Hit::Previous, self.layout.previous, "‹", "page:previous"),
            (Hit::Next, self.layout.next, "›", "page:next"),
        ] {
            let usable = enabled(&self.model, hit);
            if self.interaction.hovered == Some(hit) {
                scene.nodes.push(SceneNode::FillRect {
                    rect,
                    color: palette.hover,
                    corner_radius: 2.0,
                });
            }
            scene.hit_regions.push(HitRegion {
                id: id.into(),
                rect,
            });
            Self::push_text(
                &mut scene,
                rect,
                glyph.into(),
                &centered_font,
                if usable {
                    palette.text
                } else {
                    palette.disabled
                },
            );
        }
        debug_assert_eq!(self.layout.previous.x + ACTION_STRIDE, self.layout.next.x);
        debug_assert!(self.layout.cells.is_empty() || self.layout.width > 0.0);
        scene
    }

    fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        if !self.visible || self.indicator.is_some() {
            return None;
        }
        let (origin_x, origin_y) = self.origin?;
        let local_x = (x as f32 - origin_x as f32) / self.scale;
        let local_y = (y as f32 - origin_y as f32) / self.scale;
        if local_x < 0.0
            || local_y < 0.0
            || local_x >= self.layout.width
            || local_y >= self.layout.height
        {
            return None;
        }
        self.layout.hit(local_x, local_y)
    }
}

impl UiBackend for ElevenBackend {
    type Error = windows::core::Error;

    fn name(&self) -> &'static str {
        "eleven"
    }

    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
        ElevenBackend::update(self, model)
    }

    fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
        let hit = match event {
            PointerEvent::LeftPress { x, y }
            | PointerEvent::LeftRelease { x, y }
            | PointerEvent::Move { x, y }
            | PointerEvent::LeftClick { x, y }
            | PointerEvent::Wheel { x, y, .. } => self.hit(x, y),
            PointerEvent::Cancel | PointerEvent::Leave => None,
        };
        if matches!(event, PointerEvent::Wheel { .. }) && hit.is_none() {
            return None;
        }
        self.interaction.handle(event, hit, &self.model)
    }

    fn render_scene(&self) -> Option<RenderScene> {
        self.visible.then(|| ElevenBackend::render_scene(self))
    }

    fn render_presentation(&self) -> Option<RenderPresentation> {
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
    use crate::ui::render::RendererCapabilities;

    struct FakeServices {
        scale: f32,
    }

    impl ElevenLayoutServices for FakeServices {
        fn panel_corner_radius(&self) -> f32 {
            0.0
        }
        fn environment(&self, _anchor: Rect) -> windows::core::Result<(f32, RECT)> {
            Ok((
                self.scale,
                RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080,
                },
            ))
        }

        fn measure_text(&self, request: &TextLayoutRequest) -> windows::core::Result<TextMetrics> {
            let width = request.text.chars().count() as f32 * request.font.point_size * 0.75;
            Ok(TextMetrics {
                width,
                height: request.font.point_size * 1.25,
                baseline: request.font.point_size,
            })
        }

        fn window_origin(&self) -> (i32, i32) {
            (0, 0)
        }
    }

    fn backend() -> ElevenBackend {
        ElevenBackend::new(Settings::default(), FakeServices { scale: 1.0 }).unwrap()
    }

    #[test]
    fn acrylic_palette_tracks_theme_and_uses_rgba_alpha_only_for_tint() {
        let mut view = backend();
        for (theme, value, tint_opacity, luminosity_opacity) in [
            (Theme::Light, 0xf3, 0.0, 0.9),
            (Theme::Dark, 0x1c, 0.75, 0.92),
        ] {
            view.settings.theme = theme;
            let palette = view.palette();
            assert_eq!(palette.background, scene_color(value, value, value, 255));
            assert_eq!(
                palette.material,
                BackgroundMaterial::Acrylic {
                    tint: palette.background,
                    tint_opacity,
                    luminosity_opacity,
                }
            );
        }
        view.settings.background_color = "#12345680".into();
        let palette = view.palette();
        assert_eq!(palette.background, scene_color(0x12, 0x34, 0x56, 255));
        assert!(
            matches!(palette.material, BackgroundMaterial::Acrylic { tint_opacity, .. }
            if (tint_opacity - 128.0 / 255.0).abs() < 0.0001)
        );
    }

    #[test]
    fn scene_contains_candidates_accent_bar_comments_and_page_actions() {
        let mut view = backend();
        let mut model = UiModel {
            revision: 1,
            input_position: Some(Rect {
                x: 100.0,
                y: 200.0,
                width: 1.0,
                height: 20.0,
            }),
            ..Default::default()
        };
        model.context.candidates = vec![
            Candidate {
                label: "1".into(),
                text: "你好".into(),
                comment: "hello".into(),
            },
            Candidate {
                label: "2".into(),
                text: "世界".into(),
                comment: String::new(),
            },
        ];
        model.context.highlighted = 1;
        model.context.page = 1;
        model.context.total_pages = 2;
        view.update(&model).unwrap();
        let scene = view.render_scene();
        assert!(
            matches!(scene.nodes.first(), Some(SceneNode::StrokeRect { corner_radius, .. }) if *corner_radius == 0.0)
        );
        scene
            .validate(RendererCapabilities {
                acrylic_background: true,
                text_wrapping: true,
                ..Default::default()
            })
            .unwrap();
        assert!(scene.size.width <= Settings::default().max_width);
        assert!(scene.hit_regions.iter().any(|hit| hit.id == "candidate:0"));
        assert!(scene.hit_regions.iter().any(|hit| hit.id == "candidate:1"));
        assert!(
            scene
                .hit_regions
                .iter()
                .any(|hit| hit.id == "page:previous")
        );
        assert!(scene.hit_regions.iter().any(|hit| hit.id == "page:next"));
        let texts: Vec<_> = scene
            .nodes
            .iter()
            .filter_map(|node| match node {
                SceneNode::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"你好"));
        assert!(texts.contains(&"hello"));
        assert!(texts.contains(&"‹"));
        assert!(texts.contains(&"›"));
        // selected indicator uses the configured accent when fixed.
        view.configure(Settings {
            accent_color: "#ff0000".into(),
            ..Default::default()
        })
        .unwrap();
        view.update(&model).unwrap();
        let scene = view.render_scene();
        assert!(scene.nodes.iter().any(|node| matches!(
            node,
            SceneNode::FillRect { color, .. }
                if color.red == 255 && color.green == 0 && color.blue == 0
        )));
    }

    #[test]
    fn ascii_mode_indicator_lives_in_the_same_single_island_scene() {
        let mut view = backend();
        let model = UiModel {
            revision: 1,
            input_position: Some(Rect {
                x: 10.0,
                y: 10.0,
                width: 0.0,
                height: 0.0,
            }),
            ..Default::default()
        };
        view.update(&model).unwrap();
        assert!(UiBackend::render_scene(&view).is_none());
        let mut indicator = model;
        indicator.context.auxiliary = Text::new("中");
        indicator.context.auxiliary_kind = Some(AuxiliaryKind::AsciiMode);
        view.update(&indicator).unwrap();
        let scene = UiBackend::render_scene(&view).unwrap();
        assert!(
            matches!(scene.nodes.first(), Some(SceneNode::StrokeRect { corner_radius, .. }) if *corner_radius == 0.0)
        );
        let texts: Vec<_> = scene
            .nodes
            .iter()
            .filter_map(|node| match node {
                SceneNode::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&"中"));
        assert!(scene.hit_regions.is_empty());
    }

    #[test]
    fn pointer_hits_use_backend_origin_and_emit_semantic_actions() {
        let mut view = backend();
        let mut model = UiModel::default();
        model.context.candidates = vec![
            Candidate {
                label: "1".into(),
                text: "一".into(),
                comment: String::new(),
            },
            Candidate {
                label: "2".into(),
                text: "二".into(),
                comment: String::new(),
            },
        ];
        model.context.page = 1;
        model.input_position = Some(Rect {
            x: 100.0,
            y: 200.0,
            width: 1.0,
            height: 20.0,
        });
        view.update(&model).unwrap();
        let origin = view.origin.unwrap();
        let (scale, _) = view.services.environment(Rect::default()).unwrap();
        let cell = view.layout.cells[1].rect;
        let x = origin.0 + ((cell.x + 1.0) * scale) as i32;
        let y = origin.1 + ((cell.y + 1.0) * scale) as i32;
        assert_eq!(view.handle_pointer(PointerEvent::LeftPress { x, y }), None);
        assert_eq!(
            view.handle_pointer(PointerEvent::LeftRelease { x, y }),
            Some(UiAction::SelectCandidate(1))
        );
        let previous = view.layout.previous;
        let x = origin.0 + ((previous.x + 1.0) * scale) as i32;
        let y = origin.1 + ((previous.y + 1.0) * scale) as i32;
        assert_eq!(
            view.handle_pointer(PointerEvent::LeftPress { x, y }),
            Some(UiAction::ScrollCandidates { down: false })
        );
    }
}
