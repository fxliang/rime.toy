//! Legacy UI: WeaselUI-compatible layout and style semantics.
//!
//! The backend owns layout, hit testing and scene construction. The UI shell
//! owns the native DirectComposition renderer and presents the resulting scene.

use crate::protocol::model::{Rect, SchemaIcons, UiModel};
use crate::ui::render::{RenderPresentation, RenderScene};
use crate::ui::renderers::placement;
use crate::ui::{PointerEvent, UiAction, UiBackend};

mod color;
mod label;
mod layout;
mod preedit;
mod primitives;
pub mod settings;
use crate::ui::theme;
pub(crate) mod services;
pub(crate) use services::WindowsLegacyServices;

pub use label::LabelFormat;
pub use layout::CompositionLayout;
pub use primitives::{Color, Insets, LineSpacing, StatusIcon, TextFlow, TextMetrics, TextWrap};
use settings::{AntialiasMode, AsciiTipMode, CornerStyle, FontFace, LayoutSettings};
pub use theme::apps_use_dark_mode;

#[derive(Clone, Debug, PartialEq)]
pub struct CompositionStyle {
    pub preedit_type: settings::PreeditType,
    pub font_files: Vec<std::path::PathBuf>,
    pub click_to_capture: bool,
    pub vertical_right_to_left: bool,
    pub vertical_auto_reverse: bool,
    pub(super) reversed: bool,
    /// UI-local hover decoration; never populated from configuration or IPC.
    pub(super) hovered: Option<usize>,
    pub(super) pressed: Option<usize>,
    pub hover_type: settings::HoverType,
    pub layout: CompositionLayout,
    pub font_size: f32,
    pub label_font_size: f32,
    pub comment_font_size: f32,
    pub font_faces: Vec<FontFace>,
    pub label_font_faces: Vec<FontFace>,
    pub comment_font_faces: Vec<FontFace>,
    pub label_format: LabelFormat,
    pub mark_text: String,
    pub paging_on_scroll: bool,
    pub antialias_mode: AntialiasMode,
    pub vertical_text_left_to_right: bool,
    pub vertical_text_with_wrap: bool,
    pub candidate_abbreviate_length: usize,
    pub ascii_tip_mode: AsciiTipMode,
    pub ascii_tip_follow_cursor: bool,
    pub layout_settings: LayoutSettings,
    pub corner_style: CornerStyle,
    pub colors: Palette,
    pub dark_colors: Option<Palette>,
    pub candidate_limit: usize,
    pub candidate_spacing: f32,
    /// Fixed non-fullscreen width in logical pixels; zero fits the content.
    pub width: f32,
    /// Current monitor work area in DIPs, separate from configured text limits.
    pub work_area_size: (f32, f32),
}

impl Default for CompositionStyle {
    fn default() -> Self {
        Self {
            preedit_type: Default::default(),
            font_files: Vec::new(),
            click_to_capture: false,
            vertical_right_to_left: false,
            vertical_auto_reverse: false,
            reversed: false,
            hovered: None,
            pressed: None,
            hover_type: settings::HoverType::None,
            layout: CompositionLayout::Vertical,
            font_size: 16.0,
            label_font_size: 16.0,
            comment_font_size: 16.0,
            font_faces: vec![FontFace::default()],
            label_font_faces: vec![FontFace::default()],
            comment_font_faces: vec![FontFace::default()],
            label_format: LabelFormat::default(),
            mark_text: String::new(),
            paging_on_scroll: false,
            antialias_mode: AntialiasMode::default(),
            vertical_text_left_to_right: false,
            vertical_text_with_wrap: false,
            candidate_abbreviate_length: 0,
            ascii_tip_mode: AsciiTipMode::default(),
            ascii_tip_follow_cursor: false,
            layout_settings: LayoutSettings::default(),
            corner_style: CornerStyle::Circular,
            colors: Palette::default(),
            dark_colors: None,
            candidate_limit: 100,
            candidate_spacing: 4.0,
            width: 0.0,
            work_area_size: (900.0, 600.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub text: Color,
    pub selected_text: Color,
    pub selected_text_background: Color,
    pub background: Color,
    pub border: Color,
    pub candidate: Color,
    pub candidate_background: Color,
    pub candidate_border: Color,
    pub highlighted_border: Color,
    pub label: Color,
    pub comment: Color,
    pub highlighted: Color,
    pub highlighted_label: Color,
    pub highlighted_comment: Color,
    pub highlight: Color,
    pub shadow: Color,
    pub selected_shadow: Color,
    pub candidate_shadow: Color,
    pub highlighted_shadow: Color,
    pub highlighted_mark: Color,
    pub previous_page: Color,
    pub next_page: Color,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            text: Color(245, 245, 245, 255),
            selected_text: Color(255, 255, 255, 255),
            selected_text_background: Color(58, 105, 170, 255),
            background: Color(30, 30, 30, 238),
            border: Color(100, 100, 100, 255),
            candidate: Color(245, 245, 245, 255),
            candidate_background: Color::TRANSPARENT,
            candidate_border: Color::TRANSPARENT,
            highlighted_border: Color::TRANSPARENT,
            label: Color(165, 165, 165, 255),
            comment: Color(165, 165, 165, 255),
            highlighted: Color(255, 255, 255, 255),
            highlighted_label: Color(255, 255, 255, 255),
            highlighted_comment: Color(210, 210, 210, 255),
            highlight: Color(58, 105, 170, 255),
            shadow: Color::TRANSPARENT,
            selected_shadow: Color::TRANSPARENT,
            candidate_shadow: Color::TRANSPARENT,
            highlighted_shadow: Color::TRANSPARENT,
            highlighted_mark: Color::TRANSPARENT,
            previous_page: Color::TRANSPARENT,
            next_page: Color::TRANSPARENT,
        }
    }
}

/// Window-level data needed to place and rasterize a renderer scene.
/// It deliberately excludes legacy commands and cached DirectWrite layouts.
pub type ScenePresentation = RenderPresentation;

pub trait LegacyLayoutServices {
    type Error;
    /// Build before swapping; unsupported hosts must reject requested files.
    fn configure_fonts(&mut self, files: &[std::path::PathBuf]) -> std::io::Result<()> {
        if files.is_empty() {
            Ok(())
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "local fonts unsupported by this host",
            ))
        }
    }
    fn measure_text(
        &self,
        text: &str,
        faces: &[FontFace],
        size: f32,
        flow: TextFlow,
    ) -> Result<TextMetrics, Self::Error>;
    fn work_area(&self) -> Rect;
    fn window_origin(&self) -> (f32, f32);
    fn scale(&self) -> f32 {
        1.0
    }
    fn set_input_position(&mut self, rect: Rect);
    fn set_schema_icons(&mut self, _icons: &SchemaIcons) {}
    fn pointer_position(&self) -> Option<(f32, f32)> {
        None
    }
    fn set_visible(&mut self, visible: bool) -> Result<(), Self::Error>;
}

/// Legacy backend layout and interaction. Rendering is owned by the UI shell.
pub struct LegacyBackend<H: LegacyLayoutServices> {
    host: H,
    style: CompositionStyle,
    schema_styles: Option<crate::ui::config::LegacyConfig>,
    schema_id: String,
    application: Option<String>,
    dark_mode: bool,
    input_position: Rect,
    candidate_hits: Vec<(usize, Rect)>,
    page_hits: Vec<(bool, Rect)>,
    highlighted: usize,
    last_pointer: Option<(i32, i32)>,
    hover_context: Option<crate::protocol::model::InputContext>,
    hovered: Option<usize>,
    repaint_requested: bool,
    reversed: bool,
    sticky: placement::Sticky,
    frame_size: (f32, f32),
    presentation_id: u64,
    composition_key: String,
    pressed: Option<PressedCandidate>,
    scene: Option<RenderScene>,
    presentation: Option<ScenePresentation>,
    last_model: Option<UiModel>,
}

struct PressedCandidate {
    index: usize,
    candidates: Vec<crate::protocol::model::Candidate>,
    page: usize,
    composition_key: String,
    since: std::time::Instant,
}

impl<H: LegacyLayoutServices> LegacyBackend<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            style: CompositionStyle::default(),
            schema_styles: None,
            schema_id: String::new(),
            application: None,
            dark_mode: false,
            input_position: Rect::default(),
            candidate_hits: Vec::new(),
            page_hits: Vec::new(),
            highlighted: 0,
            last_pointer: None,
            hover_context: None,
            hovered: None,
            repaint_requested: false,
            reversed: false,
            sticky: placement::Sticky::default(),
            frame_size: (0.0, 0.0),
            presentation_id: 0,
            composition_key: String::new(),
            pressed: None,
            scene: None,
            presentation: None,
            last_model: None,
        }
    }
    pub fn style(&self) -> &CompositionStyle {
        &self.style
    }
    pub fn reload_config(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        let config = crate::ui::config::UiConfig::reload_legacy_config(path)?;
        self.set_config(config)?;
        self.hovered = None;
        self.last_pointer = None;
        Ok(())
    }

    pub fn set_style(&mut self, style: CompositionStyle) -> std::io::Result<()> {
        self.host.configure_fonts(&style.font_files)?;
        self.style = style;
        self.schema_styles = None;
        self.sticky.reset();
        self.pressed = None;
        Ok(())
    }

    pub fn set_config(&mut self, config: crate::ui::config::LegacyConfig) -> std::io::Result<()> {
        self.host
            .configure_fonts(&config.global_style().font_files)?;
        self.style = config
            .style_for_application(&self.schema_id, self.application.as_deref())
            .clone();
        self.schema_styles = Some(config);
        self.sticky.reset();
        self.pressed = None;
        self.hovered = None;
        self.last_pointer = None;
        Ok(())
    }
    /// Returns whether the current model needs repainting.
    pub fn set_dark_mode(&mut self, dark: bool) -> bool {
        let changed = self.dark_mode != dark;
        self.dark_mode = dark;
        changed
            && self
                .style
                .dark_colors
                .as_ref()
                .is_some_and(|p| p != &self.style.colors)
    }
    pub fn host(&self) -> &H {
        &self.host
    }
    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }
    pub fn presentation_id(&self) -> u64 {
        self.presentation_id
    }
    /// Capture is a UI-local side effect, performed later outside the mouse
    /// hook. Match the highlighted row, otherwise the whole visible surface.
    pub fn capture_target(&self, x: i32, y: i32) -> Option<Rect> {
        if !self.style.click_to_capture || self.candidate_hits.is_empty() {
            return None;
        }
        let origin = self.host.window_origin();
        let scale = self.host.scale();
        let x = (x as f32 - origin.0) / scale;
        let y = (y as f32 - origin.1) / scale;
        let contains = |r: Rect| x >= r.x && y >= r.y && x < r.x + r.width && y < r.y + r.height;
        let panel = Rect {
            width: self.frame_size.0,
            height: self.frame_size.1,
            ..Default::default()
        };
        if !contains(panel) {
            return None;
        }
        Some(
            self.candidate_hits
                .iter()
                .find(|(i, r)| *i == self.highlighted && contains(*r))
                .map_or(panel, |(_, r)| *r),
        )
    }
}

impl<H: LegacyLayoutServices> UiBackend for LegacyBackend<H> {
    type Error = H::Error;
    fn name(&self) -> &'static str {
        "legacy"
    }
    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
        self.last_model = Some(model.clone());
        let application = model
            .application
            .as_ref()
            .map(|app| app.executable.to_lowercase());
        if self.schema_id != model.status.schema_id || self.application != application {
            self.sticky.reset();
            self.pressed = None;
            self.schema_id.clone_from(&model.status.schema_id);
            self.application = application;
            if let Some(config) = &self.schema_styles {
                self.style = config
                    .style_for_application(&self.schema_id, self.application.as_deref())
                    .clone();
                crate::startup::event(format_args!(
                    "UI SCHEMA STYLE schema={} app={:?} override={}",
                    self.schema_id,
                    self.application,
                    config.has_schema(&self.schema_id)
                ));
            }
            self.hovered = None;
            self.last_pointer = None;
        }
        let mut displayed = model.clone();
        let composition_key = model.context.preedit.value.clone();
        self.composition_key.clone_from(&composition_key);
        displayed.context = preedit::display_context(&model.context, &self.style);
        let model = &displayed;
        if self.pressed.as_ref().is_some_and(|press| {
            press.candidates != model.context.candidates
                || press.page != model.context.page
                || self.input_position != model.input_position.unwrap_or_default()
                || press.composition_key != composition_key
        }) {
            self.pressed = None;
        }
        if self.hover_context.as_ref() != Some(&model.context) {
            self.hovered = None;
        }
        if model.status.disabled
            || model.context.is_empty()
            || layout::hide_candidates(&model.context, &model.status, &self.style)
        {
            self.sticky.reset();
            self.presentation_id = self.presentation_id.wrapping_add(1);
            self.reversed = false;
            self.pressed = None;
            self.hover_context = None;
            self.hovered = None;
            self.repaint_requested = false;
            self.last_pointer = None;
            self.candidate_hits.clear();
            self.page_hits.clear();
            self.frame_size = (0.0, 0.0);
            self.composition_key.clear();
            self.scene = None;
            self.presentation = None;
            return self.host.set_visible(false);
        }
        self.input_position = model.input_position.unwrap_or_default();
        if self.style.ascii_tip_follow_cursor
            && layout::icon_only(&model.context, &self.style)
            && let Some((x, y)) = self.host.pointer_position()
        {
            self.input_position = Rect {
                x,
                y,
                ..Default::default()
            };
        }
        self.host.set_input_position(self.input_position);
        self.host.set_schema_icons(&model.schema_icons);
        let work = self.host.work_area();
        let mut style = self.style.clone();
        style.pressed = self
            .pressed
            .as_ref()
            .filter(|press| press.since.elapsed() < std::time::Duration::from_secs(1))
            .map(|press| press.index);
        style.hovered = if matches!(
            style.hover_type,
            settings::HoverType::SemiHilite | settings::HoverType::Hilite
        ) {
            self.hovered
        } else {
            None
        };
        if self.dark_mode
            && let Some(colors) = style.dark_colors.take()
        {
            style.colors = colors;
        }
        style.work_area_size = (work.width, work.height);
        let mut output = layout::compose_scene_output(
            &model.context,
            &model.status,
            &style,
            |text, faces, size, flow| self.host.measure_text(text, faces, size, flow),
        )?;
        let scale = self.host.scale();
        let mut sticky = self.sticky.clone();
        let position = if style.ascii_tip_follow_cursor && layout::icon_only(&model.context, &style)
        {
            crate::protocol::model::PanelPosition::Follow
        } else {
            model.panel_position
        };
        let follow = position == crate::protocol::model::PanelPosition::Follow;
        if !follow {
            sticky.reset();
        }
        let above = follow
            && sticky.update(
                self.input_position,
                (output.size().1 * scale).ceil(),
                Rect {
                    width: work.width * scale,
                    height: work.height * scale,
                    ..work
                },
                scale,
                !model.context.candidates.is_empty()
                    && !style.layout.is_fullscreen()
                    && model.input_position.is_some(),
            );
        let reversed = style.vertical_auto_reverse
            && style.layout == CompositionLayout::Vertical
            && !model.context.candidates.is_empty()
            && above;
        if reversed {
            style.reversed = true;
            output = layout::compose_scene_output(
                &model.context,
                &model.status,
                &style,
                |text, faces, size, flow| self.host.measure_text(text, faces, size, flow),
            )?;
        }
        output.presentation.placement_above = Some(above);
        output.presentation.panel_position = position;
        output.presentation.input_position = self.input_position;
        let size = output.size();
        let candidate_hits = output.candidate_hits.clone();
        let page_hits = output.page_hits.clone();
        let scene = output.scene.clone();
        self.scene = Some(scene);
        self.presentation = Some(ScenePresentation {
            size: (size.0, size.1),
            input_position: self.input_position,
            panel_position: position,
            placement_above: Some(above),
            fullscreen: style.layout.is_fullscreen(),
            antialias_mode: style.antialias_mode,
            corner_style: style.corner_style,
            explicit_origin: None,
        });
        self.host.set_visible(true)?;
        self.sticky = sticky;
        self.candidate_hits.clone_from(&candidate_hits);
        self.page_hits.clone_from(&page_hits);
        self.highlighted = model.context.highlighted;
        self.frame_size = size;
        self.presentation_id = self.presentation_id.wrapping_add(1);
        self.hover_context = Some(model.context.clone());
        self.repaint_requested = false;
        self.reversed = reversed;
        Ok(())
    }

    fn repaint(&mut self) -> Result<(), Self::Error> {
        let Some(model) = self.last_model.clone() else {
            return Ok(());
        };
        self.update(&model)
    }

    fn navigation_map(&self) -> crate::protocol::view::NavigationMap {
        let mut map = crate::protocol::view::NavigationMap::default();
        if self.reversed {
            map.0.swap(0, 1);
        }
        map
    }

    fn render_scene(&self) -> Option<RenderScene> {
        self.scene.clone()
    }

    fn render_presentation(&self) -> Option<ScenePresentation> {
        self.presentation
    }

    fn take_repaint_request(&mut self) -> bool {
        std::mem::take(&mut self.repaint_requested)
    }

    fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
        if matches!(event, PointerEvent::Cancel) {
            self.pressed = None;
            self.repaint_requested = true;
            return None;
        }
        if matches!(event, PointerEvent::Leave) {
            self.last_pointer = None;
            if self.hovered.take().is_some() {
                self.repaint_requested = true;
            }
            return None;
        }
        let (x, y) = match event {
            PointerEvent::Move { x, y }
            | PointerEvent::LeftPress { x, y }
            | PointerEvent::LeftRelease { x, y }
            | PointerEvent::LeftClick { x, y }
            | PointerEvent::Wheel { x, y, .. } => (x, y),
            PointerEvent::Cancel | PointerEvent::Leave => unreachable!(),
        };
        if matches!(event, PointerEvent::Move { .. }) {
            if self.last_pointer.replace((x, y)) == Some((x, y))
                || self.style.hover_type == settings::HoverType::None
            {
                return None;
            }
        }
        let origin = self.host.window_origin();
        let local_x = (x as f32 - origin.0) / self.host.scale();
        let local_y = (y as f32 - origin.1) / self.host.scale();
        if let PointerEvent::Wheel { delta, .. } = event {
            if delta == 0
                || self.candidate_hits.is_empty()
                || local_x < 0.0
                || local_y < 0.0
                || local_x >= self.frame_size.0
                || local_y >= self.frame_size.1
            {
                return None;
            }
            return Some(if self.style.paging_on_scroll {
                UiAction::ScrollCandidates { down: delta < 0 }
            } else {
                UiAction::MoveCandidate {
                    down: (delta < 0) != self.reversed,
                }
            });
        }
        if matches!(
            event,
            PointerEvent::LeftClick { .. } | PointerEvent::LeftPress { .. }
        ) && let Some((down, _)) = self.page_hits.iter().find(|(_, rect)| {
            local_x >= rect.x
                && local_x < rect.x + rect.width
                && local_y >= rect.y
                && local_y < rect.y + rect.height
        }) {
            return Some(UiAction::ScrollCandidates { down: *down });
        }
        let hit = self.candidate_hits.iter().find_map(|(index, rect)| {
            (local_x >= rect.x
                && local_x < rect.x + rect.width
                && local_y >= rect.y
                && local_y < rect.y + rect.height)
                .then_some(*index)
        });
        if matches!(event, PointerEvent::LeftRelease { .. }) {
            let pressed = self.pressed.take();
            self.repaint_requested = true;
            return pressed.and_then(|press| {
                (hit == Some(press.index)).then_some(UiAction::SelectCandidate(press.index))
            });
        }
        if matches!(event, PointerEvent::LeftPress { .. }) {
            self.pressed = hit.map(|index| PressedCandidate {
                index,
                candidates: self
                    .hover_context
                    .as_ref()
                    .map(|c| c.candidates.clone())
                    .unwrap_or_default(),
                page: self.hover_context.as_ref().map_or(0, |c| c.page),
                composition_key: self.composition_key.clone(),
                since: std::time::Instant::now(),
            });
            self.repaint_requested = true;
            return None;
        }
        if matches!(event, PointerEvent::Move { .. }) {
            let hovered = hit.filter(|&index| index != self.highlighted);
            if hovered != self.hovered {
                self.hovered = hovered;
                self.repaint_requested = true;
            }
            return None;
        }
        let hit = hit?;
        match event {
            PointerEvent::Move { .. } => None,
            PointerEvent::LeftClick { .. } => Some(UiAction::SelectCandidate(hit)),
            PointerEvent::LeftPress { .. }
            | PointerEvent::LeftRelease { .. }
            | PointerEvent::Cancel
            | PointerEvent::Leave => None,
            PointerEvent::Wheel { delta, .. } => {
                if delta == 0 {
                    None
                } else if self.style.paging_on_scroll {
                    Some(UiAction::ScrollCandidates { down: delta < 0 })
                } else {
                    Some(UiAction::MoveCandidate {
                        down: (delta < 0) != self.reversed,
                    })
                }
            }
        }
    }
}

#[cfg(test)]
mod scene_tests {
    use super::*;
    use crate::protocol::model::{Candidate, InputContext, InputStatus};

    #[derive(Default)]
    struct TestServices {
        input_position: Rect,
        visible: Vec<bool>,
    }

    impl LegacyLayoutServices for TestServices {
        type Error = std::convert::Infallible;

        fn measure_text(
            &self,
            text: &str,
            faces: &[FontFace],
            size: f32,
            flow: TextFlow,
        ) -> Result<TextMetrics, Self::Error> {
            layout::test_measure(text, faces, size, flow)
        }

        fn work_area(&self) -> Rect {
            Rect {
                width: 1024.0,
                height: 768.0,
                ..Default::default()
            }
        }

        fn window_origin(&self) -> (f32, f32) {
            (self.input_position.x, self.input_position.y)
        }

        fn set_input_position(&mut self, rect: Rect) {
            self.input_position = rect;
        }

        fn set_visible(&mut self, visible: bool) -> Result<(), Self::Error> {
            self.visible.push(visible);
            Ok(())
        }
    }

    #[test]
    fn backend_update_only_emits_scene_and_presentation() {
        let mut backend = LegacyBackend::new(TestServices::default());
        let model = UiModel {
            context: InputContext {
                preedit: crate::protocol::model::Text::new("abc"),
                candidates: vec![Candidate {
                    label: "1".into(),
                    text: "候选".into(),
                    comment: "comment".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            status: InputStatus::default(),
            ..Default::default()
        };

        backend.update(&model).unwrap();

        let scene = backend.render_scene().unwrap();
        let presentation = backend.render_presentation().unwrap();
        assert!(!scene.nodes.is_empty());
        assert!(scene.hit_regions.iter().any(|hit| hit.id == "candidate:0"));
        assert_eq!(presentation.size, (scene.size.width, scene.size.height));
    }

    #[test]
    fn backend_pointer_hit_testing_uses_scene_layout_hits() {
        let mut backend = LegacyBackend::new(TestServices::default());
        let model = UiModel {
            context: InputContext {
                candidates: vec![Candidate {
                    text: "候选".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        backend.update(&model).unwrap();
        let hit = backend.candidate_hits[0].1;
        let origin = backend.host().window_origin();
        let action = backend.handle_pointer(PointerEvent::LeftClick {
            x: (origin.0 + hit.x + hit.width / 2.0) as i32,
            y: (origin.1 + hit.y + hit.height / 2.0) as i32,
        });
        assert_eq!(action, Some(UiAction::SelectCandidate(0)));
    }
}
