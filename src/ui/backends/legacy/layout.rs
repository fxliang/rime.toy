use super::settings::{Alignment, AsciiTipMode, FontFace, FontSlant};
use super::{
    CompositionStyle, Insets, LineSpacing, ScenePresentation, StatusIcon, TextFlow, TextMetrics,
    TextWrap,
};
use crate::protocol::model::{AuxiliaryKind, InputContext, InputStatus, Rect, Text};
use crate::ui::render::{
    Color as SceneColor, FontFaceSpec, FontSpec, HitRegion, RenderScene, SceneNode, TextAlign,
    TextCaret, TextFlowSpec, TextLineSpacing, TextWrapMode,
};

const ICON_SIZE: f32 = 32.0;

pub(super) fn hide_candidates(
    context: &InputContext,
    status: &InputStatus,
    style: &CompositionStyle,
) -> bool {
    let negative_margin =
        style.layout_settings.margin_x < 0.0 || style.layout_settings.margin_y < 0.0;
    // Like WeaselPanel::_UpdateHideCandidates, only pure tips bypass hiding.
    // A composition containing AUX is still an ordinary composition.
    let pure_tip = context.preedit.value.is_empty() && context.candidates.is_empty();
    negative_margin && !pure_tip && status.schema_id != ".default"
}

pub(super) fn icon_only(context: &InputContext, style: &CompositionStyle) -> bool {
    style.ascii_tip_mode == AsciiTipMode::Icon
        && context.auxiliary_kind == Some(AuxiliaryKind::AsciiMode)
        && !context.auxiliary.value.is_empty()
        && context.preedit.value.is_empty()
        && context.candidates.is_empty()
}

fn status_icon(context: &InputContext, status: &InputStatus) -> StatusIcon {
    if status.disabled || context.auxiliary_kind == Some(AuxiliaryKind::Deploying) {
        StatusIcon::Reload
    } else if status.ascii_mode {
        StatusIcon::Ascii
    } else if context.auxiliary_kind == Some(AuxiliaryKind::FullShape) {
        if status.full_shape {
            StatusIcon::Full
        } else {
            StatusIcon::Half
        }
    } else {
        StatusIcon::Chinese
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompositionLayout {
    #[default]
    Vertical,
    Horizontal,
    VerticalText,
    VerticalFullscreen,
    HorizontalFullscreen,
    VerticalTextFullscreen,
}

impl CompositionLayout {
    pub const fn is_vertical_text(self) -> bool {
        matches!(self, Self::VerticalText | Self::VerticalTextFullscreen)
    }
    pub const fn is_fullscreen(self) -> bool {
        matches!(
            self,
            Self::VerticalFullscreen | Self::HorizontalFullscreen | Self::VerticalTextFullscreen
        )
    }
}

type Measure<'a, E> = dyn FnMut(&str, &[FontFace], f32, TextFlow) -> Result<TextMetrics, E> + 'a;

struct TextRun {
    value: String,
    faces: Vec<FontFace>,
    size: f32,
    metrics: TextMetrics,
    flow: TextFlow,
    color: super::Color,
}

impl TextRun {
    fn scene_node(
        self,
        origin: (f32, f32),
        caret: Option<(u32, super::Color)>,
    ) -> (SceneNode, Insets) {
        let font = FontSpec {
            family: self
                .faces
                .first()
                .map(|face| face.family.clone())
                .unwrap_or_else(|| "Segoe UI".into()),
            point_size: self.size * 72.0 / 96.0,
            weight: self
                .faces
                .first()
                .and_then(|face| face.weight)
                .unwrap_or(400),
            italic: self.faces.first().is_some_and(|face| {
                matches!(face.slant, Some(FontSlant::Italic | FontSlant::Oblique))
            }),
            faces: self
                .faces
                .iter()
                .map(|face| FontFaceSpec {
                    family: face.family.clone(),
                    first: face.first,
                    last: face.last,
                    weight: face.weight,
                    italic: face.slant == Some(FontSlant::Italic),
                    oblique: face.slant == Some(FontSlant::Oblique),
                    stretch: face.stretch,
                })
                .collect(),
            align: TextAlign::Leading,
        };
        let node = SceneNode::Text {
            rect: Rect {
                x: origin.0,
                y: origin.1,
                width: self.metrics.extent.0,
                height: self.metrics.extent.1,
            },
            text: self.value,
            font,
            color: scene_color(self.color),
            flow: TextFlowSpec {
                vertical: self.flow.vertical,
                left_to_right: self.flow.left_to_right,
                wrap: match self.flow.wrap {
                    TextWrap::None => TextWrapMode::None,
                    TextWrap::Character(limit) => TextWrapMode::Character(limit),
                    TextWrap::WholeWord(limit) => TextWrapMode::WholeWord(limit),
                },
            },
            line_spacing: self
                .flow
                .uniform(self.size, self.metrics.line_count)
                .map(|(height, baseline)| TextLineSpacing { height, baseline }),
            caret: caret.map(|(position, color)| TextCaret {
                position,
                color: scene_color(color),
            }),
        };
        (node, self.metrics.overhang)
    }

    fn advance(&self) -> f32 {
        if self.flow.vertical {
            self.metrics.extent.1
        } else {
            self.metrics.extent.0
        }
    }

    fn column_offset(&self, width: f32, align: Alignment) -> f32 {
        // The final RTL mirroring makes the leading edge physically right.
        // Line spacing affects each measured box, never this alignment rule.
        align.offset(width, self.metrics.extent.0)
    }

    // Column positions are mirrored after packing. Ink is reported in physical
    // left/right order even for a right-to-left DirectWrite layout.
    fn column_ink(&self, width: f32, offset: f32) -> (f32, f32) {
        let ink = self.metrics.overhang;
        let (leading, trailing) = if self.flow.left_to_right {
            (ink.left, ink.right)
        } else {
            (ink.right, ink.left)
        };
        (
            leading - offset,
            offset + self.metrics.extent.0 + trailing - width,
        )
    }
}

struct LayoutCanvas {
    nodes: Vec<SceneNode>,
    /// Layout-only ink extents, aligned with nodes; never renderer objects.
    ink: Vec<Insets>,
    antialias_mode: super::settings::AntialiasMode,
    corner_style: super::settings::CornerStyle,
    fullscreen: bool,
    size: (f32, f32),
    candidate_hits: Vec<(usize, Rect)>,
    page_hits: Vec<(bool, Rect)>,
}

impl LayoutCanvas {
    fn new(style: &CompositionStyle) -> Self {
        Self {
            nodes: Vec::new(),
            ink: Vec::new(),
            antialias_mode: style.antialias_mode,
            corner_style: style.corner_style,
            fullscreen: style.layout.is_fullscreen(),
            size: (0.0, 0.0),
            candidate_hits: Vec::new(),
            page_hits: Vec::new(),
        }
    }

    fn push_scene(&mut self, node: SceneNode, ink: Option<Insets>) -> usize {
        self.nodes.push(node);
        self.ink.push(ink.unwrap_or_default());
        self.nodes.len() - 1
    }

    fn push_text(
        &mut self,
        run: TextRun,
        origin: (f32, f32),
        caret: Option<(u32, super::Color)>,
    ) -> usize {
        let (node, ink) = run.scene_node(origin, caret);
        let index = self.push_scene(node, None);
        self.ink[index] = ink;
        index
    }

    fn insert_scene(&mut self, index: usize, node: SceneNode, ink: Option<Insets>) {
        self.nodes.insert(index, node);
        self.ink.insert(index, ink.unwrap_or_default());
    }

    fn finish(self) -> LayoutOutput {
        let mut scene = RenderScene {
            size: crate::ui::render::Size {
                width: self.size.0,
                height: self.size.1,
            },
            background: SceneColor::TRANSPARENT,
            background_material: None,
            nodes: self.nodes,
            hit_regions: Vec::new(),
        };
        for (index, rect) in &self.candidate_hits {
            scene.hit_regions.push(HitRegion {
                id: format!("candidate:{index}"),
                rect: *rect,
            });
        }
        for (down, rect) in &self.page_hits {
            scene.hit_regions.push(HitRegion {
                id: if *down {
                    "page:next".into()
                } else {
                    "page:previous".into()
                },
                rect: *rect,
            });
        }
        LayoutOutput {
            scene,
            presentation: ScenePresentation {
                size: self.size,
                input_position: Rect::default(),
                panel_position: Default::default(),
                placement_above: None,
                fullscreen: self.fullscreen,
                antialias_mode: self.antialias_mode,
                corner_style: self.corner_style,
                explicit_origin: None,
                scale: None,
            },
            candidate_hits: self.candidate_hits,
            page_hits: self.page_hits,
            capture_bounds: Rect {
                width: self.size.0,
                height: self.size.1,
                ..Default::default()
            },
        }
    }
}

fn scene_color(color: super::Color) -> SceneColor {
    SceneColor {
        red: color.0,
        green: color.1,
        blue: color.2,
        alpha: color.3,
    }
}

fn fill_node(rect: Rect, radius: f32, color: super::Color) -> SceneNode {
    SceneNode::FillRect {
        rect,
        color: scene_color(color),
        corner_radius: radius,
    }
}

fn stroke_node(rect: Rect, radius: f32, width: f32, color: super::Color) -> SceneNode {
    SceneNode::StrokeRect {
        rect,
        color: scene_color(color),
        width,
        corner_radius: radius,
    }
}

fn shadow_node(
    rect: Rect,
    radius: f32,
    blur: f32,
    offset: (f32, f32),
    color: super::Color,
) -> SceneNode {
    SceneNode::Shadow {
        rect,
        color: scene_color(color),
        blur,
        offset,
        corner_radius: radius,
    }
}

fn is_shadow(node: &SceneNode) -> bool {
    match node {
        SceneNode::Shadow { .. } => true,
        SceneNode::RoundedCorners { child, .. } => {
            matches!(child.as_ref(), SceneNode::Shadow { .. })
        }
        _ => false,
    }
}

fn round_primitive(
    node: &mut SceneNode,
    info: super::rounding::RoundInfo,
    style: &CompositionStyle,
) {
    let border = style.layout_settings.border_width;
    let (radius, deduction) = match node {
        SceneNode::FillRect { corner_radius, .. } => (corner_radius, border / 2.0),
        SceneNode::StrokeRect { corner_radius, .. } => (corner_radius, border),
        SceneNode::Shadow { corner_radius, .. } => (corner_radius, 0.0),
        _ => return,
    };
    if info.hemispherical {
        *radius = (style.layout_settings.corner_radius - deduction).max(0.0);
    }
    if info.corners != [true; 4] {
        *node = SceneNode::RoundedCorners {
            corners: info.corners,
            child: Box::new(node.clone()),
        };
    }
}

/// Original Layout::offsetX/Y, before work-area clipping. Kept independent of
/// shadow opacity: transparent panel shadows still reserve candidate shadows.
pub(super) fn surface_insets(style: &CompositionStyle) -> (f32, f32) {
    let l = &style.layout_settings;
    let gap = if l.shadow_radius > 0.0 {
        l.shadow_radius
            * if l.shadow_offset_x != 0.0 || l.shadow_offset_y != 0.0 {
                1.5
            } else {
                2.0
            }
    } else {
        0.0
    };
    (
        2.0 * l.border_width
            + gap
            + if gap > 0.0 {
                l.shadow_offset_x.abs()
            } else {
                0.0
            },
        2.0 * l.border_width
            + gap
            + if gap > 0.0 {
                l.shadow_offset_y.abs()
            } else {
                0.0
            },
    )
}

fn icon_node(icon: StatusIcon, rect: Rect) -> SceneNode {
    SceneNode::Image {
        rect,
        resource: format!("status:{icon:?}"),
        opacity: 1.0,
    }
}

// Share the available line length across at most three segments. Short runs
// (usually the label or comment) keep their natural size. Re-measure only
// overflowing runs, preserving the same constraints for rendering.
fn wrap_runs<E>(
    runs: &mut [TextRun],
    mut available: f32,
    wrapping: fn(f32) -> TextWrap,
    measure: &mut Measure<'_, E>,
) -> Result<(), E> {
    let total = runs.iter().map(TextRun::advance).sum::<f32>();
    if total <= available {
        return Ok(());
    }
    let mut order = [0, 1, 2];
    let order = &mut order[..runs.len()];
    order.sort_unstable_by(|&a, &b| runs[a].advance().total_cmp(&runs[b].advance()));
    for (i, &index) in order.iter().enumerate() {
        let limit = (available / (runs.len() - i) as f32).floor().max(1.0);
        let run = &mut runs[index];
        if run.advance() > limit {
            run.flow.wrap = wrapping(limit);
            run.metrics = measure(&run.value, &run.faces, run.size, run.flow)?;
        }
        available -= run.advance();
    }
    Ok(())
}

// WeaselUI::Update counts Windows wchar_t units. Keep the terminal character
// intact and round a prefix ending inside a surrogate pair down to its start.
fn candidate_text(value: &str, limit: usize) -> String {
    if limit == 0 || value.len() <= limit {
        return value.to_owned();
    }
    let mut units = 0;
    let mut end = 0;
    for (i, ch) in value.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return format!("{}...{}", &value[..end], value.chars().next_back().unwrap());
        }
        if units < limit {
            end = i + ch.len_utf8();
        }
    }
    value.to_owned()
}

struct CandidateCell {
    runs: Vec<TextRun>,
    has_comment: bool,
    // Content bounds before highlight padding, centering and RTL mirroring.
    bounds: Rect,
}

// Include roles even when a candidate temporarily has no label or comment.
fn candidate_sizes(style: &CompositionStyle) -> [f32; 3] {
    let label = if style.label_format.is_empty() {
        0.0
    } else {
        style.label_font_size
    };
    let comment = if style.colors.comment.is_transparent()
        && style.colors.highlighted_comment.is_transparent()
    {
        0.0
    } else {
        style.comment_font_size
    };
    [label, style.font_size, comment]
}

/// Align each role's measured rectangle inside its candidate row.
/// A missing packing limit puts each candidate on its own row.
fn text_rows(
    cells: &mut [CandidateCell],
    (left, mut y): (f32, f32),
    limit: Option<f32>,
    style: &CompositionStyle,
    automatic: bool,
    mut previous_bottom: f32,
) {
    let l = &style.layout_settings;
    let mut minimum: f32 = 0.0;
    if automatic {
        for size in candidate_sizes(style) {
            minimum = minimum.max(LineSpacing::automatic_box(size, false).0);
        }
    }
    let mut first = 0;
    while first < cells.len() {
        let mut x = left;
        let mut end = first;
        let mut height = minimum;
        for cell in &mut cells[first..] {
            if end != first && limit.is_none_or(|right| x + cell.bounds.width > right) {
                break;
            }
            cell.bounds.x = x;
            height = height.max(cell.bounds.height);
            x += cell.bounds.width + style.candidate_spacing;
            end += 1;
        }
        // Reserve either row's potential highlight, regardless of selection.
        let (mut above_ink, mut below_ink) = (l.hilite_padding_y, l.hilite_padding_y);
        for run in cells[first..end].iter().flat_map(|cell| &cell.runs) {
            let m = &run.metrics;
            let offset = l.align_type.offset(height, m.extent.1);
            above_ink = above_ink.max(m.overhang.top - offset);
            below_ink = below_ink.max(offset + m.extent.1 + m.overhang.bottom - height);
        }
        // Use existing inter-row whitespace before introducing extra separation.
        y = y.max(previous_bottom + above_ink);
        for cell in &mut cells[first..end] {
            cell.bounds.y = y;
            cell.bounds.height = height;
        }
        previous_bottom = y + height + below_ink;
        y += height + style.candidate_spacing;
        first = end;
    }
}

/// Reserve a stable single-column width, growing it for natural multi-column
/// runs. Wrapped columns pack whole candidates and extend their last hits.
fn text_columns(
    cells: &mut [CandidateCell],
    (mut x, top): (f32, f32),
    limit: f32,
    style: &CompositionStyle,
    automatic: bool,
    mut bottom: f32,
    mut previous_end: f32,
) {
    let l = &style.layout_settings;
    let wrap = style.vertical_text_with_wrap;
    let spacing = style.candidate_spacing;
    let minimum = if automatic {
        let largest = candidate_sizes(style).into_iter().fold(0.0, f32::max);
        LineSpacing::automatic_box(largest, true).0
    } else {
        0.0
    };
    let mut first = 0;
    while first < cells.len() {
        let mut end = first;
        let mut y = top;
        let mut width = minimum;
        for cell in &mut cells[first..] {
            let rect = &mut cell.bounds;
            if end > first && (!wrap || y + rect.height > limit) {
                break;
            }
            rect.y = y;
            width = width.max(rect.width);
            bottom = bottom.max(y + rect.height);
            y += rect.height + spacing;
            end += 1;
        }
        let (mut before, mut after) = (l.hilite_padding_x, l.hilite_padding_x);
        for run in cells[first..end].iter().flat_map(|cell| &cell.runs) {
            let (leading, trailing) = run.column_ink(width, run.column_offset(width, l.align_type));
            before = before.max(leading);
            after = after.max(trailing);
        }
        x = x.max(previous_end + before);
        for cell in &mut cells[first..end] {
            cell.bounds.x = x;
            cell.bounds.width = width;
        }
        previous_end = x + width + after;
        x += width + spacing;
        first = end;
    }
    if wrap {
        for column in cells.chunk_by_mut(|a, b| a.bounds.x == b.bounds.x) {
            let last = &mut column.last_mut().unwrap().bounds;
            last.height = bottom - last.y;
        }
    }
}

pub(super) struct LayoutOutput {
    pub scene: RenderScene,
    pub presentation: ScenePresentation,
    pub candidate_hits: Vec<(usize, Rect)>,
    pub page_hits: Vec<(bool, Rect)>,
    pub capture_bounds: Rect,
}

impl LayoutOutput {
    pub fn size(&self) -> (f32, f32) {
        (self.scene.size.width, self.scene.size.height)
    }
}

/// Produce the scene-native layout result and the data needed to present it.
pub(super) fn compose_scene_output<E>(
    context: &InputContext,
    status: &InputStatus,
    style: &CompositionStyle,
    measure: impl FnMut(&str, &[FontFace], f32, TextFlow) -> Result<TextMetrics, E>,
) -> Result<LayoutOutput, E> {
    let mut canvas = compose_content(context, status, style, measure)?;
    // Paint every candidate shadow beneath every candidate/text run, including
    // adjacent rows. Keep the panel's own shadow behind its background.
    let has_panel_shadow = canvas.nodes.first().is_some_and(is_shadow);
    let mut nodes = std::mem::take(&mut canvas.nodes);
    let inks = std::mem::take(&mut canvas.ink);
    let mut pairs: Vec<_> = nodes
        .drain(..)
        .enumerate()
        .map(|(index, node)| (node, inks[index]))
        .collect();
    let mut pairs = pairs.drain(..);
    if has_panel_shadow {
        let (node, ink) = pairs.next().unwrap();
        canvas.push_scene(node, Some(ink));
    }
    if let Some((node, ink)) = pairs.next() {
        canvas.push_scene(node, Some(ink));
    }
    let mut foreground = Vec::new();
    for (node, ink) in pairs {
        if is_shadow(&node) {
            canvas.push_scene(node, Some(ink));
        } else {
            foreground.push((node, ink));
        }
    }
    for (node, ink) in foreground {
        canvas.push_scene(node, Some(ink));
    }
    // Only the final layout reserves transparent surface space. Font probes
    // measure content, never shadow pixels, and hits do not include the halo.
    let mut pad;
    if !canvas.fullscreen {
        let (x, y) = if icon_only(context, style) {
            (0.0, 0.0)
        } else {
            surface_insets(style)
        };
        pad = Insets {
            left: x,
            right: x,
            top: y,
            bottom: y,
        };
        let horizontal = (style.work_area_size.0 - canvas.size.0).max(0.0);
        let vertical = (style.work_area_size.1 - canvas.size.1).max(0.0);
        let sx = (horizontal / (pad.left + pad.right).max(1.0)).min(1.0);
        let sy = (vertical / (pad.top + pad.bottom).max(1.0)).min(1.0);
        pad.left *= sx;
        pad.right *= sx;
        pad.top *= sy;
        pad.bottom *= sy;
        for node in &mut canvas.nodes {
            transform_node(node, (pad.left, pad.top), false, 0.0);
        }
        for (_, rect) in &mut canvas.candidate_hits {
            rect.x += pad.left;
            rect.y += pad.top;
        }
        for (_, rect) in &mut canvas.page_hits {
            rect.x += pad.left;
            rect.y += pad.top;
        }
        canvas.size.0 += pad.left + pad.right;
        canvas.size.1 += pad.top + pad.bottom;
    } else {
        let (x, y) = surface_insets(style);
        pad = Insets {
            left: x.min(canvas.size.0 / 2.0),
            right: x.min(canvas.size.0 / 2.0),
            top: y.min(canvas.size.1 / 2.0),
            bottom: y.min(canvas.size.1 / 2.0),
        };
    }
    let mut output = canvas.finish();
    let l = &style.layout_settings;
    if style.colors.shadow.is_transparent() && l.shadow_radius > 0.0 {
        let (offset_x, offset_y) = surface_insets(style);
        let extra_x =
            (l.hilite_padding_x + offset_x - 2.0 * l.border_width - l.margin_x.abs()).max(0.0);
        let extra_y =
            (l.hilite_padding_y + offset_y - 2.0 * l.border_width - l.margin_y.abs()).max(0.0);
        let x = (pad.left - extra_x).max(0.0).min(output.size().0 / 2.0);
        let y = (pad.top - extra_y).max(0.0).min(output.size().1 / 2.0);
        output.capture_bounds = Rect {
            x,
            y,
            width: (output.size().0 - 2.0 * x).max(0.0),
            height: (output.size().1 - 2.0 * y).max(0.0),
        };
    }
    Ok(output)
}

fn compose_content<E>(
    context: &InputContext,
    status: &InputStatus,
    style: &CompositionStyle,
    mut measure: impl FnMut(&str, &[FontFace], f32, TextFlow) -> Result<TextMetrics, E>,
) -> Result<LayoutCanvas, E> {
    if icon_only(context, style) {
        let mut canvas = LayoutCanvas::new(style);
        canvas.fullscreen = false;
        canvas.size = (ICON_SIZE, ICON_SIZE);
        let icon = status_icon(context, status);
        canvas.push_scene(
            icon_node(
                icon,
                Rect {
                    width: ICON_SIZE,
                    height: ICON_SIZE,
                    ..Default::default()
                },
            ),
            None,
        );
        return Ok(canvas);
    }
    if !style.layout.is_fullscreen() || context.is_empty() {
        return compose_pass(context, status, style, &mut measure).map(|(canvas, _)| canvas);
    }
    let mut trial = style.clone();
    let (offset_x, offset_y) = surface_insets(style);
    // FullScreenLayout compares its inner layout (including both offsets)
    // against a work area with both offsets removed once more.
    let width = (style.work_area_size.0 - 4.0 * offset_x).max(1.0);
    let height = (style.work_area_size.1 - 4.0 * offset_y).max(1.0);
    let mut step = 32_i32;
    let largest = candidate_sizes(style).into_iter().fold(0.0, f32::max);
    let min_delta = 1 - (largest * 72.0 / 96.0).ceil() as i32;
    let mut delta = 0;
    let mut best = None;
    // Bound work for empty glyphs, pathological margins and huge work areas.
    let mut remaining = 32;
    loop {
        remaining -= 1;
        let (canvas, (w, h)) = compose_pass(context, status, &trial, &mut measure)?;
        let fits = w <= width && h <= height;
        if fits && (w > width * 31.0 / 32.0 || h > height * 31.0 / 32.0) {
            return Ok(canvas);
        }
        if fits != (step > 0) {
            step = -(step / 2);
        }
        // Derive probes from the configured sizes so a role hitting the
        // lower bound doesn't permanently change its relative size.
        delta = (delta + step).max(min_delta);
        let adjust = |size: f32| {
            // Zero is a disabled role, including during fullscreen enlargement.
            if size == 0.0 {
                0.0
            } else {
                (size + delta as f32 * (96.0 / 72.0)).max(96.0 / 72.0)
            }
        };
        let before = (
            trial.font_size,
            trial.label_font_size,
            trial.comment_font_size,
        );
        let after = (
            adjust(style.font_size),
            adjust(style.label_font_size),
            adjust(style.comment_font_size),
        );
        if remaining == 0 || before == after {
            return Ok(if fits { canvas } else { best.unwrap_or(canvas) });
        }
        if fits {
            best = Some(canvas);
        }
        (
            trial.font_size,
            trial.label_font_size,
            trial.comment_font_size,
        ) = after;
    }
}

fn compose_pass<E>(
    context: &InputContext,
    status: &InputStatus,
    style: &CompositionStyle,
    measure: &mut Measure<'_, E>,
) -> Result<(LayoutCanvas, (f32, f32)), E> {
    // StandardLayout::ShouldDisplayStatusIcon suppresses icons for fullscreen
    // messages with text. Never show an idle window solely from ascii_mode.
    let has_aux = !context.auxiliary.value.is_empty();
    let show_icon = if has_aux {
        !style.layout.is_fullscreen()
            && !(context.auxiliary_kind == Some(AuxiliaryKind::AsciiMode)
                && style.ascii_tip_mode == AsciiTipMode::Text)
    } else {
        status.ascii_mode && !context.preedit.value.is_empty()
    };
    let mut icon_rect = None;
    let l = &style.layout_settings;
    let colors = &style.colors;
    let vertical = style.layout.is_vertical_text();
    let horizontal = matches!(
        style.layout,
        CompositionLayout::Horizontal | CompositionLayout::HorizontalFullscreen
    );
    let explicit = l.linespacing != 0 && l.baseline != 0;
    let make_run =
        |value: String, faces: &[FontFace], size, color, measure: &mut Measure<'_, E>| {
            let spacing = if explicit {
                let height = size * l.linespacing as f32 / 100.0;
                let baseline = if vertical {
                    height / 2.0
                } else {
                    size * l.baseline as f32 / 100.0
                };
                LineSpacing::Explicit { height, baseline }
            } else {
                LineSpacing::Automatic
            };
            let flow = TextFlow {
                vertical,
                left_to_right: style.vertical_text_left_to_right,
                wrap: TextWrap::None,
                spacing,
            };
            let metrics = measure(&value, faces, size, flow)?;
            Ok::<_, E>(TextRun {
                value,
                faces: faces.to_vec(),
                size,
                metrics,
                flow,
                color,
            })
        };
    // Wrapped columns use the legacy margins and spacing, which already
    // reserve room for the padded highlight in both directions.
    let has_candidates = !context.candidates.is_empty();
    // StandardLayout enables the pair only when both colors are visible.
    // Keep disabled arrows in the normal text color, with no clickable hit.
    let mut page_runs = Vec::new();
    if has_candidates
        && !colors.previous_page.is_transparent()
        && !colors.next_page.is_transparent()
        && (!context.preedit.value.is_empty() || has_aux)
    {
        for (value, enabled, color) in [
            ("<", context.page > 0, colors.previous_page),
            (
                ">",
                context.total_pages == 0 || context.page < context.total_pages.saturating_sub(1),
                colors.next_page,
            ),
        ] {
            page_runs.push((
                enabled,
                make_run(
                    value.into(),
                    &style.font_faces,
                    style.font_size,
                    if enabled { color } else { colors.text },
                    measure,
                )?,
            ));
        }
    }
    let page_advance = if page_runs.is_empty() {
        0.0
    } else {
        page_runs.iter().map(|(_, run)| run.advance()).sum::<f32>()
            + l.hilite_spacing
            + 2.0
                * if vertical {
                    l.hilite_padding_y
                } else {
                    l.hilite_padding_x
                }
    };
    let page_cross = page_runs
        .iter()
        .map(|(_, run)| {
            if vertical {
                run.metrics.extent.0
            } else {
                run.metrics.extent.1
            }
        })
        .fold(0.0, f32::max);
    let mut page_header = None;
    // Weasel's real_margin already includes the minimum highlight padding.
    // Adding it a second time prevents zero-margin themes from reaching edges.
    let px = l.margin_x.abs().max(l.hilite_padding_x);
    let py = l.margin_y.abs().max(l.hilite_padding_y);
    let (work_width, work_height) = style.work_area_size;
    let max_width = if style.layout.is_fullscreen() {
        work_width
    } else if style.width > 0.0 {
        style.width
    } else if l.max_width > 0.0 {
        l.max_width.min(work_width)
    } else {
        work_width
    };
    let max_height = if !style.layout.is_fullscreen() && l.max_height > 0.0 {
        l.max_height.min(work_height)
    } else {
        work_height
    };
    // In fullscreen the legacy renderer removes the line limit and adjusts
    // fonts instead. The separate candidate packing pass still uses the viewport.
    let configured = if vertical { l.max_height } else { l.max_width };
    let line_limit = if style.layout.is_fullscreen() || configured == 0.0 {
        f32::INFINITY
    } else if vertical {
        max_height - 2.0 * py
    } else {
        max_width - 2.0 * px
    };
    let mut canvas = LayoutCanvas::new(style);
    let (mut x, mut y) = (px, py);
    let (mut right, mut bottom) = (px, py);
    let mut previous_end = f32::NEG_INFINITY;
    let mut reverse_groups = Vec::new();
    let mut header_decorations = Vec::new();
    for text in [&context.preedit, &context.auxiliary] {
        if text.value.is_empty() {
            continue;
        }
        let command_start = canvas.nodes.len();
        let (parts, cursor) = inline_parts(text);
        let cursor = cursor.and_then(|offset| cursor_part(&parts, offset));
        let split = parts
            .iter()
            .any(|part| part.kind == InlinePartKind::Highlighted);
        let spacing = if split { l.hilite_spacing } else { 0.0 };
        let mut runs = Vec::with_capacity(parts.len());
        for part in &parts {
            let color = if part.kind == InlinePartKind::Highlighted {
                colors.selected_text
            } else {
                colors.text
            };
            runs.push(make_run(
                part.value.to_string(),
                &style.font_faces,
                style.font_size,
                color,
                measure,
            )?);
        }
        let with_icon = show_icon && icon_rect.is_none();
        let with_pages = !page_runs.is_empty() && page_header.is_none();
        let page_space = if with_pages {
            page_advance + l.spacing
        } else {
            0.0
        };
        let icon_space = if with_icon {
            l.spacing + ICON_SIZE
        } else {
            0.0
        };
        let gaps = parts.iter().filter(|p| p.kind.has_gap_after()).count() as f32 * spacing;
        wrap_runs(
            &mut runs,
            line_limit - icon_space - page_space - gaps,
            TextWrap::Character,
            measure,
        )?;
        // 与旧版 _GetPreeditSize/_PrecomputePreeditRects 一致：
        // before/hilite/after 分别测量，并在非空段之间保留 hilite_spacing。
        let mut rects = Vec::with_capacity(runs.len());
        let (box_width, box_height) = if vertical {
            let column_width = runs
                .iter()
                .map(|run| run.metrics.extent.0)
                .fold(0.0, f32::max);
            let mut offset = 0.0;
            for (index, run) in runs.iter().enumerate() {
                rects.push(Rect {
                    x: 0.0,
                    y: offset,
                    width: column_width,
                    height: run.metrics.extent.1,
                });
                offset += run.metrics.extent.1;
                if parts[index].kind.has_gap_after() {
                    offset += spacing;
                }
            }
            (column_width, offset)
        } else {
            let line_height = runs
                .iter()
                .map(|run| run.metrics.extent.1)
                .fold(0.0, f32::max);
            let mut offset = 0.0;
            for (index, run) in runs.iter().enumerate() {
                rects.push(Rect {
                    x: offset,
                    y: 0.0,
                    width: run.metrics.extent.0,
                    height: line_height,
                });
                offset += run.metrics.extent.0;
                if parts[index].kind.has_gap_after() {
                    offset += spacing;
                }
            }
            (offset, line_height)
        };
        // Reserve the cross-axis size once and center the icon on the first
        // inline row (or column). Candidate cells keep their own hit regions.
        let (mut width, mut height) = match (with_icon, vertical) {
            (true, true) => (box_width.max(ICON_SIZE), box_height + l.spacing + ICON_SIZE),
            (true, false) => (box_width + l.spacing + ICON_SIZE, box_height.max(ICON_SIZE)),
            _ => (box_width, box_height),
        };
        if with_pages {
            if vertical {
                height += page_space;
                width = width.max(page_cross);
            } else {
                width += page_space;
                height = height.max(page_cross);
            }
        }
        if vertical {
            let inset = (width - box_width) / 2.0;
            let padding = if split { l.hilite_padding_x } else { 0.0 };
            let (mut before, mut after) = (padding, padding);
            for run in &runs {
                let (leading, trailing) = run.column_ink(box_width, 0.0);
                before = before.max(leading);
                after = after.max(trailing);
            }
            x = x.max(previous_end + before - inset);
            previous_end = x + width + after - inset;
        } else {
            // A tall combining mark can reach into the preceding line even
            // when both layouts individually fit within the panel.
            let inset = (height - box_height) / 2.0;
            let padding = if split { l.hilite_padding_y } else { 0.0 };
            let mut above = padding;
            let mut below = padding;
            for run in &runs {
                let m = &run.metrics;
                above = above.max(m.overhang.top);
                below = below.max(m.extent.1 + m.overhang.bottom - box_height);
            }
            y = y.max(previous_end + above - inset);
            previous_end = y + height + below - inset;
        }
        let text_x = x + if vertical {
            (width - box_width) / 2.0
        } else {
            0.0
        };
        let text_y = y + if vertical {
            0.0
        } else {
            (height - box_height) / 2.0
        };
        if with_pages {
            page_header = Some((
                Rect {
                    x,
                    y,
                    width,
                    height,
                },
                icon_space,
            ));
        }
        if with_icon {
            icon_rect = Some(Rect {
                x: x + if vertical {
                    (width - ICON_SIZE) / 2.0
                } else {
                    width - ICON_SIZE
                },
                y: y + if vertical {
                    height - ICON_SIZE
                } else {
                    (height - ICON_SIZE) / 2.0
                },
                width: ICON_SIZE,
                height: ICON_SIZE,
            });
        }
        for (index, run) in runs.into_iter().enumerate() {
            let rect = rects[index];
            let origin = (text_x + rect.x, text_y + rect.y);
            if parts[index].kind == InlinePartKind::Highlighted
                && l.shadow_radius > 0.0
                && !colors.selected_shadow.is_transparent()
            {
                canvas.push_scene(
                    shadow_node(
                        Rect {
                            x: origin.0 - l.hilite_padding_x,
                            y: origin.1 - l.hilite_padding_y,
                            width: rect.width + 2.0 * l.hilite_padding_x,
                            height: rect.height + 2.0 * l.hilite_padding_y,
                        },
                        l.hilited_corner_radius,
                        l.shadow_radius,
                        (l.shadow_offset_x, l.shadow_offset_y),
                        colors.selected_shadow,
                    ),
                    None,
                );
            }
            if parts[index].kind == InlinePartKind::Highlighted
                && !colors.selected_text_background.is_transparent()
            {
                canvas.push_scene(
                    fill_node(
                        Rect {
                            x: origin.0 - l.hilite_padding_x,
                            y: origin.1 - l.hilite_padding_y,
                            width: rect.width + 2.0 * l.hilite_padding_x,
                            height: rect.height + 2.0 * l.hilite_padding_y,
                        },
                        l.hilited_corner_radius,
                        colors.selected_text_background,
                    ),
                    None,
                );
            }
            let caret = cursor
                .filter(|(part, _)| *part == index)
                .map(|(_, position)| (position, colors.text));
            canvas.push_text(run, origin, caret);
        }
        right = right.max(x + width);
        bottom = bottom.max(y + height);
        header_decorations.push((
            Rect {
                x: text_x - l.hilite_padding_x,
                y: text_y - l.hilite_padding_y,
                width: box_width + 2.0 * l.hilite_padding_x,
                height: box_height + 2.0 * l.hilite_padding_y,
            },
            command_start..canvas.nodes.len(),
        ));
        reverse_groups.push((command_start..canvas.nodes.len(), y, height, None));
        if vertical {
            x += width + l.spacing;
        } else {
            y += height + l.spacing;
        }
    }
    let candidates_start = (x, y);
    let row_layout = !vertical && !horizontal;
    let roles_rtl = row_layout && style.vertical_right_to_left;
    let mut comment_column: f32 = 0.0;
    let count = context.candidates.len().min(style.candidate_limit).min(100);
    // _CalcMarkMetrics reserves a leading slot in every cell, even when the
    // highlighted index is invalid. Transparent marks reserve nothing.
    let mut mark = if count > 0 && !colors.highlighted_mark.is_transparent() {
        Some(make_run(
            if style.mark_text.is_empty() {
                "|".into()
            } else {
                style.mark_text.clone()
            },
            &style.font_faces,
            style.font_size,
            colors.highlighted_mark,
            measure,
        )?)
    } else {
        None
    };
    let bar = style.mark_text.is_empty();
    let (mark_width, mark_height, mark_gap) = if let Some(run) = &mark {
        let (mut w, mut h) = run.metrics.extent;
        if bar {
            let scale = if explicit {
                l.linespacing as f32 / 100.0
            } else {
                1.0
            };
            if vertical {
                h = (w / 7.0 / scale).floor().max(6.0);
            } else {
                w = (h / 7.0 / scale).floor().max(6.0);
            }
        }
        (
            w,
            h,
            if vertical { h } else { w } + if bar { 0.0 } else { l.hilite_spacing },
        )
    } else {
        (0.0, 0.0, 0.0)
    };
    let mut cells = Vec::with_capacity(count);
    for (index, candidate) in context.candidates[..count].iter().enumerate() {
        let selected = index == context.highlighted;
        let comment_color = if selected {
            colors.highlighted_comment
        } else {
            colors.comment
        };
        let has_comment = style.comment_font_size > 0.0
            && !candidate.comment.is_empty()
            && !comment_color.is_transparent();
        let mut runs = Vec::with_capacity(3);
        for (text, faces, size, color) in [
            (
                if style.label_font_size == 0.0 || candidate.label.is_empty() {
                    String::new()
                } else {
                    style.label_format.render(&candidate.label)
                },
                &style.label_font_faces,
                style.label_font_size,
                if selected {
                    colors.highlighted_label
                } else {
                    colors.label
                },
            ),
            (
                candidate_text(&candidate.text, style.candidate_abbreviate_length),
                &style.font_faces,
                style.font_size,
                if selected {
                    colors.highlighted
                } else {
                    colors.candidate
                },
            ),
            (
                if has_comment {
                    candidate.comment.clone()
                } else {
                    String::new()
                },
                &style.comment_font_faces,
                style.comment_font_size,
                comment_color,
            ),
        ] {
            if !text.is_empty() {
                runs.push(make_run(text, faces, size, color, measure)?);
            }
        }
        let role_gap = if roles_rtl {
            l.spacing.max(l.hilite_spacing)
        } else {
            l.hilite_spacing
        };
        let gaps = runs.len().saturating_sub(1) as f32 * role_gap;
        wrap_runs(
            &mut runs,
            line_limit - gaps - mark_gap,
            TextWrap::WholeWord,
            measure,
        )?;
        let text_width = if vertical {
            runs.iter().map(|r| r.metrics.extent.0).fold(0.0, f32::max)
        } else {
            runs.iter().map(|r| r.metrics.extent.0).sum::<f32>() + gaps
        };
        if row_layout && has_comment {
            comment_column = comment_column.max(text_width - runs.last().unwrap().metrics.extent.0);
        }
        let text_height = if vertical {
            runs.iter().map(|r| r.metrics.extent.1).sum::<f32>() + gaps
        } else {
            runs.iter().map(|r| r.metrics.extent.1).fold(0.0, f32::max)
        };
        cells.push(CandidateCell {
            runs,
            has_comment,
            bounds: Rect {
                width: if vertical {
                    text_width.max(if bar { 0.0 } else { mark_width })
                } else {
                    text_width + mark_gap
                }
                .max(1.0),
                height: if vertical {
                    text_height + mark_gap
                } else {
                    text_height.max(if bar { 0.0 } else { mark_height })
                }
                .max(1.0),
                ..Default::default()
            },
        });
    }
    if vertical {
        text_columns(
            &mut cells,
            candidates_start,
            max_height - py,
            style,
            !explicit,
            bottom,
            previous_end,
        );
    } else {
        if row_layout {
            for cell in cells.iter_mut().filter(|cell| cell.has_comment) {
                // A wide comment in another row can exceed the remaining
                // space at the shared tab stop. Move it left without overlap.
                let aligned =
                    mark_gap + comment_column + cell.runs.last().unwrap().metrics.extent.0;
                cell.bounds.width = cell.bounds.width.max(aligned.min(line_limit));
            }
        }
        text_rows(
            &mut cells,
            candidates_start,
            horizontal.then_some(max_width - px),
            style,
            !explicit,
            previous_end,
        );
    }
    let mut row_decorations = Vec::new();
    let mut candidate_decorations = Vec::new();
    let mut rtl_commands = Vec::new();
    for (index, cell) in cells.into_iter().enumerate() {
        let decoration_start = row_decorations.len();
        let command_start = canvas.nodes.len();
        let Rect {
            x,
            y,
            width: text_width,
            height: text_height,
        } = cell.bounds;
        let rect = Rect {
            x: x - l.hilite_padding_x,
            y: y - l.hilite_padding_y,
            width: text_width + 2.0 * l.hilite_padding_x,
            height: text_height + 2.0 * l.hilite_padding_y,
        };
        canvas.candidate_hits.push((index, rect));
        let (fill, border) = if index == context.highlighted {
            (colors.highlight, colors.highlighted_border)
        } else {
            (colors.candidate_background, colors.candidate_border)
        };
        let hovered = style.hovered == Some(index) && index != context.highlighted;
        let half = |mut color: super::Color| {
            color.3 /= 2;
            color
        };
        let shadow = if hovered {
            half(colors.highlighted_shadow)
        } else if index == context.highlighted {
            colors.highlighted_shadow
        } else {
            colors.candidate_shadow
        };
        if l.shadow_radius > 0.0 && !shadow.is_transparent() {
            row_decorations.push(canvas.nodes.len());
            canvas.push_scene(
                shadow_node(
                    rect,
                    l.hilited_corner_radius,
                    l.shadow_radius,
                    (l.shadow_offset_x, l.shadow_offset_y),
                    shadow,
                ),
                None,
            );
        }
        // Weasel draws the half-alpha hover decoration beneath the normal
        // candidate fill/border. Text and the engine's highlighted mark stay put.
        if hovered {
            let color = half(colors.highlight);
            if !color.is_transparent() {
                row_decorations.push(canvas.nodes.len());
                canvas.push_scene(fill_node(rect, l.hilited_corner_radius, color), None);
            }
        }
        if !fill.is_transparent() {
            row_decorations.push(canvas.nodes.len());
            canvas.push_scene(fill_node(rect, l.hilited_corner_radius, fill), None);
        }
        if l.border_width > 0.0 && !border.is_transparent() {
            row_decorations.push(canvas.nodes.len());
            canvas.push_scene(
                stroke_node(
                    rect,
                    (l.hilited_corner_radius - l.border_width / 2.0).max(0.0),
                    l.border_width,
                    border,
                ),
                None,
            );
        }
        candidate_decorations.push(row_decorations[decoration_start..].to_vec());
        if index == context.highlighted
            && let Some(run) = mark.take()
        {
            if bar {
                let width = (rect.width - 2.0 * l.hilite_padding_x)
                    .min(rect.width - 2.0 * l.hilited_corner_radius)
                    .min(rect.width * 0.618)
                    .max(0.0);
                let height = (rect.height - 2.0 * l.hilite_padding_y)
                    .min(rect.height - 2.0 * l.hilited_corner_radius)
                    .min(rect.height * 0.618)
                    .max(0.0);
                let mut mark_rect = if vertical {
                    Rect {
                        x: rect.x + (rect.width - width) / 2.0,
                        y: rect.y,
                        width,
                        height: mark_height.min(rect.height),
                    }
                } else {
                    Rect {
                        x: rect.x,
                        y: rect.y + (rect.height - height) / 2.0,
                        width: mark_width.min(rect.width),
                        height,
                    }
                };
                if style.pressed == Some(index) {
                    let (dx, dy) = (mark_rect.width * 0.1, mark_rect.height * 0.1);
                    mark_rect.x += dx;
                    mark_rect.y += dy;
                    mark_rect.width *= 0.8;
                    mark_rect.height *= 0.8;
                }
                canvas.push_scene(
                    fill_node(
                        mark_rect,
                        if vertical {
                            mark_rect.height
                        } else {
                            mark_rect.width
                        } / 2.0,
                        colors.highlighted_mark,
                    ),
                    None,
                );
            } else {
                let origin = if vertical {
                    (x + (text_width - mark_width) / 2.0, y)
                } else {
                    (x, y + (text_height - mark_height) / 2.0)
                };
                canvas.push_text(run, origin, None);
            }
        }
        let (mut tx, mut ty) = (
            x + if vertical { 0.0 } else { mark_gap },
            y + if vertical { mark_gap } else { 0.0 },
        );
        let run_count = cell.runs.len();
        let mut rtl_edge = x + text_width;
        for (run_index, run) in cell.runs.into_iter().enumerate() {
            let is_comment = cell.has_comment && run_index + 1 == run_count;
            if row_layout && cell.has_comment && run_index + 1 == run_count {
                tx = x + text_width - run.metrics.extent.0;
            }
            if roles_rtl {
                if is_comment {
                    tx = x + mark_gap;
                } else {
                    rtl_edge -= run.metrics.extent.0;
                    tx = rtl_edge;
                    rtl_edge -= l.spacing.max(l.hilite_spacing);
                }
            }
            let origin = if vertical {
                (tx + run.column_offset(text_width, l.align_type), ty)
            } else {
                (
                    tx,
                    ty + l.align_type.offset(text_height, run.metrics.extent.1),
                )
            };
            let extent = run.metrics.extent;
            // Transparent labels and body text still occupy their original cells.
            if !run.color.is_transparent() {
                if roles_rtl && !is_comment {
                    rtl_commands.push((canvas.nodes.len(), x + text_width));
                }
                canvas.push_text(run, origin, None);
            }
            if vertical {
                ty += extent.1 + l.hilite_spacing;
            } else {
                tx += extent.0 + l.hilite_spacing;
            }
        }
        right = right.max(x + text_width);
        bottom = bottom.max(y + text_height);
        reverse_groups.push((
            command_start..canvas.nodes.len(),
            y,
            text_height,
            Some(index),
        ));
    }
    let minimum = if has_candidates {
        (l.min_width, l.min_height)
    } else {
        (0.0, 0.0)
    };
    let mut natural = (
        (right + px).max(minimum.0).max(1.0),
        (bottom + py).max(minimum.1).max(1.0),
    );
    canvas.size = if style.layout.is_fullscreen() {
        style.work_area_size
    } else {
        (natural.0.min(max_width), natural.1.min(max_height))
    };
    if style.width > 0.0 && !style.layout.is_fullscreen() {
        canvas.size.0 = style.width;
    }
    let mut header_extras = Vec::new();
    if let Some((header, icon_space)) = page_header {
        // Align to the content's trailing edge, before a possible status icon.
        // Use natural, not clipped size: a clipped arrow must not turn into an
        // invisible or overlapping action elsewhere in the panel.
        let mut along = if vertical {
            natural.1 - py
        } else {
            natural.0 - px
        } - icon_space
            - page_advance
            + if vertical {
                l.hilite_padding_y
            } else {
                l.hilite_padding_x
            };
        for (down, (enabled, run)) in [false, true].into_iter().zip(page_runs) {
            let (w, h) = run.metrics.extent;
            let origin = if vertical {
                (header.x + (header.width - w) / 2.0, along)
            } else {
                (along, header.y + (header.height - h) / 2.0)
            };
            if enabled {
                canvas.page_hits.push((
                    down,
                    Rect {
                        x: origin.0,
                        y: origin.1,
                        width: w,
                        height: h,
                    },
                ));
            }
            along += run.advance() + l.hilite_spacing;
            canvas.push_text(run, origin, None);
            header_extras.push(canvas.nodes.len() - 1);
        }
    }
    if let Some(mut rect) = icon_rect {
        if vertical {
            rect.y = rect.y.max(natural.1 - py - ICON_SIZE);
        } else {
            rect.x = rect.x.max(natural.0 - px - ICON_SIZE);
        }
        let icon = status_icon(context, status);
        canvas.push_scene(icon_node(icon, rect), None);
        header_extras.push(canvas.nodes.len() - 1);
    }
    let offset = if style.layout.is_fullscreen() {
        (
            ((canvas.size.0 - natural.0) / 2.0).max(0.0),
            ((canvas.size.1 - natural.1) / 2.0).max(0.0),
        )
    } else {
        (0.0, 0.0)
    };
    if row_layout {
        let right_edge = (natural.0.min(canvas.size.0) - px + l.hilite_padding_x).max(0.0);
        for (index, previous_right) in rtl_commands {
            transform_node(
                &mut canvas.nodes[index],
                (right_edge - l.hilite_padding_x - previous_right, 0.0),
                false,
                0.0,
            );
        }
        for (_, rect) in &mut canvas.candidate_hits {
            rect.width = (right_edge - rect.x).max(0.0);
        }
        // Expand candidate fills and strokes to the hit width, excluding preedit/AUX.
        for &index in &row_decorations {
            let (SceneNode::FillRect { rect, .. }
            | SceneNode::StrokeRect { rect, .. }
            | SceneNode::Shadow { rect, .. }) = &mut canvas.nodes[index]
            else {
                unreachable!()
            };
            rect.width = (right_edge - rect.x).max(0.0);
        }
    }
    // _HighlightRect reduces the path radius by half the border, but keeps
    // the same rectangle. The stroke straddles that path; surface_insets
    // reserves the outer pixels rather than shrinking the candidate outline.
    let (text_round, candidate_rounds) = super::rounding::prepare(
        style,
        if canvas.fullscreen {
            natural
        } else {
            canvas.size
        },
        header_decorations.first().map(|(rect, _)| *rect),
        &canvas.candidate_hits,
    );
    // Selection fills/shadows use the same text-round table as WeaselUI.
    let mut text_style = style.clone();
    text_style.layout_settings.border_width = 0.0;
    for (_, range) in header_decorations {
        for node in &mut canvas.nodes[range] {
            round_primitive(node, text_round, &text_style);
        }
    }
    for (indices, info) in candidate_decorations.into_iter().zip(candidate_rounds) {
        for index in indices {
            round_primitive(&mut canvas.nodes[index], info, style);
        }
    }
    if style.reversed && style.layout == CompositionLayout::Vertical {
        // Move complete blocks, never mirror glyphs, multiline runs or carets.
        // Candidate indices retain engine order while visual rows reverse.
        let top = reverse_groups.first().map_or(py, |(_, y, _, _)| *y);
        let bottom = reverse_groups
            .iter()
            .map(|(_, y, h, _)| y + h)
            .fold(top, f32::max);
        let header_shift = reverse_groups
            .first()
            .filter(|(_, _, _, i)| i.is_none())
            .map_or(0.0, |(_, y, h, _)| top + bottom - 2.0 * y - h);
        for (range, y, height, candidate) in reverse_groups {
            let dy = top + bottom - 2.0 * y - height;
            for node in &mut canvas.nodes[range] {
                if let SceneNode::RoundedCorners { corners, .. } = node {
                    corners.swap(0, 3);
                    corners.swap(1, 2);
                }
                transform_node(node, (0.0, dy), false, 0.0);
            }
            if let Some(index) = candidate {
                if let Some((_, rect)) = canvas.candidate_hits.iter_mut().find(|(i, _)| *i == index)
                {
                    rect.y += dy;
                }
            }
        }
        for index in header_extras {
            transform_node(&mut canvas.nodes[index], (0.0, header_shift), false, 0.0);
        }
        for (_, rect) in &mut canvas.page_hits {
            rect.y += header_shift;
        }
    }
    for node in &mut canvas.nodes {
        transform_node(
            node,
            offset,
            vertical && !style.vertical_text_left_to_right,
            canvas.size.0,
        );
    }
    for (_, rect) in &mut canvas.candidate_hits {
        rect.x += offset.0;
        rect.y += offset.1;
        if vertical && !style.vertical_text_left_to_right {
            rect.x = canvas.size.0 - rect.x - rect.width;
        }
        // Keep the original highlight dimensions for fully visible cells;
        // subtract only the part outside the surface.
        rect.width += rect.x.min(0.0);
        rect.height += rect.y.min(0.0);
        rect.x = rect.x.max(0.0);
        rect.y = rect.y.max(0.0);
        rect.width = rect.width.min(canvas.size.0 - rect.x).max(0.0);
        rect.height = rect.height.min(canvas.size.1 - rect.y).max(0.0);
    }
    for (_, rect) in &mut canvas.page_hits {
        rect.x += offset.0;
        rect.y += offset.1;
        if vertical && !style.vertical_text_left_to_right {
            rect.x = canvas.size.0 - rect.x - rect.width;
        }
    }
    // Unlike candidate clipping, never keep a partially hidden page button
    // active: users must be able to see the complete glyph they click.
    canvas.page_hits.retain(|(_, r)| {
        r.width > 0.0
            && r.height > 0.0
            && r.x >= 0.0
            && r.y >= 0.0
            && r.x + r.width <= canvas.size.0
            && r.y + r.height <= canvas.size.1
    });
    canvas
        .candidate_hits
        .retain(|(_, r)| r.width > 0.0 && r.height > 0.0);
    let extra = protect_ink(&mut canvas, (max_width, max_height), l.border_width);
    if canvas.fullscreen {
        // The fullscreen solver must see overflow beyond the centered work area.
        if extra.0 > 0.0 {
            natural.0 = natural.0.max(canvas.size.0 + extra.0);
        }
        if extra.1 > 0.0 {
            natural.1 = natural.1.max(canvas.size.1 + extra.1);
        }
    }
    let (inset_x, inset_y) = if canvas.fullscreen {
        let (x, y) = surface_insets(style);
        (x.min(canvas.size.0 / 2.0), y.min(canvas.size.1 / 2.0))
    } else {
        (0.0, 0.0)
    };
    let panel_rect = Rect {
        x: inset_x,
        y: inset_y,
        width: (canvas.size.0 - 2.0 * inset_x).max(0.0),
        height: (canvas.size.1 - 2.0 * inset_y).max(0.0),
    };
    canvas.insert_scene(
        0,
        fill_node(panel_rect, l.corner_radius, colors.background),
        None,
    );
    if l.shadow_radius > 0.0 && !colors.shadow.is_transparent() {
        canvas.insert_scene(
            0,
            shadow_node(
                panel_rect,
                l.corner_radius,
                l.shadow_radius,
                (l.shadow_offset_x, l.shadow_offset_y),
                colors.shadow,
            ),
            None,
        );
    }
    if l.border_width > 0.0 && !colors.border.is_transparent() {
        canvas.push_scene(
            stroke_node(
                panel_rect,
                (l.corner_radius - l.border_width / 2.0).max(0.0),
                l.border_width,
                colors.border,
            ),
            None,
        );
    }
    Ok((canvas, natural))
}

/// Only ink outside the panel needs more space. Do not let text that is
/// already clipped by a configured limit expand the panel or become clickable.
fn protect_ink(canvas: &mut LayoutCanvas, limit: (f32, f32), border: f32) -> (f32, f32) {
    let mut spill = Insets::default();
    let (width, height) = canvas.size;
    for (index, node) in canvas.nodes.iter().enumerate() {
        let SceneNode::Text { rect, .. } = node else {
            continue;
        };
        let (x, y) = (rect.x, rect.y);
        let (w, h) = (rect.width, rect.height);
        let ink = canvas.ink[index];
        if x >= border {
            spill.left = spill.left.max(ink.left - (x - border));
        }
        if y >= border {
            spill.top = spill.top.max(ink.top - (y - border));
        }
        if x + w <= width {
            spill.right = spill
                .right
                .max(ink.right - (width - border - (x + w)).max(0.0));
        }
        if y + h <= height {
            spill.bottom = spill
                .bottom
                .max(ink.bottom - (height - border - (y + h)).max(0.0));
        }
    }
    let extra = (
        spill.left.ceil() + spill.right.ceil(),
        spill.top.ceil() + spill.bottom.ceil(),
    );
    if !canvas.fullscreen {
        let dx = extra.0.min((limit.0 - width).max(0.0));
        let dy = extra.1.min((limit.1 - height).max(0.0));
        canvas.size = (width + dx, height + dy);
        let offset = (spill.left.ceil().min(dx), spill.top.ceil().min(dy));
        if offset != (0.0, 0.0) {
            for node in &mut canvas.nodes {
                transform_node(node, offset, false, width);
            }
            for (_, rect) in &mut canvas.candidate_hits {
                rect.x += offset.0;
                rect.y += offset.1;
            }
            for (_, rect) in &mut canvas.page_hits {
                rect.x += offset.0;
                rect.y += offset.1;
            }
        }
    }
    extra
}

fn transform_node(node: &mut SceneNode, offset: (f32, f32), reverse: bool, width: f32) {
    match node {
        SceneNode::RoundedCorners { corners, child } => {
            if reverse {
                corners.swap(0, 1);
                corners.swap(2, 3);
            }
            transform_node(child, offset, reverse, width);
        }
        SceneNode::FillRect { rect, .. }
        | SceneNode::StrokeRect { rect, .. }
        | SceneNode::Shadow { rect, .. }
        | SceneNode::Text { rect, .. }
        | SceneNode::Image { rect, .. } => {
            rect.x += offset.0;
            rect.y += offset.1;
            if reverse {
                rect.x = width - rect.x - rect.width;
            }
        }
        SceneNode::StrokeLine { start, end, .. } => {
            start.0 += offset.0;
            start.1 += offset.1;
            end.0 += offset.0;
            end.1 += offset.1;
            if reverse {
                start.0 = width - start.0;
                end.0 = width - end.0;
            }
        }
        SceneNode::Clip { rect, children } => {
            rect.x += offset.0;
            rect.y += offset.1;
            if reverse {
                rect.x = width - rect.x - rect.width;
            }
            for child in children {
                transform_node(child, offset, reverse, width);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InlinePartKind {
    Plain,
    Before,
    Highlighted,
    After,
}

impl InlinePartKind {
    fn has_gap_after(self) -> bool {
        matches!(self, Self::Before | Self::Highlighted)
    }
}

struct InlinePartSpec<'a> {
    kind: InlinePartKind,
    value: &'a str,
    start: usize,
    end: usize,
}

/// Malformed protocol offsets must never split UTF-8 or panic. Ignore invalid
/// selections/cursors rather than silently selecting a different character.
fn inline_parts(text: &Text) -> (Vec<InlinePartSpec<'_>>, Option<usize>) {
    let value = text.value.as_str();
    if value.is_empty() {
        return (Vec::new(), None);
    }
    let valid = |offset: usize| value.get(..offset).map(|_| offset);
    let highlight = text.highlight.and_then(|(start, end)| {
        (start < end && valid(start).is_some() && valid(end).is_some()).then_some((start, end))
    });
    let cursor = text.cursor.and_then(valid);
    let mut parts = Vec::with_capacity(3);
    match highlight {
        Some((start, end)) => {
            if start > 0 {
                parts.push(InlinePartSpec {
                    kind: InlinePartKind::Before,
                    value: &value[..start],
                    start: 0,
                    end: start,
                });
            }
            parts.push(InlinePartSpec {
                kind: InlinePartKind::Highlighted,
                value: &value[start..end],
                start,
                end,
            });
            if end < value.len() {
                parts.push(InlinePartSpec {
                    kind: InlinePartKind::After,
                    value: &value[end..],
                    start: end,
                    end: value.len(),
                });
            }
        }
        None => parts.push(InlinePartSpec {
            kind: InlinePartKind::Plain,
            value,
            start: 0,
            end: value.len(),
        }),
    }
    (parts, cursor)
}

fn cursor_part(parts: &[InlinePartSpec<'_>], cursor: usize) -> Option<(usize, u32)> {
    parts.iter().enumerate().find_map(|(index, part)| {
        if part.start <= cursor && cursor <= part.end {
            let local = &part.value[..cursor - part.start];
            Some((index, local.encode_utf16().count() as u32))
        } else {
            None
        }
    })
}

#[cfg(test)]
pub(super) fn test_measure(
    text: &str,
    _: &[FontFace],
    size: f32,
    flow: TextFlow,
) -> Result<TextMetrics, std::convert::Infallible> {
    let advance = text
        .chars()
        .map(|c| if c.is_ascii() { 0.6 } else { 1.0 })
        .sum::<f32>()
        * size;
    let line_count = 1 + text.matches('\n').count() as u32;
    let (height, baseline) = flow.uniform(size, line_count).unwrap_or((size * 1.4, size));
    let cross = height * line_count as f32;
    Ok(TextMetrics {
        extent: if flow.vertical {
            (cross, advance)
        } else {
            (advance, cross)
        },
        baseline,
        line_count,
        ..Default::default()
    })
}

#[cfg(test)]
mod scene_tests {
    use super::*;
    use crate::protocol::model::{Candidate, InputContext, InputStatus, Text};

    fn compatibility_input() -> InputContext {
        InputContext {
            preedit: Text {
                value: "abc".into(),
                highlight: Some((0, 3)),
                ..Default::default()
            },
            candidates: (0..3)
                .map(|i| Candidate {
                    label: format!("{i}"),
                    text: "candidate".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn short_mark_depends_on_highlight_radius_not_panel_radius() {
        let input = compatibility_input();
        let mut style = CompositionStyle::default();
        style.colors.highlighted_mark = super::super::Color(1, 2, 3, 255);
        style.layout_settings.hilited_corner_radius = 2.0;
        let mark = |style: &CompositionStyle| {
            compose_scene_output(&input, &InputStatus::default(), style, test_measure)
                .unwrap()
                .scene
                .nodes
                .into_iter()
                .find_map(|node| match node {
                    SceneNode::FillRect { rect, color, .. }
                        if color == scene_color(style.colors.highlighted_mark) =>
                    {
                        Some(rect.height)
                    }
                    _ => None,
                })
                .unwrap()
        };
        style.layout_settings.corner_radius = 2.0;
        let expected = mark(&style);
        style.layout_settings.corner_radius = 80.0;
        assert!(expected > 0.0);
        assert_eq!(mark(&style), expected);
    }

    #[test]
    fn edge_highlights_share_masks_for_fill_border_shadow_and_reverse() {
        let mut style = CompositionStyle::default();
        let l = &mut style.layout_settings;
        l.margin_x = 0.0;
        l.margin_y = 0.0;
        l.border_width = 2.0;
        l.shadow_radius = 3.0;
        l.corner_radius = 12.0;
        l.hilited_corner_radius = 4.0;
        style.colors.highlighted_shadow = super::super::Color(1, 2, 3, 128);
        style.colors.highlighted_border = super::super::Color(4, 5, 6, 255);
        let mut input = compatibility_input();
        input.highlighted = 2;
        for reversed in [false, true] {
            style.reversed = reversed;
            let output =
                compose_scene_output(&input, &InputStatus::default(), &style, test_measure)
                    .unwrap();
            let expected = if reversed {
                [true, true, false, false]
            } else {
                [false, false, true, true]
            };
            for (color, expected_radius) in [
                (style.colors.highlight, 11.0),
                (style.colors.highlighted_border, 10.0),
                (style.colors.highlighted_shadow, 12.0),
            ] {
                assert!(
                    output.scene.nodes.iter().any(|node| match node {
                        SceneNode::RoundedCorners { corners, child } if *corners == expected =>
                            match child.as_ref() {
                                SceneNode::FillRect {
                                    color: c,
                                    corner_radius,
                                    ..
                                }
                                | SceneNode::StrokeRect {
                                    color: c,
                                    corner_radius,
                                    ..
                                }
                                | SceneNode::Shadow {
                                    color: c,
                                    corner_radius,
                                    ..
                                } => *c == scene_color(color) && *corner_radius == expected_radius,
                                _ => false,
                            },
                        _ => false,
                    }),
                    "missing {color:?} with corners {expected:?}"
                );
            }
            let x = surface_insets(&style).0;
            assert_eq!(output.candidate_hits[0].1.x, x);
        }
    }

    #[test]
    fn shadow_offsets_and_transparent_capture_follow_legacy_geometry() {
        let input = compatibility_input();
        let mut style = CompositionStyle::default();
        style.layout_settings.margin_x = 20.0;
        style.layout_settings.margin_y = 20.0;
        style.layout_settings.shadow_radius = 4.0;
        style.layout_settings.border_width = 1.0;
        style.colors.shadow = super::super::Color::TRANSPARENT;
        assert_eq!(surface_insets(&style), (10.0, 10.0));
        let output =
            compose_scene_output(&input, &InputStatus::default(), &style, test_measure).unwrap();
        assert_eq!(
            (output.capture_bounds.x, output.capture_bounds.y),
            (10.0, 10.0)
        );
        assert_eq!(output.capture_bounds.width, output.size().0 - 20.0);
        style.layout_settings.shadow_offset_x = -3.0;
        style.layout_settings.shadow_offset_y = 1.0;
        assert_eq!(surface_insets(&style), (11.0, 9.0));
        style.colors.shadow = super::super::Color(0, 0, 0, 100);
        let output =
            compose_scene_output(&input, &InputStatus::default(), &style, test_measure).unwrap();
        assert_eq!(
            output.capture_bounds,
            Rect {
                width: output.size().0,
                height: output.size().1,
                ..Default::default()
            }
        );
    }

    #[test]
    fn fullscreen_keeps_legacy_shadow_insets_inside_the_work_area() {
        let mut style = CompositionStyle::default();
        style.layout = CompositionLayout::VerticalFullscreen;
        style.work_area_size = (640.0, 480.0);
        style.layout_settings.shadow_radius = 4.0;
        style.layout_settings.border_width = 1.0;
        style.colors.shadow = super::super::Color::TRANSPARENT;
        style.layout_settings.margin_x = 20.0;
        style.layout_settings.margin_y = 20.0;
        let output = compose_scene_output(
            &compatibility_input(),
            &InputStatus::default(),
            &style,
            test_measure,
        )
        .unwrap();
        assert_eq!(output.size(), (640.0, 480.0));
        let panel = Rect {
            x: 10.0,
            y: 10.0,
            width: 620.0,
            height: 460.0,
        };
        assert!(
            matches!(output.scene.nodes.first(), Some(SceneNode::FillRect { rect, .. }) if *rect == panel)
        );
        assert_eq!(output.capture_bounds, panel);
    }

    #[test]
    fn configured_candidate_spacing_is_not_padded_twice() {
        let mut style = CompositionStyle::default();
        style.candidate_spacing = 12.0;
        style.layout_settings.hilite_padding_y = 3.0;
        let output = compose_scene_output(
            &compatibility_input(),
            &InputStatus::default(),
            &style,
            test_measure,
        )
        .unwrap();
        let first = output.candidate_hits[0].1;
        let second = output.candidate_hits[1].1;
        assert!((second.y - first.y - first.height - 6.0).abs() < 0.001);
    }

    #[test]
    fn role_rectangles_obey_alignment_with_automatic_and_explicit_line_metrics() {
        let input = InputContext {
            candidates: vec![Candidate {
                label: "L".into(),
                text: "BODY".into(),
                comment: "COMMENT".into(),
            }],
            ..Default::default()
        };
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
        ] {
            for explicit in [false, true] {
                for ltr in [false, true] {
                    for alignment in [Alignment::Top, Alignment::Center, Alignment::Bottom] {
                        let mut style = CompositionStyle::default();
                        style.layout = layout;
                        style.font_size = 30.0;
                        style.label_font_size = 10.0;
                        style.comment_font_size = 18.0;
                        style.vertical_text_left_to_right = ltr;
                        style.layout_settings.align_type = alignment;
                        if explicit {
                            style.layout_settings.linespacing = 125;
                            style.layout_settings.baseline = 96;
                        }
                        let output = compose_scene_output(
                            &input,
                            &InputStatus::default(),
                            &style,
                            test_measure,
                        )
                        .unwrap();
                        let rects: Vec<_> = output
                            .scene
                            .nodes
                            .iter()
                            .filter_map(|node| {
                                if let SceneNode::Text { rect, text, .. } = node {
                                    if matches!(text.as_str(), "L." | "BODY" | "COMMENT") {
                                        return Some(*rect);
                                    }
                                }
                                None
                            })
                            .collect();
                        assert_eq!(rects.len(), 3);
                        let edge = |r: &Rect| {
                            let vertical = layout.is_vertical_text();
                            let (start, length) = if vertical {
                                (r.x, r.width)
                            } else {
                                (r.y, r.height)
                            };
                            match alignment {
                                Alignment::Center => start + length / 2.0,
                                Alignment::Top if vertical && !ltr => start + length,
                                Alignment::Bottom if !vertical || ltr => start + length,
                                _ => start,
                            }
                        };
                        for rect in &rects[1..] {
                            assert!(
                                (edge(rect) - edge(&rects[0])).abs() < 0.01,
                                "{layout:?}, explicit={explicit}, ltr={ltr}, {alignment:?}: {rects:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn scene_layout_emits_text_hits_and_presentation_without_legacy_commands() {
        let input = InputContext {
            candidates: vec![Candidate {
                label: "1".into(),
                text: "候选".into(),
                comment: "comment".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let output = compose_scene_output(
            &input,
            &InputStatus::default(),
            &CompositionStyle::default(),
            |text, faces, size, flow| test_measure(text, faces, size, flow),
        )
        .unwrap();

        assert!(!output.scene.nodes.is_empty());
        assert!(
            output
                .scene
                .hit_regions
                .iter()
                .any(|hit| hit.id == "candidate:0")
        );
        assert_eq!(output.presentation.size, output.size());
        assert!(
            output
                .scene
                .nodes
                .iter()
                .any(|node| matches!(node, SceneNode::Text { .. }))
        );
    }

    #[test]
    fn scene_layout_preserves_vertical_flow_and_caret() {
        let input = InputContext {
            preedit: Text {
                value: "天地".into(),
                cursor: Some("天地".len()),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut style = CompositionStyle::default();
        style.layout = CompositionLayout::VerticalText;
        let output = compose_scene_output(
            &input,
            &InputStatus::default(),
            &style,
            |text, faces, size, flow| test_measure(text, faces, size, flow),
        )
        .unwrap();

        assert!(output.scene.nodes.iter().any(|node| matches!(
            node,
            SceneNode::Text {
                flow: TextFlowSpec { vertical: true, .. },
                caret: Some(_),
                ..
            }
        )));
    }
}
