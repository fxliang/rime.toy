//! Legacy UI: WeaselUI-compatible layout and style semantics, rendered with DirectComposition.
//!
//! This backend records frames using the same premultiplied-alpha,
//! composition-swap-chain assumptions as rime.toy's D3D11/D2D/DirectWrite path.
//! The native HWND/device host is intentionally isolated here, rather than
//! leaking Windows handles into layout or engine state. `DirectCompositionHost`
//! is the seam for the Windows device/swap-chain implementation.

use crate::protocol::model::{Rect, SchemaIcons, UiModel};
use crate::ui::{PointerEvent, UiAction, UiBackend};

mod capture;
mod color;
mod display_list;
mod label;
mod layout;
mod placement;
mod preedit;
pub mod settings;
use crate::ui::theme;
pub mod windows;

pub use display_list::{
    Color, DrawCommand, Frame, Insets, LineSpacing, StatusIcon, TextFlow, TextMetrics, TextWrap,
};
pub use label::LabelFormat;
pub use layout::CompositionLayout;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompositionSurfaceConfig {
    pub buffer_count: u8,
    pub premultiplied_alpha: bool,
    pub flip_sequential: bool,
}

impl Default for CompositionSurfaceConfig {
    fn default() -> Self {
        Self {
            buffer_count: 2,
            premultiplied_alpha: true,
            flip_sequential: true,
        }
    }
}

pub trait DirectCompositionHost {
    type Error;
    type Layout;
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
    ) -> Result<TextMetrics<Self::Layout>, Self::Error>;
    fn work_area(&self) -> Rect;
    fn window_origin(&self) -> (f32, f32);
    fn scale(&self) -> f32 {
        1.0
    }
    fn present_frame(
        &mut self,
        frame: &Frame<Self::Layout>,
        config: CompositionSurfaceConfig,
    ) -> Result<(), Self::Error>;
    fn set_input_position(&mut self, rect: Rect);
    fn set_schema_icons(&mut self, _icons: &SchemaIcons) {}
    fn pointer_position(&self) -> Option<(f32, f32)> {
        None
    }
    fn set_visible(&mut self, visible: bool) -> Result<(), Self::Error>;
}

/// Default backend contract; parameterized by the Windows HWND/D3D host.
pub struct LegacyBackend<H: DirectCompositionHost> {
    host: H,
    config: CompositionSurfaceConfig,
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
    pressed: Option<PressedCandidate>,
}

struct PressedCandidate {
    index: usize,
    candidates: Vec<crate::protocol::model::Candidate>,
    page: usize,
    since: std::time::Instant,
}

impl<H: DirectCompositionHost> LegacyBackend<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            config: CompositionSurfaceConfig::default(),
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
            pressed: None,
        }
    }
    pub fn config(&self) -> CompositionSurfaceConfig {
        self.config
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

impl<H: DirectCompositionHost> UiBackend for LegacyBackend<H> {
    type Error = H::Error;
    fn name(&self) -> &'static str {
        "legacy"
    }
    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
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
        displayed.context = preedit::display_context(&model.context, &self.style);
        let model = &displayed;
        if self.pressed.as_ref().is_some_and(|press| {
            press.candidates != model.context.candidates
                || press.page != model.context.page
                || self.input_position != model.input_position.unwrap_or_default()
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
        style.hovered = if style.hover_type == settings::HoverType::SemiHilite {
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
        let mut frame = layout::compose_measured(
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
                (frame.size.1 * scale).ceil(),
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
            frame = layout::compose_measured(
                &model.context,
                &model.status,
                &style,
                |text, faces, size, flow| self.host.measure_text(text, faces, size, flow),
            )?;
        }
        frame.placement_above = Some(above);
        frame.panel_position = position;
        self.host.present_frame(&frame, self.config)?;
        self.host.set_visible(true)?;
        self.sticky = sticky;
        self.candidate_hits.clone_from(&frame.candidate_hits);
        self.page_hits.clone_from(&frame.page_hits);
        self.highlighted = model.context.highlighted;
        self.frame_size = frame.size;
        self.presentation_id = self.presentation_id.wrapping_add(1);
        self.hover_context = Some(model.context.clone());
        self.repaint_requested = false;
        self.reversed = reversed;
        Ok(())
    }

    fn navigation_map(&self) -> crate::protocol::view::NavigationMap {
        let mut map = crate::protocol::view::NavigationMap::default();
        if self.reversed {
            map.0.swap(0, 1);
        }
        map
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
        let (x, y) = match event {
            PointerEvent::Move { x, y }
            | PointerEvent::LeftPress { x, y }
            | PointerEvent::LeftRelease { x, y }
            | PointerEvent::LeftClick { x, y }
            | PointerEvent::Wheel { x, y, .. } => (x, y),
            PointerEvent::Cancel => unreachable!(),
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
                since: std::time::Instant::now(),
            });
            self.repaint_requested = true;
            return hit.map(UiAction::HighlightCandidate);
        }
        if matches!(event, PointerEvent::Move { .. })
            && self.style.hover_type == settings::HoverType::SemiHilite
        {
            let hovered = hit.filter(|&index| index != self.highlighted);
            if hovered != self.hovered {
                self.hovered = hovered;
                self.repaint_requested = true;
            }
            return None;
        }
        let hit = hit?;
        match event {
            PointerEvent::Move { .. } => {
                (hit != self.highlighted).then_some(UiAction::HighlightCandidate(hit))
            }
            PointerEvent::LeftClick { .. } => Some(UiAction::SelectCandidate(hit)),
            PointerEvent::LeftPress { .. }
            | PointerEvent::LeftRelease { .. }
            | PointerEvent::Cancel => None,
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
mod tests {
    use super::*;
    use crate::protocol::model::{Candidate, InputContext, InputStatus};
    use crate::ui::UiController;

    #[test]
    fn press_highlights_release_commits_and_page_style_or_drag_out_cancels() {
        let mut backend = LegacyBackend::new(TestHost::default());
        let mut model = UiModel::default();
        model.context.candidates = vec![
            Candidate {
                label: "1".into(),
                text: "甲".into(),
                ..Default::default()
            },
            Candidate {
                label: "2".into(),
                text: "乙".into(),
                ..Default::default()
            },
        ];
        backend.update(&model).unwrap();
        let rect = backend.candidate_hits[1].1;
        let (x, y) = (
            (rect.x + rect.width / 2.).round() as i32,
            (rect.y + rect.height / 2.).round() as i32,
        );
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftPress { x, y }),
            Some(UiAction::HighlightCandidate(1))
        );
        // Engine highlight feedback is allowed without losing the paired press.
        model.context.highlighted = 1;
        backend.update(&model).unwrap();
        assert!(backend.pressed.is_some());
        // Original feedback timer resets the mark, not the user's held button.
        backend.pressed.as_mut().unwrap().since -= std::time::Duration::from_secs(2);
        backend.update(&model).unwrap();
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
            Some(UiAction::SelectCandidate(1))
        );
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
            None
        );
        backend.handle_pointer(PointerEvent::LeftPress { x, y });
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftRelease { x: -999, y: -999 }),
            None
        );
        backend.handle_pointer(PointerEvent::LeftPress { x, y });
        // Even identical candidates on a different page invalidate selection.
        model.context.page += 1;
        backend.update(&model).unwrap();
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
            None
        );
        backend.handle_pointer(PointerEvent::LeftPress { x, y });
        backend.set_style(CompositionStyle::default()).unwrap();
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
            None
        );
        backend.update(&model).unwrap();
        backend.handle_pointer(PointerEvent::LeftPress { x, y });
        model.status.schema_id = "other".into();
        backend.update(&model).unwrap();
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftRelease { x, y }),
            None
        );
    }

    #[test]
    fn application_changes_select_ui_styles_and_reload_preserves_current_application() {
        use crate::protocol::{application::ApplicationInfo, view::HostUiPort};
        use crate::transport::local::local_ui_link;
        use crate::ui::{UiSession, config::UiConfig};
        let text = r#"
            [backends.legacy.style]
            font_point=12
            [backends.legacy.schema_styles.pinyin]
            font_point=18
            [backends.legacy.app_styles."editor.exe"]
            font_point=24
            [backends.legacy.app_styles."editor.exe".layout]
            type="horizontal"
            [backends.legacy.app_styles."hidden.exe".layout]
            margin_x=-1
        "#;
        let config: UiConfig = toml::from_str(text).unwrap();
        let mut backend = LegacyBackend::new(TestHost::default());
        backend
            .set_config(
                config
                    .legacy_config(std::path::Path::new("ui.toml"))
                    .unwrap(),
            )
            .unwrap();
        let (mut host, view) = local_ui_link();
        let mut session = UiSession::new(view, backend);
        let mut model = UiModel::default();
        model.status.schema_id = "pinyin".into();
        model.context.candidates = vec![Candidate {
            text: "候选".into(),
            ..Default::default()
        }];
        for (name, size, visible) in [
            (None, 24.0, true),
            (Some("editor.exe"), 32.0, true),
            (Some("hidden.exe"), 24.0, false),
            (Some("other.exe"), 24.0, true),
            (None, 24.0, true),
            (Some("editor.exe"), 32.0, true),
        ] {
            model.application = name.map(|exe| ApplicationInfo {
                executable: exe.into(),
            });
            model.revision += 1;
            host.publish_model(model.clone()).unwrap();
            session.flush_ui().unwrap();
            assert_eq!(session.ui().model(), &model);
            let backend = session.ui().backend();
            assert_eq!(backend.style.font_size, size);
            assert_eq!(backend.host.visibility.last(), Some(&visible));
            assert_eq!(backend.host.font_configurations, 1);
        }
        let replacement: UiConfig =
            toml::from_str(&text.replace("font_point=24", "font_point=30")).unwrap();
        session
            .ui_mut()
            .backend_mut()
            .set_config(
                replacement
                    .legacy_config(std::path::Path::new("ui.toml"))
                    .unwrap(),
            )
            .unwrap();
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().backend().style.font_size, 40.0);
        assert_eq!(session.ui().model(), &model);
        session
            .ui_mut()
            .backend_mut()
            .set_config(
                UiConfig::default()
                    .legacy_config(std::path::Path::new("ui.toml"))
                    .unwrap(),
            )
            .unwrap();
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();
        assert_eq!(
            session.ui().backend().style,
            UiConfig::default().legacy_style().unwrap()
        );
        assert_eq!(session.ui().model(), &model);
    }

    #[test]
    fn negative_margins_hide_composition_and_clear_interaction_but_keep_tips_and_schema_menu() {
        use crate::protocol::model::{AuxiliaryKind, Text};
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for axis in [0, 1] {
                let mut backend = LegacyBackend::new(TestHost::default());
                backend.style.layout = layout;
                backend.style.click_to_capture = true;
                backend.style.hover_type = settings::HoverType::SemiHilite;
                let mut model = UiModel::default();
                model.status.schema_id = "pinyin".into();
                model.context.preedit = Text::new("pin");
                model.context.candidates = vec![
                    Candidate {
                        text: "拼音".into(),
                        ..Default::default()
                    };
                    2
                ];
                backend.update(&model).unwrap();
                assert!(!backend.candidate_hits.is_empty());
                let old_presentation = backend.presentation_id();
                let rect = backend.candidate_hits[1].1;
                let point = (
                    (rect.x + rect.width / 2.0).round() as i32,
                    (rect.y + rect.height / 2.0).round() as i32,
                );
                backend.handle_pointer(PointerEvent::Move {
                    x: point.0,
                    y: point.1,
                });
                assert_eq!(backend.hovered, Some(1));
                if axis == 0 {
                    backend.style.layout_settings.margin_x = -12.0;
                } else {
                    backend.style.layout_settings.margin_y = -12.0;
                }
                let before = model.clone();
                let frames = backend.host.frames.len();
                backend.update(&model).unwrap();
                assert_eq!(model, before);
                assert_eq!(backend.host.frames.len(), frames);
                assert_eq!(backend.host.visibility.last(), Some(&false));
                assert!(backend.presentation_id() > old_presentation);
                assert!(backend.candidate_hits.is_empty() && backend.page_hits.is_empty());
                assert!(
                    backend.hovered.is_none()
                        && backend.hover_context.is_none()
                        && backend.last_pointer.is_none()
                );
                assert!(!backend.reversed && !backend.take_repaint_request());
                assert_eq!(backend.capture_target(point.0, point.1), None);
                for event in [
                    PointerEvent::LeftClick {
                        x: point.0,
                        y: point.1,
                    },
                    PointerEvent::Wheel {
                        x: point.0,
                        y: point.1,
                        delta: -120,
                    },
                    PointerEvent::Move {
                        x: point.0,
                        y: point.1,
                    },
                ] {
                    assert_eq!(backend.handle_pointer(event), None);
                }
                // Preedit-only and AUX mixed into a composition remain hidden.
                model.context.candidates.clear();
                model.context.auxiliary = Text::new("提示");
                backend.update(&model).unwrap();
                assert_eq!(backend.host.visibility.last(), Some(&false));
                // A pure tip is visible regardless of composing/ASCII flags.
                model.context.preedit = Text::default();
                for kind in [
                    None,
                    Some(AuxiliaryKind::AsciiMode),
                    Some(AuxiliaryKind::FullShape),
                    Some(AuxiliaryKind::Option),
                    Some(AuxiliaryKind::Deploying),
                ] {
                    model.context.auxiliary_kind = kind;
                    for mode in [
                        settings::AsciiTipMode::IconText,
                        settings::AsciiTipMode::Icon,
                        settings::AsciiTipMode::Text,
                    ] {
                        backend.style.ascii_tip_mode = mode;
                        backend.update(&model).unwrap();
                        assert_eq!(backend.host.visibility.last(), Some(&true));
                        assert!(backend.candidate_hits.is_empty() && backend.page_hits.is_empty());
                    }
                }
                // The actual switcher schema is ".default", not a name prefix.
                model.context.preedit = Text::new("方案");
                model.context.candidates = before.context.candidates.clone();
                model.status.schema_id = ".default".into();
                backend.update(&model).unwrap();
                assert_eq!(backend.host.visibility.last(), Some(&true));
                assert_eq!(backend.candidate_hits.len(), 2);
                model.status.schema_id = ".default.other".into();
                backend.update(&model).unwrap();
                assert_eq!(backend.host.visibility.last(), Some(&false));
                // Removing the negative flag restores the same composition.
                backend.style.layout_settings.margin_x = 12.0;
                backend.style.layout_settings.margin_y = 12.0;
                backend.update(&model).unwrap();
                assert_eq!(backend.host.visibility.last(), Some(&true));
                assert_eq!(backend.candidate_hits.len(), 2);
            }
        }
    }

    #[test]
    fn negative_margin_schema_overrides_and_reload_toggle_visibility_without_changing_model() {
        use crate::protocol::view::HostUiPort;
        use crate::transport::local::local_ui_link;
        use crate::ui::{UiSession, config::UiConfig};
        let dir = std::env::temp_dir().join(format!(
            "rime-negative-margin-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("ui.toml");
        let text = "[backends.legacy.style.layout]\nmargin_x=-12\n[backends.legacy.schema_styles.visible.layout]\nmargin_x=12";
        std::fs::write(&path, text).unwrap();
        let mut backend = LegacyBackend::new(TestHost::default());
        backend
            .set_config(UiConfig::load_legacy_config(&path).unwrap())
            .unwrap();
        let (mut host, view) = local_ui_link();
        let mut session = UiSession::new(view, backend);
        let mut model = UiModel::default();
        model.context.candidates = vec![Candidate {
            text: "候选".into(),
            ..Default::default()
        }];
        for (schema, visible) in [("hidden", false), ("visible", true), ("hidden", false)] {
            model.revision += 1;
            model.status.schema_id = schema.into();
            host.publish_model(model.clone()).unwrap();
            session.flush_ui().unwrap();
            assert_eq!(session.ui().model(), &model);
            assert_eq!(
                session.ui().backend().host.visibility.last(),
                Some(&visible)
            );
        }
        for (margin, visible) in [(12, true), (-12, false)] {
            std::fs::write(
                &path,
                format!("[backends.legacy.style.layout]\nmargin_x={margin}"),
            )
            .unwrap();
            session.ui_mut().backend_mut().reload_config(&path).unwrap();
            session.ui_mut().mark_dirty();
            session.flush_ui().unwrap();
            assert_eq!(session.ui().model(), &model);
            assert_eq!(
                session.ui().backend().host.visibility.last(),
                Some(&visible)
            );
        }
        std::fs::write(&path, "[backends.legacy.style.layout]\nmargin_x=-257").unwrap();
        assert!(session.ui_mut().backend_mut().reload_config(&path).is_err());
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().model(), &model);
        assert_eq!(session.ui().backend().host.visibility.last(), Some(&false));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn schema_switches_and_reload_select_current_style_without_changing_model_or_intents() {
        use crate::protocol::view::HostUiPort;
        use crate::transport::local::local_ui_link;
        use crate::ui::{UiSession, config::UiConfig};
        let dir = std::env::temp_dir().join(format!("rime-schema-styles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rime.toy.ui.toml");
        let text = r#"
            [backends.legacy.style]
            font_point = 12
            hover_type = "semi_hilite"
            color_scheme = "day"
            color_scheme_dark = "night"
            [backends.legacy.style.layout]
            type = "vertical"
            [backends.legacy.preset_color_schemes.day]
            back_color = 0xffffff
            [backends.legacy.preset_color_schemes.night]
            back_color = 0x112233
            [backends.legacy.schema_styles.alpha]
            font_point = 24
            [backends.legacy.schema_styles.alpha.layout]
            type = "horizontal"
            [backends.legacy.schema_styles.beta]
            label_format = "[%s]"
        "#;
        std::fs::write(&path, text).unwrap();
        let mut backend = LegacyBackend::new(TestHost::default());
        backend
            .set_config(UiConfig::load_legacy_config(&path).unwrap())
            .unwrap();
        backend.set_dark_mode(true);
        let (mut host, view) = local_ui_link();
        let mut session = UiSession::new(view, backend);
        let mut model = UiModel::default();
        model.context.candidates = vec![
            Candidate {
                label: "1".into(),
                text: "候选".into(),
                ..Default::default()
            };
            2
        ];
        for (id, font_size, layout) in [
            ("alpha", 32., CompositionLayout::Horizontal),
            ("beta", 16., CompositionLayout::Vertical),
            ("missing", 16., CompositionLayout::Vertical),
            ("", 16., CompositionLayout::Vertical),
            ("alpha", 32., CompositionLayout::Horizontal),
        ] {
            model.revision += 1;
            model.status.schema_id = id.into();
            host.publish_model(model.clone()).unwrap();
            session.flush_ui().unwrap();
            assert_eq!(session.ui().model(), &model);
            let backend = session.ui().backend();
            assert_eq!(backend.style.font_size, font_size);
            assert_eq!(backend.style.layout, layout);
            assert_eq!(backend.host.font_configurations, 1);
            assert_eq!(backend.hovered, None);
            let dark = backend.style.dark_colors.as_ref().unwrap().background;
            assert!(backend.host.frames.last().unwrap().commands.iter().any(|command|
                matches!(command, DrawCommand::FillRoundedRect { color, .. } if *color == dark)));
            let rect = backend.candidate_hits[1].1;
            let (x, y) = (
                (rect.x + rect.width / 2.).round() as i32,
                (rect.y + rect.height / 2.).round() as i32,
            );
            assert!(
                session
                    .handle_pointer(PointerEvent::LeftClick { x, y })
                    .unwrap()
            );
            let intent = host.try_intent().unwrap().unwrap();
            assert_eq!(intent.revision, model.revision);
            assert_eq!(intent.action, UiAction::SelectCandidate(1));
            session.handle_pointer(PointerEvent::Move { x, y }).unwrap();
            session.flush_ui().unwrap();
            assert_eq!(session.ui().backend().hovered, Some(1));
        }
        // Reload applies to the currently selected schema, not the global base.
        std::fs::write(&path, text.replace("font_point = 24", "font_point = 30")).unwrap();
        session.ui_mut().backend_mut().reload_config(&path).unwrap();
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().backend().style.font_size, 40.);
        assert_eq!(session.ui().model(), &model);
        let previous = session.ui().backend().style.clone();
        // A bad unused profile must reject the entire new configuration.
        std::fs::write(
            &path,
            format!("{text}\n[backends.legacy.schema_styles.unused]\nunknown=true"),
        )
        .unwrap();
        assert!(session.ui_mut().backend_mut().reload_config(&path).is_err());
        assert_eq!(session.ui().backend().style, previous);
        model.revision += 1;
        model.status.schema_id = "beta".into();
        model.context = InputContext::default();
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().backend().style.label_format.as_str(), "[%s]");
        assert_eq!(session.ui().backend().host.visibility.last(), Some(&false));
        assert_eq!(session.ui().model(), &model);
        // Removing overrides while beta is active restores the new global style.
        std::fs::write(&path, "[backends.legacy.style]\nfont_point=18").unwrap();
        session.ui_mut().backend_mut().reload_config(&path).unwrap();
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().backend().style.font_size, 24.);
        assert_eq!(session.ui().backend().style.label_format.as_str(), "%s.");
        assert_eq!(session.ui().model(), &model);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn config_reload_preserves_model_and_rejects_invalid_or_missing_files() {
        use crate::protocol::view::HostUiPort;
        use crate::transport::local::local_ui_link;
        use crate::ui::UiSession;
        let dir = std::env::temp_dir().join(format!("rime-live-style-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rime.toy.ui.toml");
        let (mut host, view) = local_ui_link();
        let mut session = UiSession::new(view, LegacyBackend::new(TestHost::default()));
        let mut model = UiModel {
            revision: 81,
            ..Default::default()
        };
        model.context.candidates.push(Candidate {
            text: "候选".into(),
            ..Default::default()
        });
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        std::fs::write(&path, "[backends.legacy.style]\nfont_point=28\n").unwrap();
        host.reload_config().unwrap();
        assert!(session.take_config_reload().unwrap());
        session.ui_mut().backend_mut().reload_config(&path).unwrap();
        session.ui_mut().mark_dirty();
        assert!(session.ui().needs_refresh());
        session.flush_ui().unwrap();
        assert_eq!(session.ui().model(), &model);
        assert_eq!(session.ui().backend().style.font_size, 28.0 * 96.0 / 72.0);
        let style = session.ui().backend().style.clone();
        let presentation = session.ui().backend().presentation_id();
        for invalid in [
            "[",
            "backend='rune'",
            "[backends.legacy.style]\nfont_point=-1",
            "[backends.legacy.style]\nunknown=true",
            "[backends.legacy]\nfont_files=['missing.ttf']",
            "[backends.legacy.font_aliases]\na='b'\nb='a'",
        ] {
            std::fs::write(&path, invalid).unwrap();
            assert!(session.ui_mut().backend_mut().reload_config(&path).is_err());
            assert_eq!(session.ui().backend().style, style);
            assert_eq!(session.ui().backend().presentation_id(), presentation);
            assert_eq!(session.ui().model(), &model);
        }
        std::fs::remove_file(&path).unwrap();
        assert!(session.ui_mut().backend_mut().reload_config(&path).is_err());
        assert_eq!(session.ui().backend().style, style);
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn click_capture_targets_only_visible_candidate_panels_and_highlighted_row() {
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for scale in [1.0, 1.5, 2.0] {
                let mut backend = LegacyBackend::new(TestHost {
                    placed_origin: Some((-1200.0, -100.0)),
                    dpi_scale: Some(scale),
                    ..Default::default()
                });
                backend.style.layout = layout;
                backend.style.vertical_right_to_left = true;
                backend.style.colors.shadow = Color(0, 0, 0, 80);
                backend.style.layout_settings.shadow_radius = 3.0;
                let mut model = UiModel::default();
                model.context.preedit = crate::Text::new("code");
                model.context.candidates = vec![
                    Candidate {
                        text: "候选".into(),
                        ..Default::default()
                    };
                    3
                ];
                model.context.highlighted = 1;
                backend.update(&model).unwrap();
                let point = |r: Rect| {
                    (
                        (-1200.0 + (r.x + r.width / 2.0) * scale).round() as i32,
                        (-100.0 + (r.y + r.height / 2.0) * scale).round() as i32,
                    )
                };
                let selected = backend.candidate_hits[1].1;
                let (x, y) = point(selected);
                assert_eq!(backend.capture_target(x, y), None);
                backend.style.click_to_capture = true;
                assert_eq!(backend.capture_target(x, y), Some(selected));
                let whole = Rect {
                    width: backend.frame_size.0,
                    height: backend.frame_size.1,
                    ..Default::default()
                };
                let (x, y) = point(backend.candidate_hits[2].1);
                assert_eq!(backend.capture_target(x, y), Some(whole));
                // Screenshot mode must not replace the candidate action.
                assert_eq!(
                    backend.handle_pointer(PointerEvent::LeftClick { x, y }),
                    Some(UiAction::SelectCandidate(2))
                );
                assert_eq!(backend.capture_target(-1201, -101), None);
                let right = (-1200.0 + backend.frame_size.0 * scale).ceil() as i32;
                assert_eq!(backend.capture_target(right, -100), None);
                model.context.candidates.clear();
                backend.update(&model).unwrap();
                assert_eq!(backend.capture_target(-1199, -99), None);
                model.context = InputContext::default();
                backend.update(&model).unwrap();
                assert_eq!(backend.capture_target(x, y), None);
            }
        }
    }

    #[test]
    fn auto_reverse_tracks_placement_and_only_reverses_item_wheel_navigation() {
        for scale in [1.0, 1.5, 2.0] {
            let mut backend = LegacyBackend::new(TestHost {
                placed_origin: Some((-1000.0, 100.0)),
                dpi_scale: Some(scale),
                ..Default::default()
            });
            backend.style.vertical_auto_reverse = true;
            backend.style.hover_type = settings::HoverType::Hilite;
            let mut model = UiModel::default();
            model.context.preedit = crate::Text::new("code");
            model.context.candidates = vec![
                Candidate {
                    text: "候选".into(),
                    ..Default::default()
                };
                3
            ];
            for (anchor_y, reverse) in [(100.0, false), (760.0 * scale, true), (100.0, false)] {
                model.input_position = Some(Rect {
                    x: -1000.0,
                    y: anchor_y,
                    height: 20.0,
                    ..Default::default()
                });
                backend.update(&model).unwrap();
                assert_eq!(backend.reversed, reverse);
                use crate::protocol::view::NavigationKey::{Down, Left, Up};
                assert_eq!(
                    backend.navigation_map().map(Up),
                    if reverse { Down } else { Up }
                );
                assert_eq!(
                    backend.navigation_map().map(Down),
                    if reverse { Up } else { Down }
                );
                assert_eq!(backend.navigation_map().map(Left), Left);
                let hits = &backend.candidate_hits;
                assert_eq!(hits[0].1.y > hits[2].1.y, reverse);
                let r = hits[1].1;
                let x = (-1000.0 + (r.x + r.width / 2.0) * scale).round() as i32;
                let y = (100.0 + (r.y + r.height / 2.0) * scale).round() as i32;
                assert_eq!(
                    backend.handle_pointer(PointerEvent::LeftClick { x, y }),
                    Some(UiAction::SelectCandidate(1))
                );
                assert_eq!(
                    backend.handle_pointer(PointerEvent::Wheel { x, y, delta: -120 }),
                    Some(UiAction::MoveCandidate { down: !reverse })
                );
                backend.style.paging_on_scroll = true;
                assert_eq!(
                    backend.handle_pointer(PointerEvent::Wheel { x, y, delta: -120 }),
                    Some(UiAction::ScrollCandidates { down: true })
                );
                backend.style.paging_on_scroll = false;
            }
            model.input_position.as_mut().unwrap().y = 760.0 * scale;
            for layout in [
                CompositionLayout::Horizontal,
                CompositionLayout::VerticalText,
                CompositionLayout::VerticalFullscreen,
                CompositionLayout::HorizontalFullscreen,
                CompositionLayout::VerticalTextFullscreen,
            ] {
                backend.style.layout = layout;
                backend.update(&model).unwrap();
                assert!(!backend.reversed);
                assert_eq!(backend.navigation_map(), Default::default());
            }
        }
    }

    #[test]
    fn sticky_placement_and_reversal_survive_shorter_pages_and_reset_with_composition_or_style() {
        for scale in [1.0, 1.5, 2.0] {
            for auto_reverse in [false, true] {
                let mut backend = LegacyBackend::new(TestHost {
                    dpi_scale: Some(scale),
                    place_frames: true,
                    work: Some(Rect {
                        x: -1200.0,
                        y: -200.0,
                        width: 1024.0,
                        height: 768.0,
                    }),
                    ..Default::default()
                });
                backend.style.vertical_auto_reverse = auto_reverse;
                let mut model = UiModel::default();
                model.input_position = Some(Rect {
                    x: -1000.0,
                    y: 0.0,
                    height: 20.0,
                    ..Default::default()
                });
                model.context.preedit = crate::Text::new("code");
                let candidate = Candidate {
                    text: "候选".into(),
                    ..Default::default()
                };
                model.context.candidates = vec![candidate.clone(); 2];
                backend.update(&model).unwrap();
                let short_height = backend.frame_size.1;
                model.context.candidates = vec![candidate.clone(); 8];
                backend.update(&model).unwrap();
                let long_height = backend.frame_size.1;
                assert!(long_height > short_height);
                model.input_position.as_mut().unwrap().y =
                    -200.0 + 768.0 * scale - 20.0 - (short_height + long_height) * scale / 2.0;
                backend.update(&model).unwrap();
                assert_eq!(
                    backend.host.frames.last().unwrap().placement_above,
                    Some(true)
                );
                model.context.candidates.truncate(2);
                backend.update(&model).unwrap();
                let frame = backend.host.frames.last().unwrap();
                assert_eq!(frame.placement_above, Some(true));
                assert_eq!(backend.reversed, auto_reverse);
                assert_eq!(
                    frame.candidate_hits[0].1.y > frame.candidate_hits[1].1.y,
                    auto_reverse
                );
                // Use the same side-aware placement as the Windows host.
                assert!(backend.host.window_origin().1 < model.input_position.unwrap().y);
                let rect = backend.candidate_hits[1].1;
                let (ox, oy) = backend.host.window_origin();
                let x = (ox + (rect.x + rect.width / 2.0) * scale).round() as i32;
                let y = (oy + (rect.y + rect.height / 2.0) * scale).round() as i32;
                assert_eq!(
                    backend.handle_pointer(PointerEvent::LeftClick { x, y }),
                    Some(UiAction::SelectCandidate(1))
                );
                assert_eq!(
                    backend.handle_pointer(PointerEvent::Wheel { x, y, delta: -120 }),
                    Some(UiAction::MoveCandidate {
                        down: !auto_reverse
                    })
                );
                // Candidate disappearance with preedit remaining releases it.
                model.context.candidates.clear();
                backend.update(&model).unwrap();
                model.context.candidates = vec![candidate.clone(); 2];
                backend.update(&model).unwrap();
                assert_eq!(
                    backend.host.frames.last().unwrap().placement_above,
                    Some(false)
                );
                for reset in 0..4 {
                    model.context.candidates = vec![candidate.clone(); 8];
                    backend.update(&model).unwrap();
                    assert_eq!(
                        backend.host.frames.last().unwrap().placement_above,
                        Some(true)
                    );
                    match reset {
                        0 => {
                            let context = model.context.clone();
                            model.context = InputContext::default();
                            backend.update(&model).unwrap();
                            assert_eq!(backend.host.visibility.last(), Some(&false));
                            model.context = context;
                        }
                        1 => {
                            model.status.schema_id = "other".into();
                        }
                        2 => {
                            backend.set_style(backend.style.clone()).unwrap();
                        }
                        _ => {
                            backend
                                .set_config(
                                    crate::ui::config::UiConfig::default()
                                        .legacy_config(std::path::Path::new("ui.toml"))
                                        .unwrap(),
                                )
                                .unwrap();
                        }
                    }
                    model.context.candidates.truncate(2);
                    backend.update(&model).unwrap();
                    assert_eq!(
                        backend.host.frames.last().unwrap().placement_above,
                        Some(false)
                    );
                    assert!(!backend.reversed);
                }
            }
        }
    }

    #[test]
    fn sticky_applies_to_all_nonfullscreen_layouts_without_enabling_row_reversal() {
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
        ] {
            let mut backend = LegacyBackend::new(TestHost::default());
            backend.style.layout = layout;
            backend.style.layout_settings.max_width = 200.0;
            backend.style.layout_settings.max_height = 600.0;
            let mut model = UiModel::default();
            model.input_position = Some(Rect {
                x: 100.0,
                y: 100.0,
                height: 20.0,
                ..Default::default()
            });
            model.context.candidates = vec![Candidate {
                text: "候选".into(),
                ..Default::default()
            }];
            backend.update(&model).unwrap();
            let short = backend.frame_size.1;
            if layout == CompositionLayout::VerticalText {
                model.context.candidates[0].text = "候选".repeat(20);
            } else {
                model.context.candidates = vec![model.context.candidates[0].clone(); 8];
            }
            backend.update(&model).unwrap();
            let long = backend.frame_size.1;
            assert!(long > short, "{layout:?}: {long} <= {short}");
            model.input_position.as_mut().unwrap().y = 768.0 - 20.0 - (long + short) / 2.0;
            backend.update(&model).unwrap();
            assert_eq!(
                backend.host.frames.last().unwrap().placement_above,
                Some(true)
            );
            model.context.candidates.truncate(1);
            model.context.candidates[0].text = "候选".into();
            backend.update(&model).unwrap();
            assert_eq!(
                backend.host.frames.last().unwrap().placement_above,
                Some(true)
            );
            assert!(!backend.reversed);
            // Fullscreen layouts center in the work area and release sticky.
            backend.style.layout = CompositionLayout::VerticalFullscreen;
            backend.update(&model).unwrap();
            backend.style.layout = layout;
            backend.update(&model).unwrap();
            assert_eq!(
                backend.host.frames.last().unwrap().placement_above,
                Some(false)
            );
        }
    }

    #[test]
    fn semi_hover_repaints_without_engine_intents_or_model_changes() {
        use crate::protocol::view::HostUiPort;
        use crate::transport::local::local_ui_link;
        use crate::ui::UiSession;
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            let mut backend = LegacyBackend::new(TestHost {
                placed_origin: Some((-1000.0, 100.0)),
                dpi_scale: Some(1.5),
                ..Default::default()
            });
            backend.style.layout = layout;
            backend.style.hover_type = settings::HoverType::SemiHilite;
            backend.style.colors.highlight = Color(20, 40, 60, 200);
            let (mut host, view) = local_ui_link();
            let mut session = UiSession::new(view, backend);
            let mut model = UiModel {
                revision: 42,
                ..Default::default()
            };
            model.context.candidates = vec![
                Candidate {
                    text: "候选".into(),
                    ..Default::default()
                };
                3
            ];
            host.publish_model(model.clone()).unwrap();
            session.flush_ui().unwrap();
            let plain = session.ui().backend().host().frames.last().unwrap().clone();
            let hits = plain.candidate_hits.clone();
            let point = |i: usize| {
                let r = hits[i].1;
                PointerEvent::Move {
                    x: (-1000.0 + (r.x + r.width / 2.0) * 1.5).round() as i32,
                    y: (100.0 + (r.y + r.height / 2.0) * 1.5).round() as i32,
                }
            };
            assert!(!session.handle_pointer(point(1)).unwrap());
            assert!(session.ui().needs_refresh());
            // Dirty geometry cannot dispatch a click before repaint.
            assert!(
                !session
                    .dispatch_action(UiAction::SelectCandidate(1))
                    .unwrap()
            );
            session.flush_ui().unwrap();
            assert_eq!(session.ui().model(), &model);
            assert_eq!(
                session
                    .ui()
                    .backend()
                    .host()
                    .frames
                    .last()
                    .unwrap()
                    .candidate_hits,
                hits
            );
            assert!(session.ui().backend().host().frames.last().unwrap().commands.iter().any(|cmd|
                matches!(cmd, DrawCommand::FillRoundedRect { color, .. } if *color == Color(20, 40, 60, 100))));
            assert!(host.try_intent().unwrap().is_none());
            assert!(!session.handle_pointer(point(1)).unwrap());
            assert!(!session.ui().needs_refresh());
            assert!(
                !session
                    .handle_pointer(PointerEvent::Move { x: 0, y: 0 })
                    .unwrap()
            );
            session.flush_ui().unwrap();
            assert_eq!(session.ui().backend().host().frames.last().unwrap(), &plain);
            session.handle_pointer(point(2)).unwrap();
            session.flush_ui().unwrap();
            // New candidate content invalidates the UI-local hover.
            model.revision += 1;
            model.context.candidates[2].text = "新候选".into();
            host.publish_model(model.clone()).unwrap();
            session.flush_ui().unwrap();
            assert_eq!(session.ui().backend().hovered, None);
            assert_eq!(session.ui().model(), &model);
            assert!(host.try_intent().unwrap().is_none());
            model.revision += 1;
            model.context = InputContext::default();
            host.publish_model(model).unwrap();
            session.flush_ui().unwrap();
            assert_eq!(session.ui().backend().hovered, None);
            assert!(session.ui().backend().candidate_hits.is_empty());
        }
    }

    #[test]
    fn hover_highlight_uses_placed_hits_and_never_selects_or_pages() {
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            let mut backend = LegacyBackend::new(TestHost {
                placed_origin: Some((-1000.0, 100.0)),
                dpi_scale: Some(1.5),
                ..Default::default()
            });
            backend.style.layout = layout;
            let mut model = UiModel::default();
            model.context.candidates = vec![
                Candidate {
                    text: "候选".into(),
                    ..Default::default()
                };
                3
            ];
            backend.update(&model).unwrap();
            let hit = backend.candidate_hits[1].1;
            let x = (-1000.0 + (hit.x + hit.width / 2.0) * 1.5).round() as i32;
            let y = (100.0 + (hit.y + hit.height / 2.0) * 1.5).round() as i32;
            assert_eq!(backend.handle_pointer(PointerEvent::Move { x, y }), None);
            backend.style.hover_type = settings::HoverType::Hilite;
            assert_eq!(
                backend.handle_pointer(PointerEvent::Move { x: x + 1, y }),
                Some(UiAction::HighlightCandidate(1))
            );
            assert_eq!(
                backend.handle_pointer(PointerEvent::Move { x: x + 1, y }),
                None
            );
            model.context.highlighted = 1;
            backend.update(&model).unwrap();
            assert_eq!(backend.handle_pointer(PointerEvent::Move { x, y }), None);
            assert_eq!(
                backend.handle_pointer(PointerEvent::Move { x: 0, y: 0 }),
                None
            );
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftClick { x, y }),
                Some(UiAction::SelectCandidate(1))
            );
            model.context = InputContext::default();
            backend.update(&model).unwrap();
            assert_eq!(backend.handle_pointer(PointerEvent::Move { x, y }), None);
        }
    }

    #[test]
    fn page_clicks_use_final_origin_scale_state_and_clear_stale_targets() {
        use crate::protocol::view::HostUiPort;
        use crate::transport::local::local_ui_link;
        use crate::ui::UiSession;
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for scale in [1.0, 1.5, 2.0] {
                let mut backend = LegacyBackend::new(TestHost {
                    placed_origin: Some((-1200.0, 60.0)),
                    dpi_scale: Some(scale),
                    ..Default::default()
                });
                backend.style.layout = layout;
                backend.style.colors.previous_page = Color(1, 2, 3, 255);
                backend.style.colors.next_page = Color(4, 5, 6, 255);
                backend.style.colors.shadow = Color(0, 0, 0, 80);
                backend.style.layout_settings.shadow_radius = 4.0;
                let (mut host, view) = local_ui_link();
                let mut session = UiSession::new(view, backend);
                let mut model = UiModel {
                    revision: 42,
                    ..Default::default()
                };
                model.context.preedit = crate::Text::new("code");
                model.context.page = 1;
                model.context.candidates = vec![Candidate {
                    text: "候选".into(),
                    ..Default::default()
                }];
                host.publish_model(model.clone()).unwrap();
                session.flush_ui().unwrap();
                let hits = session.ui().backend().page_hits.clone();
                assert_eq!(hits.len(), 2);
                let point = |rect: Rect| {
                    (
                        (-1200.0 + (rect.x + rect.width / 2.0) * scale).round() as i32,
                        (60.0 + (rect.y + rect.height / 2.0) * scale).round() as i32,
                    )
                };
                for (down, rect) in &hits {
                    let (x, y) = point(*rect);
                    let action = session
                        .ui_mut()
                        .backend_mut()
                        .handle_pointer(PointerEvent::LeftClick { x, y })
                        .unwrap();
                    assert_eq!(action, UiAction::ScrollCandidates { down: *down });
                    assert!(session.dispatch_action(action).unwrap());
                    let intent = host.try_intent().unwrap().unwrap();
                    assert_eq!((intent.revision, intent.action), (42, action));
                    assert_eq!(
                        session
                            .ui_mut()
                            .backend_mut()
                            .handle_pointer(PointerEvent::Wheel { x, y, delta: -120 }),
                        None
                    );
                }
                // First and last page disable one glyph without moving either.
                for (page, total, disabled) in [(0, 0, false), (2, 3, true)] {
                    model.revision += 1;
                    model.context.page = page;
                    model.context.total_pages = total;
                    host.publish_model(model.clone()).unwrap();
                    session.flush_ui().unwrap();
                    assert_eq!(session.ui().backend().page_hits.len(), 1);
                    let rect = hits.iter().find(|(down, _)| *down == disabled).unwrap().1;
                    let (x, y) = point(rect);
                    assert_eq!(
                        session
                            .ui_mut()
                            .backend_mut()
                            .handle_pointer(PointerEvent::LeftClick { x, y }),
                        None
                    );
                }
                model.revision += 1;
                model.context = InputContext::default();
                host.publish_model(model).unwrap();
                session.flush_ui().unwrap();
                assert!(session.ui().backend().page_hits.is_empty());
                let (x, y) = point(hits[0].1);
                assert_eq!(
                    session
                        .ui_mut()
                        .backend_mut()
                        .handle_pointer(PointerEvent::LeftClick { x, y }),
                    None
                );
            }
        }
    }

    #[test]
    fn wheel_mode_is_ui_owned_and_preserves_revision_and_hit_indices() {
        use crate::protocol::view::HostUiPort;
        use crate::transport::local::local_ui_link;
        use crate::ui::UiSession;
        for paging in [false, true] {
            let mut backend = LegacyBackend::new(TestHost {
                placed_origin: Some((-800.0, 200.0)),
                dpi_scale: Some(1.5),
                ..Default::default()
            });
            backend.style.paging_on_scroll = paging;
            backend.style.mark_text = "◆".into();
            backend.style.colors.highlighted_mark = Color(12, 34, 56, 255);
            let (mut host, view) = local_ui_link();
            let mut session = UiSession::new(view, backend);
            let mut model = UiModel {
                revision: 42,
                ..Default::default()
            };
            model.context.candidates = vec![Candidate {
                text: "候选".into(),
                ..Default::default()
            }];
            host.publish_model(model.clone()).unwrap();
            session.flush_ui().unwrap();
            let rect = session.ui().backend().candidate_hits[0].1;
            let x = (-800.0 + (rect.x + rect.width / 2.0) * 1.5) as i32;
            let y = (200.0 + (rect.y + rect.height / 2.0) * 1.5) as i32;
            for delta in [-120, 120] {
                let action = session
                    .ui_mut()
                    .backend_mut()
                    .handle_pointer(PointerEvent::Wheel { x, y, delta })
                    .unwrap();
                assert_eq!(
                    action,
                    if paging {
                        UiAction::ScrollCandidates { down: delta < 0 }
                    } else {
                        UiAction::MoveCandidate { down: delta < 0 }
                    }
                );
                assert!(session.dispatch_action(action).unwrap());
                let intent = host.try_intent().unwrap().unwrap();
                assert_eq!((intent.revision, intent.action), (42, action));
            }
            assert_eq!(
                session
                    .ui_mut()
                    .backend_mut()
                    .handle_pointer(PointerEvent::Wheel { x, y, delta: 0 }),
                None
            );
            assert_eq!(
                session
                    .ui_mut()
                    .backend_mut()
                    .handle_pointer(PointerEvent::Wheel {
                        x: 0,
                        y: 0,
                        delta: -120
                    }),
                None
            );
            assert_eq!(session.ui().model(), &model);
        }
    }

    #[derive(Default)]
    struct TestHost {
        font_configurations: usize,
        frames: Vec<Frame>,
        visibility: Vec<bool>,
        position: Option<Rect>,
        placed_origin: Option<(f32, f32)>,
        dpi_scale: Option<f32>,
        work: Option<Rect>,
        place_frames: bool,
    }
    impl DirectCompositionHost for TestHost {
        type Error = std::convert::Infallible;
        type Layout = ();
        fn configure_fonts(&mut self, files: &[std::path::PathBuf]) -> std::io::Result<()> {
            if !files.is_empty() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "test host has no local fonts",
                ));
            }
            self.font_configurations += 1;
            Ok(())
        }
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
            self.work.unwrap_or(Rect {
                width: 1024.0,
                height: 768.0,
                ..Rect::default()
            })
        }
        fn window_origin(&self) -> (f32, f32) {
            if let Some(origin) = self.placed_origin {
                return origin;
            }
            let rect = self.position.unwrap_or_default();
            (rect.x, rect.y)
        }
        fn scale(&self) -> f32 {
            self.dpi_scale.unwrap_or(1.0)
        }
        fn present_frame(
            &mut self,
            frame: &Frame,
            _: CompositionSurfaceConfig,
        ) -> Result<(), Self::Error> {
            if self.place_frames {
                let work = self.work_area();
                let scale = self.scale();
                let (x, y) = placement::place_position(
                    frame.panel_position,
                    self.position.unwrap_or_default(),
                    ((frame.size.0 * scale).ceil(), (frame.size.1 * scale).ceil()),
                    Rect {
                        width: work.width * scale,
                        height: work.height * scale,
                        ..work
                    },
                    frame.placement_above,
                );
                self.placed_origin = Some((x as f32, y as f32));
            }
            self.frames.push(frame.clone());
            Ok(())
        }
        fn set_input_position(&mut self, rect: Rect) {
            self.position = Some(rect);
        }
        fn pointer_position(&self) -> Option<(f32, f32)> {
            Some((-210.0, 105.0))
        }
        fn set_visible(&mut self, value: bool) -> Result<(), Self::Error> {
            self.visibility.push(value);
            Ok(())
        }
    }

    #[test]
    fn fixed_position_model_reaches_frame_and_clicks_follow_current_dimensions_at_multiple_dpi() {
        use crate::protocol::model::PanelPosition;
        for scale in [1.0, 1.5, 2.0] {
            for position in [
                PanelPosition::Center,
                PanelPosition::TopRight,
                PanelPosition::BottomCenter,
            ] {
                let mut backend = LegacyBackend::new(TestHost {
                    place_frames: true,
                    dpi_scale: Some(scale),
                    work: Some(Rect {
                        x: -1600.0,
                        y: -200.0,
                        width: 800.0,
                        height: 600.0,
                    }),
                    ..Default::default()
                });
                let mut model = UiModel {
                    panel_position: position,
                    input_position: Some(Rect {
                        x: -1400.0,
                        y: 100.0,
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                for text in [
                    "short",
                    "a much longer candidate used after changing the window size",
                ] {
                    model.context.candidates = vec![Candidate {
                        text: text.into(),
                        ..Default::default()
                    }];
                    backend.update(&model).unwrap();
                    assert_eq!(backend.host.frames.last().unwrap().panel_position, position);
                    let rect = backend.candidate_hits[0].1;
                    let origin = backend.host.window_origin();
                    let x = (origin.0 + (rect.x + rect.width / 2.0) * scale) as i32;
                    let y = (origin.1 + (rect.y + rect.height / 2.0) * scale) as i32;
                    assert_eq!(
                        backend.handle_pointer(PointerEvent::LeftClick { x, y }),
                        Some(UiAction::SelectCandidate(0))
                    );
                }
                model.status.disabled = true;
                backend.update(&model).unwrap();
                assert_eq!(backend.host.visibility.last(), Some(&false));
                assert!(backend.candidate_hits.is_empty());
            }
        }
    }

    #[test]
    fn theme_repaint_keeps_host_revision_and_click_intents() {
        use crate::protocol::view::HostUiPort;
        use crate::transport::local::local_ui_link;
        use crate::ui::UiSession;
        let settings: settings::BackendSettings = toml::from_str(
            r#"
            [style]
            color_scheme='day'
            color_scheme_dark='night'
            [preset_color_schemes.day]
            back_color=0xffffff
            [preset_color_schemes.night]
            back_color=0x000000
        "#,
        )
        .unwrap();
        let mut backend = LegacyBackend::new(TestHost::default());
        backend.set_style(settings.resolve().unwrap()).unwrap();
        let (mut host, view) = local_ui_link();
        let mut session = UiSession::new(view, backend);
        let mut model = UiModel {
            revision: 42,
            ..Default::default()
        };
        model.context.candidates = vec![Candidate {
            text: "候选".into(),
            ..Default::default()
        }];
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        let hits = session
            .ui()
            .backend()
            .host()
            .frames
            .last()
            .unwrap()
            .candidate_hits
            .clone();
        for dark in [true, false] {
            assert!(session.ui_mut().backend_mut().set_dark_mode(dark));
            session.ui_mut().mark_dirty();
            session.flush_ui().unwrap();
            assert_eq!(session.ui().model(), &model);
            let frame = session.ui().backend().host().frames.last().unwrap();
            assert_eq!(frame.candidate_hits, hits);
            let expected = if dark {
                Color(0, 0, 0, 255)
            } else {
                Color(255, 255, 255, 255)
            };
            assert!(
                matches!(frame.commands[0], DrawCommand::FillRoundedRect {color, ..} if color == expected)
            );
            assert!(!session.ui_mut().backend_mut().set_dark_mode(dark));
        }
        assert!(
            session
                .dispatch_action(UiAction::SelectCandidate(0))
                .unwrap()
        );
        let intent = host.try_intent().unwrap().unwrap();
        assert_eq!(intent.revision, 42);
    }

    #[test]
    fn candidate_hits_stay_aligned_across_writing_modes_scale_and_fallback_changes() {
        let mut backend = LegacyBackend::new(TestHost {
            placed_origin: Some((-1200.0, 60.0)),
            ..Default::default()
        });
        backend.style.layout_settings.min_width = 0.0;
        backend.style.comment_font_size = 20.0;
        backend.style.label_font_size = 12.0;
        let mut model = UiModel::default();
        model.context.candidates = vec![
            Candidate {
                label: "1".into(),
                text: "Ag".into(),
                ..Default::default()
            };
            2
        ];
        for (layout, ltr) in [
            (CompositionLayout::Horizontal, false),
            (CompositionLayout::Vertical, false),
            (CompositionLayout::VerticalText, false),
            (CompositionLayout::VerticalText, true),
        ] {
            backend.style.layout = layout;
            backend.style.vertical_text_left_to_right = ltr;
            let mut cross_size = None;
            for scale in [1.0, 1.25, 1.5, 2.0] {
                backend.host_mut().dpi_scale = Some(scale);
                for (value, comment) in [("Ag", ""), ("中文", "注"), ("😀", "")] {
                    model.context.candidates[0].text = value.into();
                    model.context.candidates[1].comment = comment.into();
                    backend.update(&model).unwrap();
                    let frame = backend.host().frames.last().unwrap();
                    let cross = if layout.is_vertical_text() {
                        frame.size.0
                    } else {
                        frame.size.1
                    };
                    assert_eq!(*cross_size.get_or_insert(cross), cross);
                    let hit = frame.candidate_hits[1].1;
                    let x = (-1200.0 + (hit.x + hit.width / 2.0) * scale).round() as i32;
                    let y = (60.0 + (hit.y + hit.height - 1.0) * scale).round() as i32;
                    assert_eq!(
                        backend.handle_pointer(PointerEvent::LeftClick { x, y }),
                        Some(UiAction::SelectCandidate(1))
                    );
                }
            }
        }
    }

    #[test]
    fn fullscreen_pointer_hits_follow_final_font_probe_and_monitor_position() {
        let mut backend = LegacyBackend::new(TestHost {
            placed_origin: Some((-1536.0, 0.0)),
            dpi_scale: Some(1.5),
            ..Default::default()
        });
        let mut model = UiModel::default();
        model.context.candidates = vec![
            Candidate {
                text: "候选".into(),
                ..Default::default()
            };
            3
        ];
        for layout in [
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            backend.style.layout = layout;
            backend.update(&model).unwrap();
            let frame = backend.host().frames.last().unwrap();
            assert_eq!(frame.size, (1024.0, 768.0));
            assert_eq!(frame.candidate_hits.len(), 3);
            let hit = frame.candidate_hits[2].1;
            let x = (-1536.0 + (hit.x + hit.width / 2.0) * 1.5).round() as i32;
            let y = ((hit.y + hit.height / 2.0) * 1.5).round() as i32;
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftClick { x, y }),
                Some(UiAction::SelectCandidate(2))
            );
            assert_eq!(backend.style.font_size, 16.0);
        }
        assert_eq!(backend.host().frames.len(), 3);
    }

    #[test]
    fn wrapped_column_pointer_hits_use_placed_origin_scale_and_page_indices() {
        let mut backend = LegacyBackend::new(TestHost {
            placed_origin: Some((-500.0, 100.0)),
            dpi_scale: Some(1.5),
            ..Default::default()
        });
        backend.style.layout = CompositionLayout::VerticalText;
        backend.style.vertical_text_with_wrap = true;
        backend.style.candidate_spacing = 12.0;
        backend.style.layout_settings.max_height = 70.0;
        let mut model = UiModel::default();
        model.context.candidates = vec![
            Candidate {
                text: "字".into(),
                ..Default::default()
            };
            3
        ];
        for ltr in [true, false] {
            backend.style.vertical_text_left_to_right = ltr;
            backend.update(&model).unwrap();
            let [(0, a), (1, b), (2, c)] = backend.candidate_hits[..] else {
                panic!("missing hits")
            };
            assert_eq!(a.x, b.x);
            assert_ne!(a.x, c.x);
            let screen_x = |r: Rect| ((r.x + r.width / 2.0) * 1.5 - 500.0).round() as i32;
            // The lower part of the second column belongs to its sole candidate.
            let x = screen_x(c);
            let y = ((b.y + b.height / 2.0) * 1.5 + 100.0).round() as i32;
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftClick { x, y }),
                Some(UiAction::SelectCandidate(2))
            );
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftClick { x: screen_x(b), y }),
                Some(UiAction::SelectCandidate(1))
            );
            assert_eq!(
                backend.handle_pointer(PointerEvent::Wheel { x, y, delta: -120 }),
                Some(UiAction::MoveCandidate { down: true })
            );
            assert_eq!(
                backend.handle_pointer(PointerEvent::LeftClick {
                    x: (screen_x(a) + x) / 2,
                    y
                }),
                None
            );
        }
        // max_height = 0 still observes the monitor work area.
        backend.style.layout_settings.max_height = 0.0;
        model.context.candidates = vec![
            Candidate {
                text: "字".repeat(20),
                ..Default::default()
            };
            3
        ];
        backend.update(&model).unwrap();
        let hits = &backend.candidate_hits;
        assert_eq!(hits[0].1.x, hits[1].1.x);
        assert_ne!(hits[1].1.x, hits[2].1.x);
    }

    #[test]
    fn cursor_following_applies_only_to_standalone_ascii_icons() {
        let mut backend = LegacyBackend::new(TestHost::default());
        let mut model = UiModel {
            input_position: Some(Rect {
                x: 100.0,
                y: 200.0,
                ..Default::default()
            }),
            ..Default::default()
        };
        model.context.auxiliary = crate::Text::new("ABC");
        model.context.auxiliary_kind = Some(crate::protocol::model::AuxiliaryKind::AsciiMode);
        backend.style.ascii_tip_follow_cursor = true;
        backend.update(&model).unwrap();
        assert_eq!(backend.host().position, model.input_position);
        backend.style.ascii_tip_mode = AsciiTipMode::Icon;
        backend.update(&model).unwrap();
        assert_eq!(backend.host().window_origin(), (-210.0, 105.0));
        model.context.auxiliary_kind = Some(crate::protocol::model::AuxiliaryKind::Option);
        backend.update(&model).unwrap();
        assert_eq!(backend.host().position, model.input_position);
        model.context = InputContext::default();
        model.status.ascii_mode = true;
        backend.update(&model).unwrap();
        assert_eq!(backend.host().visibility.last(), Some(&false));
    }

    #[test]
    fn controller_builds_frame_and_forwards_visibility() {
        let mut ui = UiController::new(LegacyBackend::new(TestHost::default()));
        let context = InputContext {
            preedit: crate::protocol::model::Text::new("nihao"),
            candidates: vec![Candidate {
                label: "1".into(),
                text: "你好".into(),
                comment: String::new(),
            }],
            ..InputContext::default()
        };
        ui.update(context, InputStatus::default()).unwrap();
        let host = ui.backend().host();
        assert_eq!(host.visibility, vec![true]);
        assert!(!host.frames[0].commands.is_empty());
        assert!(host.frames[0].size.0 >= 120.0);
    }

    #[test]
    fn auxiliary_tip_has_no_schema_caption_candidate_minimum_or_stale_targets() {
        let mut backend = LegacyBackend::new(TestHost::default());
        backend.style.layout_settings.min_width = 600.0;
        backend.style.layout_settings.min_height = 200.0;
        let mut model = UiModel::default();
        model.status.schema_name = "朙月拼音".into();
        model.context.candidates.push(Candidate {
            text: "你".into(),
            ..Default::default()
        });
        backend.update(&model).unwrap();
        assert_eq!(backend.candidate_hits.len(), 1);
        model.context.candidates.clear();
        model.context.auxiliary = crate::Text::new("ABC");
        backend.update(&model).unwrap();
        assert!(backend.candidate_hits.is_empty());
        let frame = backend.host().frames.last().unwrap();
        let labels: Vec<_> = frame
            .commands
            .iter()
            .filter_map(|command| match command {
                DrawCommand::Text { value, .. } => Some(value.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(labels, ["ABC"]);
        assert!(frame.size.0 < 600.0 && frame.size.1 < 200.0);
        model.context = InputContext::default();
        backend.update(&model).unwrap();
        assert_eq!(backend.host().visibility, [true, true, false]);
        assert_eq!(backend.host().frames.len(), 2);
    }

    #[test]
    fn empty_context_hides_the_candidate_ui() {
        let mut ui = UiController::new(LegacyBackend::new(TestHost::default()));
        ui.update(InputContext::default(), InputStatus::default())
            .unwrap();
        assert_eq!(ui.backend().host().visibility, vec![false]);
    }

    #[test]
    fn backend_translates_pointer_hit_to_generic_candidate_action() {
        let mut backend = LegacyBackend::new(TestHost::default());
        let context = InputContext {
            candidates: vec![Candidate {
                label: "1".into(),
                text: "candidate".into(),
                comment: String::new(),
            }],
            ..InputContext::default()
        };
        backend
            .update(&crate::protocol::model::UiModel {
                context,
                input_position: Some(Rect {
                    x: 100.0,
                    y: 50.0,
                    width: 1.0,
                    height: 1.0,
                }),
                ..crate::protocol::model::UiModel::default()
            })
            .unwrap();

        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftClick { x: 120, y: 65 }),
            Some(UiAction::SelectCandidate(0))
        );
        assert_eq!(
            backend.handle_pointer(PointerEvent::Wheel {
                x: 120,
                y: 65,
                delta: -120,
            }),
            Some(UiAction::MoveCandidate { down: true })
        );
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftClick { x: 10, y: 10 }),
            None
        );
    }

    #[test]
    fn hit_testing_uses_placed_window_and_dpi_not_input_anchor() {
        let mut backend = LegacyBackend::new(TestHost {
            placed_origin: Some((-500.0, 200.0)),
            dpi_scale: Some(1.5),
            ..TestHost::default()
        });
        backend
            .update(&UiModel {
                context: InputContext {
                    candidates: vec![Candidate {
                        label: "1".into(),
                        text: "候选".into(),
                        comment: String::new(),
                    }],
                    ..InputContext::default()
                },
                input_position: Some(Rect {
                    x: 100.0,
                    y: 400.0,
                    ..Rect::default()
                }),
                ..UiModel::default()
            })
            .unwrap();
        let rect = backend.candidate_hits[0].1;
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftClick {
                x: (-500.0 + (rect.x + rect.width / 2.0) * 1.5) as i32,
                y: (200.0 + (rect.y + rect.height / 2.0) * 1.5) as i32,
            }),
            Some(UiAction::SelectCandidate(0))
        );
        assert_eq!(
            backend.handle_pointer(PointerEvent::LeftClick { x: 120, y: 420 }),
            None
        );
    }
}
