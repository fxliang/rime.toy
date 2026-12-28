use super::{
    GAP, Gesture, Hit, Layout, MIN_INPUT_WIDTH, Metrics, PAD, Settings, anchor_rect,
    candidate_position, enabled, pixels, popup_position, work_rect,
};
use crate::protocol::model::{AuxiliaryKind, Rect, UiModel};
use crate::ui::render::{
    AntialiasMode, Color as SceneColor, FontSpec, HitRegion, RenderPresentation, RenderScene,
    RenderSurface, SceneNode, Size, SurfaceId, TextAlign, TextCaret, TextLayoutRequest,
    TextMetrics,
};
use crate::ui::renderers::HwndDirect2DRenderer;
use crate::ui::{PointerEvent, UiAction, UiBackend};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

const PREEDIT_SURFACE: SurfaceId = SurfaceId::Custom(1);
const CANDIDATE_SURFACE: SurfaceId = SurfaceId::Custom(2);
const MODE_SURFACE: SurfaceId = SurfaceId::Custom(3);

pub struct AbcBackend {
    settings: Settings,
    model: UiModel,
    gesture: Gesture,
    scale: f32,
    anchor: Rect,
    preedit_origin: Option<(i32, i32)>,
    candidate_origin: Option<(i32, i32)>,
    indicator_origin: Option<(i32, i32)>,
    candidate_layout: Layout,
    candidate_text_widths: Vec<f32>,
    metrics: Metrics,
    preedit_width: f32,
    preedit_scroll: f32,
    services: Box<dyn AbcLayoutServices>,
}

pub(crate) trait AbcLayoutServices {
    fn environment(&self, anchor: Rect) -> windows::core::Result<(f32, Rect)>;
    fn measure_text(&self, request: &TextLayoutRequest) -> windows::core::Result<TextMetrics>;
}

/// Backend-facing ABC environment and measurement service. The shell owns the
/// renderer and every native window.
pub(crate) struct AbcServices {
    renderer: Weak<RefCell<HwndDirect2DRenderer>>,
}

impl AbcServices {
    pub(crate) fn from_renderer(renderer: Rc<RefCell<HwndDirect2DRenderer>>) -> Self {
        Self {
            renderer: Rc::downgrade(&renderer),
        }
    }

    fn renderer(&self) -> windows::core::Result<Rc<RefCell<HwndDirect2DRenderer>>> {
        self.renderer.upgrade().ok_or_else(|| {
            windows::core::Error::new(
                windows::core::HRESULT(0x80004003u32 as i32),
                "abc renderer is no longer owned by the UI shell",
            )
        })
    }
}

impl AbcLayoutServices for AbcServices {
    fn environment(&self, anchor: Rect) -> windows::core::Result<(f32, Rect)> {
        let environment = crate::ui::environment::query(Some(anchor))?;
        Ok((environment.scale, environment.work_area))
    }

    fn measure_text(&self, request: &TextLayoutRequest) -> windows::core::Result<TextMetrics> {
        let renderer = self.renderer()?;
        let renderer = renderer.borrow();
        renderer.measure_layout(request)
    }
}

fn rgb(value: u32) -> SceneColor {
    SceneColor {
        red: ((value >> 16) & 0xff) as u8,
        green: ((value >> 8) & 0xff) as u8,
        blue: (value & 0xff) as u8,
        alpha: 255,
    }
}

fn scene_color(color: (u8, u8, u8, u8)) -> SceneColor {
    SceneColor {
        red: color.0,
        green: color.1,
        blue: color.2,
        alpha: color.3,
    }
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
    Rect {
        x: left,
        y: top,
        width: (right - left).max(0.0),
        height: (bottom - top).max(0.0),
    }
}

fn rect_bounds(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
    rect(left, top, right, bottom)
}

fn font(family: &str, point: f32, align: TextAlign) -> FontSpec {
    FontSpec {
        family: family.into(),
        point_size: point,
        weight: 400,
        italic: false,
        faces: Vec::new(),
        align,
    }
}

fn normal_font(family: &str, point: f32) -> FontSpec {
    font(family, point, TextAlign::Leading)
}

fn label_font(family: &str, point: f32) -> FontSpec {
    font(family, point * 0.75, TextAlign::Center)
}

fn centered_font(family: &str, point: f32) -> FontSpec {
    font(family, point, TextAlign::Center)
}

fn base_scene(width: f32, height: f32) -> RenderScene {
    RenderScene {
        size: Size { width, height },
        background: rgb(0xc0c0c0),
        background_material: None,
        nodes: Vec::new(),
        hit_regions: Vec::new(),
    }
}

fn push_frame(nodes: &mut Vec<SceneNode>, width: f32, height: f32) {
    for (inset, light, dark) in [
        (0.0, 0xc0c0c0, 0x000000),
        (1.0, 0xffffff, 0x808080),
        (3.0, 0x808080, 0xffffff),
    ] {
        for (bounds, value) in [
            (rect(inset, inset, width - inset - 1.0, inset + 1.0), light),
            (rect(inset, inset, inset + 1.0, height - inset - 1.0), light),
            (
                rect(inset, height - inset - 1.0, width - inset, height - inset),
                dark,
            ),
            (
                rect(width - inset - 1.0, inset, width - inset, height - inset),
                dark,
            ),
        ] {
            nodes.push(SceneNode::FillRect {
                rect: bounds,
                color: rgb(value),
                corner_radius: 0.0,
            });
        }
    }
}

fn push_arrow(nodes: &mut Vec<SceneNode>, x: f32, y: f32, up: bool, enabled: bool, pressed: bool) {
    for (bounds, value) in [
        (
            rect(x, y, x + 13.0, y + 1.0),
            if pressed { 0x404040 } else { 0xffffff },
        ),
        (
            rect(x, y, x + 1.0, y + 13.0),
            if pressed { 0x404040 } else { 0xffffff },
        ),
        (
            rect(x, y + 13.0, x + 14.0, y + 14.0),
            if pressed { 0xffffff } else { 0x404040 },
        ),
        (
            rect(x + 13.0, y, x + 14.0, y + 14.0),
            if pressed { 0xffffff } else { 0x404040 },
        ),
    ] {
        nodes.push(SceneNode::FillRect {
            rect: bounds,
            color: rgb(value),
            corner_radius: 0.0,
        });
    }
    let arrow = if enabled { 0x000000 } else { 0x808080 };
    let offset = if pressed { 1.0 } else { 0.0 };
    for row in 0..4 {
        let span = if up { row } else { 3 - row } as f32;
        nodes.push(SceneNode::FillRect {
            rect: rect(
                x + 6.0 - span + offset,
                y + 5.0 + row as f32 + offset,
                x + 7.0 + span + offset,
                y + 6.0 + row as f32 + offset,
            ),
            color: rgb(arrow),
            corner_radius: 0.0,
        });
    }
}

fn cursor_position(text: &str, cursor: Option<usize>) -> (u32, String) {
    let bytes = cursor
        .filter(|&index| index <= text.len() && text.is_char_boundary(index))
        .unwrap_or(text.len());
    let prefix = &text[..bytes];
    (prefix.encode_utf16().count() as u32, prefix.to_owned())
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

impl AbcBackend {
    pub(crate) fn new(
        settings: Settings,
        services: impl AbcLayoutServices + 'static,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        settings.validate()?;
        let metrics = Metrics::from_font_point(settings.font_point);
        Ok(Self {
            settings,
            model: UiModel::default(),
            gesture: Gesture::default(),
            scale: 1.0,
            anchor: Rect::default(),
            preedit_origin: None,
            candidate_origin: None,
            indicator_origin: None,
            candidate_layout: Layout::default(),
            candidate_text_widths: Vec::new(),
            metrics,
            preedit_width: MIN_INPUT_WIDTH,
            preedit_scroll: 0.0,
            services: Box::new(services),
        })
    }

    pub fn configure(&mut self, settings: Settings) -> Result<(), Box<dyn std::error::Error>> {
        settings.validate()?;
        self.settings = settings;
        self.metrics = Metrics::from_font_point(self.settings.font_point);
        Ok(())
    }

    pub fn window_origin(&self) -> (f32, f32) {
        self.candidate_origin
            .map(|(x, y)| (x as f32, y as f32))
            .unwrap_or_default()
    }

    fn clear_geometry(&mut self) {
        self.preedit_origin = None;
        self.candidate_origin = None;
        self.indicator_origin = None;
        self.candidate_layout = Layout::default();
        self.candidate_text_widths.clear();
        self.preedit_width = MIN_INPUT_WIDTH;
        self.preedit_scroll = 0.0;
    }

    pub(crate) fn update(&mut self, model: &UiModel) -> windows::core::Result<()> {
        if self.model.context.candidates != model.context.candidates
            || self.model.context.page != model.context.page
            || self.model.status.schema_id != model.status.schema_id
            || self.model.application != model.application
            || self.model.input_position != model.input_position
            || self.model.panel_position != model.panel_position
        {
            self.gesture.cancel();
            self.gesture.repaint = false;
        }
        self.model = model.clone();
        self.metrics = Metrics::from_font_point(self.settings.font_point);
        self.clear_geometry();
        if model.status.disabled {
            self.gesture.cancel();
            self.gesture.repaint = false;
            return Ok(());
        }
        let preedit_visible = !model.context.preedit.value.is_empty();
        let candidates_visible = !model.context.candidates.is_empty();
        let indicator_visible = !preedit_visible
            && !candidates_visible
            && model.context.auxiliary_kind == Some(AuxiliaryKind::AsciiMode)
            && !model.context.auxiliary.value.is_empty();
        if !preedit_visible && !candidates_visible && !indicator_visible {
            self.gesture.cancel();
            self.gesture.repaint = false;
            return Ok(());
        }
        let anchor = model.input_position.unwrap_or_else(cursor_fallback);
        self.anchor = anchor;
        let (scale, work) = self.services.environment(anchor)?;
        self.scale = scale;
        let work_px = work_rect(work);
        let anchor_px = anchor_rect(anchor);
        let max_width = (work.width / scale.max(0.01)).max(16.0);
        let font_point = self.settings.font_point;
        let input_size = if preedit_visible {
            let text_metrics = self.services.measure_text(&TextLayoutRequest {
                text: model.context.preedit.value.clone(),
                font: normal_font(&self.settings.font_face, font_point),
                max_width: None,
                ..Default::default()
            })?;
            self.metrics.input_height = self
                .metrics
                .input_height
                .max(text_metrics.height.ceil() + 2.0 * PAD);
            let desired = (text_metrics.width + PAD + 6.0 + 4.0).max(MIN_INPUT_WIDTH);
            self.preedit_width = desired.min(max_width.max(MIN_INPUT_WIDTH));
            let (_, prefix) =
                cursor_position(&model.context.preedit.value, model.context.preedit.cursor);
            let prefix_width = self
                .services
                .measure_text(&TextLayoutRequest {
                    text: prefix,
                    font: normal_font(&self.settings.font_face, font_point),
                    max_width: None,
                    ..Default::default()
                })?
                .width;
            let area_width = (self.preedit_width - 6.0 - PAD).max(1.0);
            self.preedit_scroll = (prefix_width - (area_width - 3.0)).max(0.0);
            (
                pixels(self.preedit_width, scale),
                pixels(self.metrics.input_height, scale),
            )
        } else {
            (0, 0)
        };
        let input_origin =
            preedit_visible.then(|| popup_position(&anchor_px, input_size, &work_px));
        self.preedit_origin = input_origin;
        if candidates_visible {
            let label_metrics = self.services.measure_text(&TextLayoutRequest {
                text: "数字".into(),
                font: label_font(&self.settings.font_face, font_point),
                max_width: None,
                ..Default::default()
            })?;
            self.metrics.label_width = self.metrics.label_width.max(label_metrics.width + 8.0);
            self.metrics.label_height = self
                .metrics
                .label_height
                .max(label_metrics.height.ceil() + 2.0);
            self.metrics.controls_height = self.metrics.label_height + 10.0;
            let mut text_widths = Vec::with_capacity(model.context.candidates.len());
            for (index, candidate) in model.context.candidates.iter().enumerate() {
                let text = format!("{}:{}", index + 1, candidate.text);
                let text_metrics = self.services.measure_text(&TextLayoutRequest {
                    text,
                    font: normal_font(&self.settings.font_face, font_point),
                    max_width: None,
                    ..Default::default()
                })?;
                // The em size excludes font line spacing and can clip descenders
                // when DirectWrite clips drawing to the row rectangle.
                self.metrics.row = self.metrics.row.max(text_metrics.height.ceil() + 2.0);
                self.candidate_text_widths.push(text_metrics.width);
                let comment_width = if self.settings.show_comment && !candidate.comment.is_empty() {
                    let comment_metrics = self.services.measure_text(&TextLayoutRequest {
                        text: candidate.comment.clone(),
                        font: font(&self.settings.font_face, font_point, TextAlign::Trailing),
                        max_width: None,
                        ..Default::default()
                    })?;
                    self.metrics.row = self.metrics.row.max(comment_metrics.height.ceil() + 2.0);
                    GAP + comment_metrics.width
                } else {
                    0.0
                };
                text_widths.push(text_metrics.width + comment_width);
            }
            let layout = Layout::candidates(&text_widths, max_width, &self.metrics);
            let candidate_size = (pixels(layout.width, scale), pixels(layout.height, scale));
            let origin = if let Some(input) = input_origin {
                candidate_position(
                    input,
                    input_size.0,
                    candidate_size,
                    pixels(GAP, scale),
                    &work_px,
                )
            } else {
                popup_position(&anchor_px, candidate_size, &work_px)
            };
            self.candidate_origin = Some(origin);
            self.candidate_layout = layout;
        }
        if indicator_visible {
            let side = pixels(self.metrics.indicator_size, scale);
            self.indicator_origin = Some(popup_position(&anchor_px, (side, side), &work_px));
        }
        Ok(())
    }

    fn presentation(&self, size: (f32, f32), origin: (i32, i32)) -> RenderPresentation {
        RenderPresentation {
            size,
            input_position: self.anchor,
            panel_position: self.model.panel_position,
            placement_above: None,
            fullscreen: false,
            antialias_mode: if self.settings.antialiasing {
                AntialiasMode::Default
            } else {
                AntialiasMode::Aliased
            },
            corner_style: Default::default(),
            explicit_origin: Some(origin),
            scale: Some(self.scale),
        }
    }

    fn preedit_scene(&self) -> RenderScene {
        let width = self.preedit_width;
        let height = self.metrics.input_height;
        let mut scene = base_scene(width, height);
        push_frame(&mut scene.nodes, width, height);
        let preedit = &self.model.context.preedit;
        let (caret, _) = cursor_position(&preedit.value, preedit.cursor);
        let area = rect(PAD, PAD, width - 6.0, height - PAD);
        let text_node = SceneNode::Text {
            rect: Rect {
                x: area.x - self.preedit_scroll,
                y: area.y,
                width: 4096.0,
                height: area.height,
            },
            text: preedit.value.clone(),
            font: normal_font(&self.settings.font_face, self.settings.font_point),
            color: rgb(0x000000),
            flow: Default::default(),
            line_spacing: None,
            caret: Some(TextCaret {
                position: caret,
                color: rgb(0x3fc0c0),
            }),
        };
        scene.nodes.push(SceneNode::Clip {
            rect: area,
            children: vec![text_node],
        });
        scene
    }

    fn candidate_scene(&self) -> RenderScene {
        let layout = &self.candidate_layout;
        let (width, height) = (layout.width, layout.height);
        let mut scene = base_scene(width, height);
        push_frame(&mut scene.nodes, width, height);
        scene.nodes.push(SceneNode::Text {
            rect: layout.label_rect,
            text: "数字".into(),
            font: label_font(&self.settings.font_face, self.settings.font_point),
            color: rgb(0x000080),
            flow: Default::default(),
            line_spacing: None,
            caret: None,
        });
        for cell in &layout.cells {
            let usable = enabled(&self.model, cell.hit);
            let pressed = self.gesture.pressed == Some(cell.hit);
            let bounds = rect_bounds(cell.left, cell.top, cell.right, cell.bottom);
            let id = match cell.hit {
                Hit::Candidate(index) => format!("candidate:{index}"),
                Hit::Previous => "page:previous".into(),
                Hit::Next => "page:next".into(),
                Hit::PreviousDecorative => "decoration:previous".into(),
                Hit::NextDecorative => "decoration:next".into(),
            };
            scene.hit_regions.push(HitRegion { id, rect: bounds });
            let highlighted =
                matches!(cell.hit, Hit::Candidate(i) if i == self.model.context.highlighted);
            if pressed {
                scene.nodes.push(SceneNode::FillRect {
                    rect: bounds,
                    color: rgb(0xa0a0a0),
                    corner_radius: 0.0,
                });
            }
            match cell.hit {
                Hit::Candidate(index) => {
                    let Some(candidate) = self.model.context.candidates.get(index) else {
                        continue;
                    };
                    let show_comment = self.settings.show_comment && !candidate.comment.is_empty();
                    let text_width = self.candidate_text_widths[index].min(bounds.width);
                    scene.nodes.push(SceneNode::Text {
                        rect: Rect {
                            width: if show_comment {
                                text_width
                            } else {
                                bounds.width
                            },
                            ..bounds
                        },
                        text: format!("{}:{}", index + 1, candidate.text),
                        font: normal_font(&self.settings.font_face, self.settings.font_point),
                        color: if !usable {
                            rgb(0x808080)
                        } else if highlighted {
                            scene_color(self.settings.highlight_rgba())
                        } else {
                            rgb(0x800080)
                        },
                        flow: Default::default(),
                        line_spacing: None,
                        caret: None,
                    });
                    let comment_left = bounds.x + text_width + GAP;
                    if show_comment && comment_left < cell.right {
                        scene.nodes.push(SceneNode::Text {
                            rect: rect(comment_left, cell.top, cell.right, cell.bottom),
                            text: candidate.comment.clone(),
                            font: font(
                                &self.settings.font_face,
                                self.settings.font_point,
                                TextAlign::Trailing,
                            ),
                            color: rgb(0x606060),
                            flow: Default::default(),
                            line_spacing: None,
                            caret: None,
                        });
                    }
                }
                Hit::Previous | Hit::Next | Hit::PreviousDecorative | Hit::NextDecorative => {
                    let up = matches!(cell.hit, Hit::Previous | Hit::PreviousDecorative);
                    push_arrow(&mut scene.nodes, cell.left, cell.top, up, usable, pressed);
                    if matches!(cell.hit, Hit::PreviousDecorative | Hit::NextDecorative) {
                        let y = cell.top + if up { 3.0 } else { 10.0 };
                        let offset = if pressed { 1.0 } else { 0.0 };
                        scene.nodes.push(SceneNode::FillRect {
                            rect: rect(
                                cell.left + 3.0 + offset,
                                y + offset,
                                cell.left + 10.0 + offset,
                                y + 1.0 + offset,
                            ),
                            color: rgb(if usable { 0x000000 } else { 0x808080 }),
                            corner_radius: 0.0,
                        });
                    }
                }
            }
        }
        scene
    }

    fn indicator_scene(&self) -> RenderScene {
        let side = self.metrics.indicator_size;
        let mut scene = base_scene(side, side);
        push_frame(&mut scene.nodes, side, side);
        scene.nodes.push(SceneNode::Text {
            rect: rect(PAD, PAD, side - PAD, side - PAD),
            text: if self.model.status.ascii_mode {
                "英".into()
            } else {
                "中".into()
            },
            font: centered_font(&self.settings.font_face, self.settings.font_point),
            color: rgb(0x800080),
            flow: Default::default(),
            line_spacing: None,
            caret: None,
        });
        scene
    }

    fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        let origin = self.candidate_origin?;
        let local_x = (x as f32 - origin.0 as f32) / self.scale;
        let local_y = (y as f32 - origin.1 as f32) / self.scale;
        if local_x < 0.0
            || local_y < 0.0
            || local_x >= self.candidate_layout.width
            || local_y >= self.candidate_layout.height
        {
            return None;
        }
        self.candidate_layout
            .hit(local_x, local_y)
            .filter(|hit| enabled(&self.model, *hit))
    }
}

impl UiBackend for AbcBackend {
    type Error = windows::core::Error;

    fn name(&self) -> &'static str {
        "abc"
    }

    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
        AbcBackend::update(self, model)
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
        match event {
            PointerEvent::Move { .. } => {
                self.gesture.hovered = hit;
                if self.gesture.pressed != hit && self.gesture.pressed.is_some() {
                    self.gesture.pressed = None;
                    self.gesture.repaint = true;
                }
                None
            }
            PointerEvent::LeftPress { .. } => {
                if let Some(hit) = hit {
                    if self.gesture.pressed != Some(hit) {
                        self.gesture.pressed = Some(hit);
                        self.gesture.repaint = true;
                    }
                } else if self.gesture.pressed.take().is_some() {
                    self.gesture.repaint = true;
                }
                None
            }
            PointerEvent::LeftRelease { .. } => {
                let pressed = self.gesture.pressed.take()?;
                self.gesture.repaint = true;
                if hit != Some(pressed) || !enabled(&self.model, pressed) {
                    return None;
                }
                Some(match pressed {
                    Hit::Candidate(index) => UiAction::SelectCandidate(index),
                    Hit::Previous | Hit::PreviousDecorative => {
                        UiAction::ScrollCandidates { down: false }
                    }
                    Hit::Next | Hit::NextDecorative => UiAction::ScrollCandidates { down: true },
                })
            }
            PointerEvent::LeftClick { .. } => {
                self.gesture.repaint = true;
                match hit? {
                    Hit::Candidate(index) => Some(UiAction::SelectCandidate(index)),
                    Hit::Previous | Hit::PreviousDecorative => {
                        Some(UiAction::ScrollCandidates { down: false })
                    }
                    Hit::Next | Hit::NextDecorative => {
                        Some(UiAction::ScrollCandidates { down: true })
                    }
                }
            }
            PointerEvent::Wheel { delta, .. } => (delta != 0
                && !self.model.context.candidates.is_empty())
            .then_some(UiAction::MoveCandidate { down: delta < 0 }),
            PointerEvent::Leave => {
                if self.gesture.pressed.take().is_some() || self.gesture.hovered.take().is_some() {
                    self.gesture.repaint = true;
                }
                None
            }
            PointerEvent::Cancel => {
                self.gesture.cancel();
                None
            }
        }
    }

    fn render_surfaces(&self) -> Vec<RenderSurface> {
        let mut surfaces = Vec::new();
        if let Some(origin) = self.preedit_origin {
            let scene = self.preedit_scene();
            let size = (scene.size.width, scene.size.height);
            surfaces.push(RenderSurface {
                id: PREEDIT_SURFACE,
                scene,
                presentation: self.presentation(size, origin),
            });
        }
        if self.candidate_origin.is_some() && !self.candidate_layout.cells.is_empty() {
            if let Some(origin) = self.candidate_origin {
                let scene = self.candidate_scene();
                let size = (scene.size.width, scene.size.height);
                surfaces.push(RenderSurface {
                    id: CANDIDATE_SURFACE,
                    scene,
                    presentation: self.presentation(size, origin),
                });
            }
        }
        if let Some(origin) = self.indicator_origin {
            let scene = self.indicator_scene();
            let size = (scene.size.width, scene.size.height);
            surfaces.push(RenderSurface {
                id: MODE_SURFACE,
                scene,
                presentation: self.presentation(size, origin),
            });
        }
        surfaces
    }

    fn take_repaint_request(&mut self) -> bool {
        std::mem::take(&mut self.gesture.repaint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::{Candidate, Text};
    use crate::protocol::view::HostUiPort;
    use crate::transport::local::local_ui_link;
    use crate::ui::UiSession;
    use crate::ui::render::UiRenderer;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindow, MSG, PM_NOREMOVE, PeekMessageW, WM_APP,
    };

    struct TestShell {
        view: AbcBackend,
        renderer: Rc<RefCell<HwndDirect2DRenderer>>,
    }

    impl TestShell {
        fn new(thread: u32, theme: u32, repaint: u32) -> Result<Self, Box<dyn std::error::Error>> {
            let renderer = Rc::new(RefCell::new(HwndDirect2DRenderer::new(
                "SimSun", 12.0, thread, theme, repaint,
            )?));
            let services = AbcServices::from_renderer(Rc::clone(&renderer));
            let view = AbcBackend::new(Settings::default(), services)?;
            Ok(Self { view, renderer })
        }
    }

    impl UiBackend for TestShell {
        type Error = windows::core::Error;

        fn name(&self) -> &str {
            UiBackend::name(&self.view)
        }

        fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
            UiBackend::update(&mut self.view, model)?;
            let surfaces = self.view.render_surfaces();
            let mut shown = Vec::new();
            {
                let mut renderer = self.renderer.borrow_mut();
                for surface in &surfaces {
                    surface
                        .scene
                        .validate(renderer.capabilities())
                        .map_err(|message| {
                            windows::core::Error::new(
                                windows::core::HRESULT(0x80004005u32 as i32),
                                message,
                            )
                        })?;
                    UiRenderer::present(
                        &mut *renderer,
                        surface.id,
                        &surface.scene,
                        surface.presentation,
                    )?;
                    shown.push(surface.id);
                }
                for id in renderer.surface_ids() {
                    if !shown.contains(&id) {
                        UiRenderer::hide(&mut *renderer, id)?;
                    }
                }
            }
            Ok(())
        }

        fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
            UiBackend::handle_pointer(&mut self.view, event)
        }

        fn render_surfaces(&self) -> Vec<RenderSurface> {
            UiBackend::render_surfaces(&self.view)
        }

        fn take_repaint_request(&mut self) -> bool {
            UiBackend::take_repaint_request(&mut self.view)
        }
    }

    #[test]
    fn hidden_native_abc_presents_three_windows_and_selects_candidates()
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
        let shell = TestShell::new(thread, WM_APP + 90, WM_APP + 91)?;
        shell.renderer.borrow_mut().set_suppress_show(true);
        let (mut host, link) = local_ui_link();
        let mut session = UiSession::new(link, shell);
        let mut model = UiModel {
            revision: 1,
            input_position: Some(Rect {
                x: 100.0,
                y: 100.0,
                width: 1.0,
                height: 20.0,
            }),
            ..Default::default()
        };
        model.context.preedit = Text {
            value: "ni".into(),
            cursor: Some(2),
            ..Default::default()
        };
        model.context.candidates = vec![
            Candidate {
                label: "1".into(),
                text: "你".into(),
                comment: String::new(),
            },
            Candidate {
                label: "2".into(),
                text: "泥".into(),
                comment: String::new(),
            },
        ];
        model.context.total_pages = 1;
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        let (scale, candidate_origin, cell, hwnd, preedit_width) = {
            let backend = session.ui().backend();
            let surfaces = backend.view.render_surfaces();
            assert_eq!(surfaces.len(), 2);
            let preedit = surfaces
                .iter()
                .find(|surface| surface.id == PREEDIT_SURFACE)
                .unwrap();
            let preedit_width = backend.view.preedit_width;
            assert_eq!(
                (preedit.scene.size.width, preedit.scene.size.height),
                (preedit_width, backend.view.metrics.input_height)
            );
            assert!(preedit_width >= MIN_INPUT_WIDTH && preedit_width < 173.0);
            assert!(preedit.scene.nodes.iter().any(|node| matches!(
                node,
                SceneNode::Clip { children, .. } if children.iter().any(|child| matches!(
                    child,
                    SceneNode::Text { text, caret: Some(_), .. } if text == "ni"
                ))
            )));
            let candidates = surfaces
                .iter()
                .find(|surface| surface.id == CANDIDATE_SURFACE)
                .unwrap();
            assert_eq!(
                (candidates.scene.size.width, candidates.scene.size.height),
                (
                    backend.view.candidate_layout.width,
                    2.0 * backend.view.metrics.row + 1.0 + backend.view.metrics.controls_height
                )
            );
            assert!(
                candidates.scene.size.width >= crate::ui::backends::abc::MIN_CANDIDATE_WIDTH
                    && candidates.scene.size.width < 127.0
            );
            let candidate_colors: Vec<(&str, (u8, u8, u8))> = candidates
                .scene
                .nodes
                .iter()
                .filter_map(|node| match node {
                    SceneNode::Text { text, color, .. } if text == "1:你" || text == "2:泥" => {
                        Some((text.as_str(), (color.red, color.green, color.blue)))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(candidate_colors.len(), 2);
            assert!(candidate_colors.contains(&("1:你", (0x00, 0x00, 0xff))));
            assert!(candidate_colors.contains(&("2:泥", (0x80, 0x00, 0x80))));
            assert_eq!(candidates.scene.hit_regions.len(), 6);
            let renderer = backend.renderer.borrow();
            let preedit_origin = renderer.surface_origin(PREEDIT_SURFACE).unwrap();
            let candidate_origin = renderer.surface_origin(CANDIDATE_SURFACE).unwrap();
            let scale = backend.view.scale;
            assert_eq!(
                candidate_origin.0,
                preedit_origin.0 + pixels(preedit_width, scale) + pixels(GAP, scale)
            );
            assert!(renderer.surface_hwnd(PREEDIT_SURFACE).is_some());
            let hwnd = renderer.surface_hwnd(CANDIDATE_SURFACE).unwrap();
            assert!(renderer.surface_hwnd(CANDIDATE_SURFACE).is_some());
            let cell = *backend
                .view
                .candidate_layout
                .cells
                .iter()
                .find(|cell| cell.hit == Hit::Candidate(1))
                .unwrap();
            (scale, candidate_origin, cell, hwnd, preedit_width)
        };
        let x = candidate_origin.0 + ((cell.left + 4.0) * scale).round() as i32;
        let y = candidate_origin.1 + ((cell.top + 4.0) * scale).round() as i32;
        assert!(
            !session
                .handle_pointer(PointerEvent::LeftPress { x, y })
                .unwrap()
        );
        let pressed_scene = session.ui().backend().view.render_surfaces();
        let pressed_candidates = pressed_scene
            .iter()
            .find(|surface| surface.id == CANDIDATE_SURFACE)
            .unwrap();
        assert!(pressed_candidates.scene.nodes.iter().any(|node| matches!(
            node,
            SceneNode::FillRect { color, .. }
                if color.red == 0xa0 && color.green == 0xa0 && color.blue == 0xa0
        )));
        assert!(
            session
                .handle_pointer(PointerEvent::LeftRelease { x, y })
                .unwrap()
        );
        let selected = host.try_intent().unwrap().unwrap();
        assert_eq!(selected.revision, 1);
        assert_eq!(selected.action, UiAction::SelectCandidate(1));
        session.flush_ui().unwrap();

        // Page controls act on release and report the engine paging action.
        model.revision = 2;
        model.context.total_pages = 2;
        model.context.highlighted = 1;
        model.context.candidates[0].text = "你 jgy".into();
        model.context.candidates[0].comment = "这是候选注释 comment jgy".into();
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        let (scale, origin, next) = {
            let backend = session.ui().backend();
            let scene = backend.view.candidate_scene();
            assert!(scene.size.width > super::super::MIN_CANDIDATE_WIDTH);
            let highlighted_color = scene
                .nodes
                .iter()
                .find_map(|node| match node {
                    SceneNode::Text { text, color, .. } if text == "2:泥" => {
                        Some((color.red, color.green, color.blue))
                    }
                    _ => None,
                })
                .unwrap();
            assert_eq!(highlighted_color, (0x00, 0x00, 0xff));
            let normal_color = scene
                .nodes
                .iter()
                .find_map(|node| match node {
                    SceneNode::Text { text, color, .. } if text == "1:你 jgy" => {
                        Some((color.red, color.green, color.blue))
                    }
                    _ => None,
                })
                .unwrap();
            assert_eq!(normal_color, (0x80, 0x00, 0x80));
            let (bounds, text, font) = scene
                .nodes
                .iter()
                .find_map(|node| match node {
                    SceneNode::Text {
                        rect, text, font, ..
                    } if text == "这是候选注释 comment jgy" => {
                        Some((*rect, text.clone(), font.clone()))
                    }
                    _ => None,
                })
                .expect("candidate comment must be rendered");
            assert_eq!(font.align, TextAlign::Trailing);
            assert_eq!(bounds.x + bounds.width, scene.size.width - PAD);
            let candidate_bounds = scene
                .nodes
                .iter()
                .find_map(|node| match node {
                    SceneNode::Text { rect, text, .. } if text == "1:你 jgy" => Some(*rect),
                    _ => None,
                })
                .unwrap();
            assert!(candidate_bounds.x + candidate_bounds.width + GAP <= bounds.x);
            let measured = backend
                .renderer
                .borrow_mut()
                .measure_layout(&TextLayoutRequest {
                    text,
                    font,
                    max_width: None,
                    ..Default::default()
                })?;
            assert!(bounds.width >= measured.width);
            assert!(bounds.height >= measured.height.ceil() + 2.0);
            for node in &scene.nodes {
                if let SceneNode::Text {
                    rect, text, font, ..
                } = node
                {
                    let measured =
                        backend
                            .renderer
                            .borrow()
                            .measure_layout(&TextLayoutRequest {
                                text: text.clone(),
                                font: font.clone(),
                                max_width: None,
                                ..Default::default()
                            })?;
                    assert!(rect.height >= measured.height.ceil() + 2.0, "{text}");
                }
            }
            let origin = backend
                .renderer
                .borrow()
                .surface_origin(CANDIDATE_SURFACE)
                .unwrap();
            let next = *backend
                .view
                .candidate_layout
                .cells
                .iter()
                .find(|cell| cell.hit == Hit::Next)
                .unwrap();
            (backend.view.scale, origin, next)
        };
        let x = origin.0 + (((next.left + next.right) / 2.0) * scale).round() as i32;
        let y = origin.1 + (((next.top + next.bottom) / 2.0) * scale).round() as i32;
        assert!(
            !session
                .handle_pointer(PointerEvent::LeftPress { x, y })
                .unwrap()
        );
        assert!(
            session
                .handle_pointer(PointerEvent::LeftRelease { x, y })
                .unwrap()
        );
        assert_eq!(
            host.try_intent().unwrap().unwrap().action,
            UiAction::ScrollCandidates { down: true }
        );
        session.flush_ui().unwrap();

        // Hiding comments also removes their contribution to the window width;
        // live reload of the highlight color recolors only the active candidate.
        let custom: Settings = toml::from_str("highlight_color='#123456'").unwrap();
        session.ui_mut().backend_mut().view.configure(Settings {
            show_comment: false,
            highlight_color: custom.highlight_color,
            ..Default::default()
        })?;
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();
        let scene = session.ui().backend().view.candidate_scene();
        assert_eq!(scene.size.width, super::super::MIN_CANDIDATE_WIDTH);
        assert!(!scene.nodes.iter().any(|node| matches!(
            node, SceneNode::Text { text, .. } if text == "这是候选注释 comment jgy"
        )));
        let highlighted_color = scene
            .nodes
            .iter()
            .find_map(|node| match node {
                SceneNode::Text { text, color, .. } if text == "2:泥" => {
                    Some((color.red, color.green, color.blue))
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(highlighted_color, (0x12, 0x34, 0x56));

        // The independent square mode indicator replaces candidates/preedit.
        model.revision = 3;
        model.context = Default::default();
        model.context.auxiliary = Text::new("英文");
        model.context.auxiliary_kind = Some(AuxiliaryKind::AsciiMode);
        model.status.ascii_mode = true;
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        let surfaces = session.ui().backend().view.render_surfaces();
        assert_eq!(surfaces.len(), 1);
        assert_eq!(surfaces[0].id, MODE_SURFACE);
        assert_eq!(
            (surfaces[0].scene.size.width, surfaces[0].scene.size.height),
            (40.0, 40.0)
        );
        assert!(surfaces[0].scene.nodes.iter().any(|node| matches!(
            node,
            SceneNode::Text { text, .. } if text == "英"
        )));

        model.revision = 4;
        model.context = Default::default();
        model.context.preedit = Text::new("a");
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().backend().view.render_surfaces().len(), 1);
        assert_eq!(
            session.ui().backend().view.render_surfaces()[0].id,
            PREEDIT_SURFACE
        );

        // Font changes reconfigure measurement and resize both windows; the
        // minimum dimensions still apply for short content.
        model.revision = 5;
        model.context = Default::default();
        model.context.preedit = Text {
            value: "ni".into(),
            cursor: Some(2),
            ..Default::default()
        };
        model.context.candidates = vec![
            Candidate {
                label: "1".into(),
                text: "你".into(),
                comment: String::new(),
            },
            Candidate {
                label: "2".into(),
                text: "泥".into(),
                comment: String::new(),
            },
        ];
        host.publish_model(model).unwrap();
        session.flush_ui().unwrap();
        let small = session.ui().backend().view.render_surfaces();
        let small_candidate_height = small
            .iter()
            .find(|surface| surface.id == CANDIDATE_SURFACE)
            .unwrap()
            .scene
            .size
            .height;
        let settings = Settings {
            font_point: 24.0,
            ..Default::default()
        };
        {
            let backend = session.ui_mut().backend_mut();
            backend
                .renderer
                .borrow_mut()
                .configure(&settings.font_face, settings.font_point)?;
            backend.view.configure(settings)?;
        }
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();
        let large = session.ui().backend().view.render_surfaces();
        let large_preedit = large
            .iter()
            .find(|surface| surface.id == PREEDIT_SURFACE)
            .unwrap();
        let large_candidate = large
            .iter()
            .find(|surface| surface.id == CANDIDATE_SURFACE)
            .unwrap();
        assert!(large_preedit.scene.size.height >= 42.0);
        let metrics = session.ui().backend().view.metrics;
        assert_eq!(
            large_candidate.scene.size.height,
            2.0 * metrics.row + 1.0 + metrics.controls_height
        );
        assert!(large_candidate.scene.size.height > small_candidate_height);
        assert!(large_preedit.scene.size.width >= preedit_width);
        let _ = preedit_width;
        drop(session);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
        Ok(())
    }
}
