use super::settings::{Alignment, AsciiTipMode, FontFace};
use super::{
    CompositionStyle, DrawCommand, Frame, Insets, LineSpacing, StatusIcon, TextFlow, TextMetrics,
    TextWrap,
};
use crate::protocol::model::{AuxiliaryKind, InputContext, InputStatus, Rect, Text};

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

type Measure<'a, L, E> =
    dyn FnMut(&str, &[FontFace], f32, TextFlow) -> Result<TextMetrics<L>, E> + 'a;

struct TextRun<L> {
    value: String,
    faces: Vec<FontFace>,
    size: f32,
    metrics: TextMetrics<L>,
    flow: TextFlow,
    color: super::Color,
}

impl<L> TextRun<L> {
    fn command(self, origin: (f32, f32), caret: Option<(u32, super::Color)>) -> DrawCommand<L> {
        DrawCommand::Text {
            origin,
            value: self.value,
            size: self.size,
            faces: self.faces,
            metrics: self.metrics,
            flow: self.flow,
            color: self.color,
            caret,
        }
    }

    fn advance(&self) -> f32 {
        if self.flow.vertical {
            self.metrics.extent.1
        } else {
            self.metrics.extent.0
        }
    }

    fn column_offset(&self, width: f32, align: Alignment) -> f32 {
        let align = if self.flow.spacing == LineSpacing::Automatic {
            Alignment::Center
        } else {
            align
        };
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

// Share the available line length across at most three segments. Short runs
// (usually the label or comment) keep their natural size. Re-measure only
// overflowing runs, preserving the same constraints for rendering.
fn wrap_runs<L, E>(
    runs: &mut [TextRun<L>],
    mut available: f32,
    wrapping: fn(f32) -> TextWrap,
    measure: &mut Measure<'_, L, E>,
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

struct CandidateCell<L> {
    runs: Vec<TextRun<L>>,
    baseline: Option<f32>,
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

/// Both horizontal writing modes share the same baseline calculation.
/// A missing packing limit puts each candidate on its own row.
fn text_rows<L>(
    cells: &mut [CandidateCell<L>],
    (left, mut y): (f32, f32),
    limit: Option<f32>,
    style: &CompositionStyle,
    automatic: bool,
    mut previous_bottom: f32,
) {
    let l = &style.layout_settings;
    let mut base: f32 = 0.0;
    let mut below: f32 = 0.0;
    if automatic {
        for size in candidate_sizes(style) {
            let (height, baseline) = LineSpacing::automatic_box(size, false);
            base = base.max(baseline);
            below = below.max(height - baseline);
        }
    }
    let mut first = 0;
    while first < cells.len() {
        let mut x = left;
        let mut end = first;
        let (mut ascent, mut descent) = (base, below);
        let mut minimum_height: f32 = 0.0;
        for cell in &mut cells[first..] {
            if end != first && limit.is_none_or(|right| x + cell.bounds.width > right) {
                break;
            }
            cell.bounds.x = x;
            minimum_height = minimum_height.max(cell.bounds.height);
            x += cell.bounds.width + 2.0 * l.hilite_padding_x + style.candidate_spacing;
            if automatic {
                for run in &cell.runs {
                    let m = &run.metrics;
                    ascent = ascent.max(m.baseline);
                    descent = descent.max(m.extent.1 - m.baseline);
                }
            } else {
                descent = descent.max(cell.bounds.height);
            }
            end += 1;
        }
        let height = (ascent + descent).max(minimum_height);
        // Reserve either row's potential highlight, regardless of selection.
        let (mut above_ink, mut below_ink) = (l.hilite_padding_y, l.hilite_padding_y);
        for run in cells[first..end].iter().flat_map(|cell| &cell.runs) {
            let m = &run.metrics;
            let offset = if automatic {
                ascent - m.baseline
            } else {
                l.align_type.offset(height, m.extent.1)
            };
            above_ink = above_ink.max(m.overhang.top - offset);
            below_ink = below_ink.max(offset + m.extent.1 + m.overhang.bottom - height);
        }
        // Use existing inter-row whitespace before introducing extra separation.
        y = y.max(previous_bottom + above_ink);
        for cell in &mut cells[first..end] {
            cell.bounds.y = y;
            cell.bounds.height = height;
            cell.baseline = automatic.then_some(ascent);
        }
        previous_bottom = y + height + below_ink;
        y += height + 2.0 * l.hilite_padding_y + style.candidate_spacing;
        first = end;
    }
}

/// Reserve a stable single-column width, growing it for natural multi-column
/// runs. Wrapped columns pack whole candidates and extend their last hits.
fn text_columns<L>(
    cells: &mut [CandidateCell<L>],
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
        x += width + spacing + if wrap { 0.0 } else { 2.0 * l.hilite_padding_x };
        first = end;
    }
    if wrap {
        for column in cells.chunk_by_mut(|a, b| a.bounds.x == b.bounds.x) {
            let last = &mut column.last_mut().unwrap().bounds;
            last.height = bottom - last.y;
        }
    }
}

/// FullScreenLayout::AdjustFontPoint uses equal point increments for all
/// roles. Compare against the unclipped content, never the fullscreen surface.
pub(super) fn compose_measured<L, E>(
    context: &InputContext,
    status: &InputStatus,
    style: &CompositionStyle,
    measure: impl FnMut(&str, &[FontFace], f32, TextFlow) -> Result<TextMetrics<L>, E>,
) -> Result<Frame<L>, E> {
    let mut frame = compose_content(context, status, style, measure)?;
    // Paint every candidate shadow beneath every candidate/text run, including
    // adjacent rows. Keep the panel's own shadow behind its background.
    let has_panel_shadow = matches!(frame.commands.first(), Some(DrawCommand::Shadow { .. }));
    let mut commands = std::mem::take(&mut frame.commands).into_iter();
    if has_panel_shadow {
        frame.commands.push(commands.next().unwrap());
    }
    if let Some(background) = commands.next() {
        frame.commands.push(background);
    }
    let mut foreground = Vec::new();
    for command in commands {
        if matches!(command, DrawCommand::Shadow { .. }) {
            frame.commands.push(command);
        } else {
            foreground.push(command);
        }
    }
    frame.commands.extend(foreground);
    // Only the final frame reserves transparent surface space. Font probes
    // measure content, never shadow pixels, and hits do not include the halo.
    let mut pad = Insets::default();
    if !frame.fullscreen {
        for command in &frame.commands {
            if let DrawCommand::Shadow {
                rect, blur, offset, ..
            } = command
            {
                let spread = (3.0 * blur).ceil();
                pad.left = pad.left.max(spread - rect.x - offset.0);
                pad.top = pad.top.max(spread - rect.y - offset.1);
                pad.right = pad
                    .right
                    .max(rect.x + rect.width + offset.0 + spread - frame.size.0);
                pad.bottom = pad
                    .bottom
                    .max(rect.y + rect.height + offset.1 + spread - frame.size.1);
            }
        }
        let horizontal = (style.work_area_size.0 - frame.size.0).max(0.0);
        let vertical = (style.work_area_size.1 - frame.size.1).max(0.0);
        let sx = (horizontal / (pad.left + pad.right).max(1.0)).min(1.0);
        let sy = (vertical / (pad.top + pad.bottom).max(1.0)).min(1.0);
        pad.left *= sx;
        pad.right *= sx;
        pad.top *= sy;
        pad.bottom *= sy;
        for command in &mut frame.commands {
            transform(command, (pad.left, pad.top), false, 0.0);
        }
        for (_, rect) in &mut frame.candidate_hits {
            rect.x += pad.left;
            rect.y += pad.top;
        }
        for (_, rect) in &mut frame.page_hits {
            rect.x += pad.left;
            rect.y += pad.top;
        }
        frame.size.0 += pad.left + pad.right;
        frame.size.1 += pad.top + pad.bottom;
    }
    Ok(frame)
}

fn compose_content<L, E>(
    context: &InputContext,
    status: &InputStatus,
    style: &CompositionStyle,
    mut measure: impl FnMut(&str, &[FontFace], f32, TextFlow) -> Result<TextMetrics<L>, E>,
) -> Result<Frame<L>, E> {
    if icon_only(context, style) {
        return Ok(Frame {
            antialias_mode: style.antialias_mode,
            corner_style: style.corner_style,
            size: (ICON_SIZE, ICON_SIZE),
            commands: vec![DrawCommand::StatusIcon {
                icon: status_icon(context, status),
                rect: Rect {
                    width: ICON_SIZE,
                    height: ICON_SIZE,
                    ..Default::default()
                },
            }],
            ..Frame::default()
        });
    }
    if !style.layout.is_fullscreen() || context.is_empty() {
        return compose_pass(context, status, style, &mut measure).map(|(frame, _)| frame);
    }
    let mut trial = style.clone();
    let (width, height) = style.work_area_size;
    let mut step = 32_i32;
    let largest = candidate_sizes(style).into_iter().fold(0.0, f32::max);
    let min_delta = 1 - (largest * 72.0 / 96.0).ceil() as i32;
    let mut delta = 0;
    let mut best = None;
    // Bound work for empty glyphs, pathological margins and huge work areas.
    let mut remaining = 32;
    loop {
        remaining -= 1;
        let (frame, (w, h)) = compose_pass(context, status, &trial, &mut measure)?;
        let fits = w <= width && h <= height;
        if fits && (w > width * 31.0 / 32.0 || h > height * 31.0 / 32.0) {
            return Ok(frame);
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
            return Ok(if fits { frame } else { best.unwrap_or(frame) });
        }
        if fits {
            best = Some(frame);
        }
        (
            trial.font_size,
            trial.label_font_size,
            trial.comment_font_size,
        ) = after;
    }
}

fn compose_pass<L, E>(
    context: &InputContext,
    status: &InputStatus,
    style: &CompositionStyle,
    measure: &mut Measure<'_, L, E>,
) -> Result<(Frame<L>, (f32, f32)), E> {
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
    let wrap = vertical && style.vertical_text_with_wrap;
    let horizontal = matches!(
        style.layout,
        CompositionLayout::Horizontal | CompositionLayout::HorizontalFullscreen
    );
    let explicit = l.linespacing != 0 && l.baseline != 0;
    let make_run =
        |value: String, faces: &[FontFace], size, color, measure: &mut Measure<'_, L, E>| {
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
    let px = l.border_width
        + if has_candidates && !wrap {
            l.margin_x.abs() + l.hilite_padding_x
        } else {
            l.margin_x.abs().max(l.hilite_padding_x)
        };
    let py = l.border_width
        + if has_candidates && !wrap {
            l.margin_y.abs() + l.hilite_padding_y
        } else {
            l.margin_y.abs().max(l.hilite_padding_y)
        };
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
    let mut frame = Frame {
        antialias_mode: style.antialias_mode,
        corner_style: style.corner_style,
        fullscreen: style.layout.is_fullscreen(),
        ..Frame::default()
    };
    let (mut x, mut y) = (px, py);
    let (mut right, mut bottom) = (px, py);
    let mut previous_end = f32::NEG_INFINITY;
    let mut reverse_groups = Vec::new();
    for text in [&context.preedit, &context.auxiliary] {
        if text.value.is_empty() {
            continue;
        }
        let command_start = frame.commands.len();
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
                frame.commands.push(DrawCommand::Shadow {
                    rect: Rect {
                        x: origin.0 - l.hilite_padding_x,
                        y: origin.1 - l.hilite_padding_y,
                        width: rect.width + 2.0 * l.hilite_padding_x,
                        height: rect.height + 2.0 * l.hilite_padding_y,
                    },
                    radius: l.hilited_corner_radius,
                    blur: l.shadow_radius,
                    offset: (l.shadow_offset_x, l.shadow_offset_y),
                    color: colors.selected_shadow,
                });
            }
            if parts[index].kind == InlinePartKind::Highlighted
                && !colors.selected_text_background.is_transparent()
            {
                frame.commands.push(DrawCommand::FillRoundedRect {
                    rect: Rect {
                        x: origin.0 - l.hilite_padding_x,
                        y: origin.1 - l.hilite_padding_y,
                        width: rect.width + 2.0 * l.hilite_padding_x,
                        height: rect.height + 2.0 * l.hilite_padding_y,
                    },
                    radius: l.hilited_corner_radius,
                    color: colors.selected_text_background,
                });
            }
            let caret = cursor
                .filter(|(part, _)| *part == index)
                .map(|(_, position)| (position, colors.text));
            frame.commands.push(run.command(origin, caret));
        }
        right = right.max(x + width);
        bottom = bottom.max(y + height);
        reverse_groups.push((command_start..frame.commands.len(), y, height, None));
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
            baseline: None,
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
    let mut rtl_commands = Vec::new();
    for (index, cell) in cells.into_iter().enumerate() {
        let command_start = frame.commands.len();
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
        frame.candidate_hits.push((index, rect));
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
            row_decorations.push(frame.commands.len());
            frame.commands.push(DrawCommand::Shadow {
                rect,
                radius: l.hilited_corner_radius,
                blur: l.shadow_radius,
                offset: (l.shadow_offset_x, l.shadow_offset_y),
                color: shadow,
            });
        }
        // Weasel draws the half-alpha hover decoration beneath the normal
        // candidate fill/border. Text and the engine's highlighted mark stay put.
        if hovered {
            let color = half(colors.highlight);
            if !color.is_transparent() {
                row_decorations.push(frame.commands.len());
                frame.commands.push(DrawCommand::FillRoundedRect {
                    rect,
                    radius: l.hilited_corner_radius,
                    color,
                });
            }
        }
        if !fill.is_transparent() {
            row_decorations.push(frame.commands.len());
            frame.commands.push(DrawCommand::FillRoundedRect {
                rect,
                radius: l.hilited_corner_radius,
                color: fill,
            });
        }
        if l.border_width > 0.0 && !border.is_transparent() {
            row_decorations.push(frame.commands.len());
            frame.commands.push(DrawCommand::StrokeRoundedRect {
                rect,
                radius: (l.hilited_corner_radius - l.border_width / 2.0).max(0.0),
                width: l.border_width,
                color: border,
            });
        }
        if index == context.highlighted
            && let Some(run) = mark.take()
        {
            if bar {
                let width = (rect.width - 2.0 * l.hilite_padding_x)
                    .min(rect.width - 2.0 * l.corner_radius)
                    .min(rect.width * 0.618)
                    .max(0.0);
                let height = (rect.height - 2.0 * l.hilite_padding_y)
                    .min(rect.height - 2.0 * l.corner_radius)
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
                frame.commands.push(DrawCommand::FillRoundedRect {
                    rect: mark_rect,
                    radius: if vertical {
                        mark_rect.height
                    } else {
                        mark_rect.width
                    } / 2.0,
                    color: colors.highlighted_mark,
                });
            } else {
                let origin = if vertical {
                    (x + (text_width - mark_width) / 2.0, y)
                } else {
                    (x, y + (text_height - mark_height) / 2.0)
                };
                frame.commands.push(run.command(origin, None));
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
            } else if let Some(baseline) = cell.baseline {
                (tx, ty + (baseline - run.metrics.baseline))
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
                    rtl_commands.push((frame.commands.len(), x + text_width));
                }
                frame.commands.push(run.command(origin, None));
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
            command_start..frame.commands.len(),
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
    frame.size = if style.layout.is_fullscreen() {
        style.work_area_size
    } else {
        (natural.0.min(max_width), natural.1.min(max_height))
    };
    if style.width > 0.0 && !style.layout.is_fullscreen() {
        frame.size.0 = style.width;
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
                frame.page_hits.push((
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
            frame.commands.push(run.command(origin, None));
            header_extras.push(frame.commands.len() - 1);
        }
    }
    if let Some(mut rect) = icon_rect {
        if vertical {
            rect.y = rect.y.max(natural.1 - py - ICON_SIZE);
        } else {
            rect.x = rect.x.max(natural.0 - px - ICON_SIZE);
        }
        frame.commands.push(DrawCommand::StatusIcon {
            icon: status_icon(context, status),
            rect,
        });
        header_extras.push(frame.commands.len() - 1);
    }
    let offset = if style.layout.is_fullscreen() {
        (
            ((frame.size.0 - natural.0) / 2.0).max(0.0),
            ((frame.size.1 - natural.1) / 2.0).max(0.0),
        )
    } else {
        (0.0, 0.0)
    };
    if row_layout {
        let right_edge = (natural.0.min(frame.size.0) - l.margin_x.abs() - l.border_width).max(0.0);
        for (index, previous_right) in rtl_commands {
            transform(
                &mut frame.commands[index],
                (right_edge - l.hilite_padding_x - previous_right, 0.0),
                false,
                0.0,
            );
        }
        for (_, rect) in &mut frame.candidate_hits {
            rect.width = (right_edge - rect.x).max(0.0);
        }
        // Expand candidate fills and strokes to the hit width, excluding preedit/AUX.
        for &index in &row_decorations {
            let (DrawCommand::FillRoundedRect { rect, .. }
            | DrawCommand::StrokeRoundedRect { rect, .. }
            | DrawCommand::Shadow { rect, .. }) = &mut frame.commands[index]
            else {
                unreachable!()
            };
            rect.width = (right_edge - rect.x).max(0.0);
        }
    }
    // Keep candidate strokes inside the same padded cell as the fill/hit box,
    // matching _HighlightRect's half-border inset (also after full-row expansion).
    for index in row_decorations {
        if let DrawCommand::StrokeRoundedRect { rect, width, .. } = &mut frame.commands[index] {
            let inset = *width / 2.0;
            rect.x += inset;
            rect.y += inset;
            rect.width = (rect.width - *width).max(0.0);
            rect.height = (rect.height - *width).max(0.0);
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
            for command in &mut frame.commands[range] {
                transform(command, (0.0, dy), false, 0.0);
            }
            if let Some(index) = candidate {
                if let Some((_, rect)) = frame.candidate_hits.iter_mut().find(|(i, _)| *i == index)
                {
                    rect.y += dy;
                }
            }
        }
        for index in header_extras {
            transform(&mut frame.commands[index], (0.0, header_shift), false, 0.0);
        }
        for (_, rect) in &mut frame.page_hits {
            rect.y += header_shift;
        }
    }
    for command in &mut frame.commands {
        transform(
            command,
            offset,
            vertical && !style.vertical_text_left_to_right,
            frame.size.0,
        );
    }
    for (_, rect) in &mut frame.candidate_hits {
        rect.x += offset.0;
        rect.y += offset.1;
        if vertical && !style.vertical_text_left_to_right {
            rect.x = frame.size.0 - rect.x - rect.width;
        }
        // Keep the original highlight dimensions for fully visible cells;
        // subtract only the part outside the surface.
        rect.width += rect.x.min(0.0);
        rect.height += rect.y.min(0.0);
        rect.x = rect.x.max(0.0);
        rect.y = rect.y.max(0.0);
        rect.width = rect.width.min(frame.size.0 - rect.x).max(0.0);
        rect.height = rect.height.min(frame.size.1 - rect.y).max(0.0);
    }
    for (_, rect) in &mut frame.page_hits {
        rect.x += offset.0;
        rect.y += offset.1;
        if vertical && !style.vertical_text_left_to_right {
            rect.x = frame.size.0 - rect.x - rect.width;
        }
    }
    // Unlike candidate clipping, never keep a partially hidden page button
    // active: users must be able to see the complete glyph they click.
    frame.page_hits.retain(|(_, r)| {
        r.width > 0.0
            && r.height > 0.0
            && r.x >= 0.0
            && r.y >= 0.0
            && r.x + r.width <= frame.size.0
            && r.y + r.height <= frame.size.1
    });
    frame
        .candidate_hits
        .retain(|(_, r)| r.width > 0.0 && r.height > 0.0);
    let extra = protect_ink(&mut frame, (max_width, max_height), l.border_width);
    if frame.fullscreen {
        // The fullscreen solver must see overflow beyond the centered work area.
        if extra.0 > 0.0 {
            natural.0 = natural.0.max(frame.size.0 + extra.0);
        }
        if extra.1 > 0.0 {
            natural.1 = natural.1.max(frame.size.1 + extra.1);
        }
    }
    frame.commands.insert(
        0,
        DrawCommand::FillRoundedRect {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: frame.size.0,
                height: frame.size.1,
            },
            radius: l.corner_radius,
            color: colors.background,
        },
    );
    if l.shadow_radius > 0.0 && !colors.shadow.is_transparent() {
        frame.commands.insert(
            0,
            DrawCommand::Shadow {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: frame.size.0,
                    height: frame.size.1,
                },
                radius: l.corner_radius,
                blur: l.shadow_radius,
                offset: (l.shadow_offset_x, l.shadow_offset_y),
                color: colors.shadow,
            },
        );
    }
    if l.border_width > 0.0 && !colors.border.is_transparent() {
        let inset = l.border_width / 2.0;
        frame.commands.push(DrawCommand::StrokeRoundedRect {
            rect: Rect {
                x: inset,
                y: inset,
                width: (frame.size.0 - l.border_width).max(0.0),
                height: (frame.size.1 - l.border_width).max(0.0),
            },
            radius: l.corner_radius,
            width: l.border_width,
            color: colors.border,
        });
    }
    Ok((frame, natural))
}

/// Only ink outside the panel needs more space. Do not let text that is
/// already clipped by a configured limit expand the panel or become clickable.
fn protect_ink<L>(frame: &mut Frame<L>, limit: (f32, f32), border: f32) -> (f32, f32) {
    let mut spill = Insets::default();
    let (width, height) = frame.size;
    for cmd in &frame.commands {
        let DrawCommand::Text {
            origin: (x, y),
            metrics,
            ..
        } = cmd
        else {
            continue;
        };
        let (w, h) = metrics.extent;
        let ink = metrics.overhang;
        if *x >= border {
            spill.left = spill.left.max(ink.left - (x - border));
        }
        if *y >= border {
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
    if !frame.fullscreen {
        let dx = extra.0.min((limit.0 - width).max(0.0));
        let dy = extra.1.min((limit.1 - height).max(0.0));
        frame.size = (width + dx, height + dy);
        let offset = (spill.left.ceil().min(dx), spill.top.ceil().min(dy));
        if offset != (0.0, 0.0) {
            for cmd in &mut frame.commands {
                transform(cmd, offset, false, width);
            }
            for (_, rect) in &mut frame.candidate_hits {
                rect.x += offset.0;
                rect.y += offset.1;
            }
            for (_, rect) in &mut frame.page_hits {
                rect.x += offset.0;
                rect.y += offset.1;
            }
        }
    }
    extra
}

fn transform<L>(command: &mut DrawCommand<L>, offset: (f32, f32), reverse: bool, width: f32) {
    match command {
        DrawCommand::Text {
            origin, metrics, ..
        } => {
            origin.0 += offset.0;
            origin.1 += offset.1;
            if reverse {
                origin.0 = width - origin.0 - metrics.extent.0;
            }
        }
        DrawCommand::StatusIcon { rect, .. }
        | DrawCommand::FillRoundedRect { rect, .. }
        | DrawCommand::StrokeRoundedRect { rect, .. }
        | DrawCommand::Shadow { rect, .. } => {
            rect.x += offset.0;
            rect.y += offset.1;
            if reverse {
                rect.x = width - rect.x - rect.width;
            }
        }
        DrawCommand::Clear(_) => {}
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
mod tests {
    use super::*;
    use crate::protocol::model::{Candidate, Text};

    #[test]
    fn vertical_rtl_places_roles_without_mirroring_text_or_headers() {
        use super::super::Color;
        for fullscreen in [false, true] {
            for reversed in [false, true] {
                for hide_label in [false, true] {
                    let mut style = CompositionStyle {
                        layout: if fullscreen {
                            CompositionLayout::VerticalFullscreen
                        } else {
                            CompositionLayout::Vertical
                        },
                        reversed,
                        ..Default::default()
                    };
                    style.colors.highlighted_mark = Color(11, 22, 33, 255);
                    style.label_font_size = if hide_label { 0.0 } else { 12.0 };
                    let input = InputContext {
                        preedit: Text::new("code"),
                        candidates: vec![
                            Candidate {
                                label: "1".into(),
                                text: "body".into(),
                                comment: "comment".into(),
                            },
                            Candidate {
                                label: "2".into(),
                                text: "longer body".into(),
                                comment: "note".into(),
                            },
                            Candidate {
                                label: "3".into(),
                                text: "no comment".into(),
                                comment: String::new(),
                            },
                        ],
                        ..Default::default()
                    };
                    // Fullscreen chooses a different size if spacing changes;
                    // the role-only comparison uses equal gaps.
                    style.layout_settings.spacing = style.layout_settings.hilite_spacing;
                    let plain =
                        compose_measured(&input, &InputStatus::default(), &style, test_measure)
                            .unwrap();
                    style.vertical_right_to_left = true;
                    let rtl =
                        compose_measured(&input, &InputStatus::default(), &style, test_measure)
                            .unwrap();
                    assert_eq!(plain.size, rtl.size);
                    assert_eq!(plain.candidate_hits, rtl.candidate_hits);
                    let text = |frame: &Frame, needle: &str| {
                        frame
                            .commands
                            .iter()
                            .find_map(|c| match c {
                                DrawCommand::Text {
                                    value,
                                    origin,
                                    metrics,
                                    flow,
                                    ..
                                } if value == needle => Some((*origin, metrics.clone(), *flow)),
                                _ => None,
                            })
                            .unwrap()
                    };
                    assert_eq!(text(&plain, "code"), text(&rtl, "code"));
                    for (index, candidate) in input.candidates.iter().enumerate() {
                        let (body, metrics, flow) = text(&rtl, &candidate.text);
                        assert_eq!(metrics, text(&plain, &candidate.text).1);
                        assert_eq!(flow, text(&plain, &candidate.text).2);
                        let hit = rtl.candidate_hits[index].1;
                        assert!(body.0 >= hit.x && body.0 + metrics.extent.0 <= hit.x + hit.width);
                        if !candidate.comment.is_empty() {
                            let (comment, cm, _) = text(&rtl, &candidate.comment);
                            assert!(comment.0 + cm.extent.0 <= body.0);
                        }
                        if !hide_label {
                            let label = style.label_format.render(&candidate.label);
                            let (origin, _, _) = text(&rtl, &label);
                            assert!(body.0 + metrics.extent.0 <= origin.0);
                        }
                    }
                }
            }
        }
        for layout in [
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            let mut style = CompositionStyle {
                layout,
                ..Default::default()
            };
            let plain = compose(&style);
            style.vertical_right_to_left = true;
            assert_eq!(plain, compose(&style));
        }
    }

    #[test]
    fn reversed_rows_move_whole_text_blocks_decorations_and_page_hits() {
        use super::super::Color;
        let mut style = CompositionStyle::default();
        style.colors.previous_page = Color(1, 2, 3, 255);
        style.colors.next_page = Color(4, 5, 6, 255);
        style.colors.highlighted_mark = Color(7, 8, 9, 255);
        style.colors.highlighted_shadow = Color(10, 20, 30, 100);
        style.layout_settings.shadow_radius = 3.0;
        let input = InputContext {
            preedit: Text::new("code"),
            auxiliary: Text::new("aux"),
            candidates: ["short", "two\nlines", "last"]
                .into_iter()
                .map(|s| Candidate {
                    text: s.into(),
                    label: "1".into(),
                    comment: "注".into(),
                })
                .collect(),
            page: 1,
            ..Default::default()
        };
        let status = InputStatus {
            ascii_mode: true,
            ..Default::default()
        };
        let plain = compose_measured(&input, &status, &style, test_measure).unwrap();
        style.reversed = true;
        let reverse = compose_measured(&input, &status, &style, test_measure).unwrap();
        assert_eq!(plain.size, reverse.size);
        assert!(reverse.candidate_hits[0].1.y > reverse.candidate_hits[1].1.y);
        assert!(reverse.candidate_hits[1].1.y > reverse.candidate_hits[2].1.y);
        for ((i, a), (j, b)) in plain.candidate_hits.iter().zip(&reverse.candidate_hits) {
            assert_eq!(i, j);
            assert_eq!((a.x, a.width, a.height), (b.x, b.width, b.height));
        }
        for (down, rect) in &reverse.page_hits {
            let glyph = if *down { ">" } else { "<" };
            assert!(reverse.commands.iter().any(|c| matches!(c, DrawCommand::Text {value, origin, metrics, ..}
                if value == glyph && origin.0 == rect.x && origin.1 == rect.y && metrics.extent == (rect.width, rect.height))));
            assert!(rect.y > reverse.candidate_hits[0].1.y);
        }
        for value in ["short", "two\nlines", "last"] {
            let extract = |frame: &Frame| {
                frame
                    .commands
                    .iter()
                    .find_map(|c| match c {
                        DrawCommand::Text {
                            value: v,
                            metrics,
                            flow,
                            ..
                        } if v == value => Some((metrics.clone(), *flow)),
                        _ => None,
                    })
                    .unwrap()
            };
            assert_eq!(extract(&plain), extract(&reverse));
        }
    }

    #[test]
    fn semi_hover_preserves_text_mark_and_geometry_with_half_alpha_decoration() {
        use super::super::Color;
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for ltr in [false, true] {
                let mut style = CompositionStyle {
                    layout,
                    vertical_text_left_to_right: ltr,
                    ..Default::default()
                };
                style.colors.highlight = Color(10, 30, 50, 201);
                style.colors.highlighted_shadow = Color(20, 40, 60, 101);
                style.colors.candidate_background = Color(80, 90, 100, 90);
                style.colors.highlighted_mark = Color(1, 2, 3, 255);
                style.layout_settings.shadow_radius = 3.0;
                let input = InputContext {
                    candidates: vec![
                        Candidate {
                            label: "1".into(),
                            text: "候选".into(),
                            comment: "注".into()
                        };
                        3
                    ],
                    ..Default::default()
                };
                let original = input.clone();
                let plain = compose_measured(&input, &InputStatus::default(), &style, test_measure)
                    .unwrap();
                style.hovered = Some(1);
                let hover = compose_measured(&input, &InputStatus::default(), &style, test_measure)
                    .unwrap();
                assert_eq!(hover.size, plain.size);
                assert_eq!(hover.candidate_hits, plain.candidate_hits);
                let text = |frame: &Frame| {
                    frame
                        .commands
                        .iter()
                        .filter(|c| matches!(c, DrawCommand::Text { .. }))
                        .cloned()
                        .collect::<Vec<_>>()
                };
                assert_eq!(text(&hover), text(&plain));
                let hit = hover.candidate_hits[1].1;
                let overlay = hover
                    .commands
                    .iter()
                    .position(|c| {
                        matches!(c, DrawCommand::FillRoundedRect { rect, color, .. }
                    if *rect == hit && *color == Color(10, 30, 50, 100))
                    })
                    .unwrap();
                let normal = hover
                    .commands
                    .iter()
                    .position(|c| {
                        matches!(c, DrawCommand::FillRoundedRect { rect, color, .. }
                    if *rect == hit && *color == style.colors.candidate_background)
                    })
                    .unwrap();
                assert!(overlay < normal);
                assert!(
                    hover
                        .commands
                        .iter()
                        .any(|c| matches!(c, DrawCommand::Shadow { rect, color, .. }
                    if *rect == hit && *color == Color(20, 40, 60, 50)))
                );
                assert_eq!(input, original);
                style.hovered = Some(input.highlighted);
                assert_eq!(
                    compose_measured(&input, &InputStatus::default(), &style, test_measure)
                        .unwrap(),
                    plain
                );
                style.hovered = Some(usize::MAX);
                assert_eq!(
                    compose_measured(&input, &InputStatus::default(), &style, test_measure)
                        .unwrap(),
                    plain
                );
            }
        }
    }

    #[test]
    fn page_indicators_follow_header_geometry_state_and_all_frame_transforms() {
        use super::super::Color;
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for ltr in [false, true] {
                for wrap in [false, true] {
                    let mut style = CompositionStyle {
                        layout,
                        vertical_text_left_to_right: ltr,
                        vertical_text_with_wrap: wrap,
                        ..Default::default()
                    };
                    style.colors.previous_page = Color(13, 57, 91, 255);
                    style.colors.next_page = Color(17, 61, 95, 255);
                    style.layout_settings.shadow_radius = 3.0;
                    style.colors.shadow = Color(0, 0, 0, 90);
                    let mut input = InputContext {
                        preedit: Text::new("code"),
                        auxiliary: Text::new("aux"),
                        candidates: vec![
                            Candidate {
                                text: "候选内容".into(),
                                ..Default::default()
                            };
                            3
                        ],
                        ..Default::default()
                    };
                    let status = InputStatus {
                        ascii_mode: true,
                        ..Default::default()
                    };
                    let mut size = None;
                    let mut hits = None;
                    for (page, total, enabled) in [
                        (0, 0, vec![true]),
                        (1, 0, vec![false, true]),
                        (2, 3, vec![false]),
                        (0, 1, vec![]),
                    ] {
                        input.page = page;
                        input.total_pages = total;
                        let original = input.clone();
                        let frame =
                            compose_measured(&input, &status, &style, test_measure).unwrap();
                        assert_eq!(frame.size, *size.get_or_insert(frame.size));
                        assert_eq!(
                            &frame.candidate_hits,
                            hits.get_or_insert(frame.candidate_hits.clone())
                        );
                        assert_eq!(input, original);
                        assert_eq!(
                            frame
                                .page_hits
                                .iter()
                                .map(|(down, _)| *down)
                                .collect::<Vec<_>>(),
                            enabled
                        );
                        let arrows: Vec<_> = frame
                            .commands
                            .iter()
                            .filter_map(|c| match c {
                                DrawCommand::Text {
                                    value,
                                    origin,
                                    metrics,
                                    color,
                                    ..
                                } if value == "<" || value == ">" => Some((
                                    value.as_str(),
                                    Rect {
                                        x: origin.0,
                                        y: origin.1,
                                        width: metrics.extent.0,
                                        height: metrics.extent.1,
                                    },
                                    *color,
                                )),
                                _ => None,
                            })
                            .collect();
                        assert_eq!(arrows.len(), 2);
                        for (value, rect, color) in &arrows {
                            let down = *value == ">";
                            assert_eq!(
                                *color,
                                if enabled.contains(&down) {
                                    if down {
                                        style.colors.next_page
                                    } else {
                                        style.colors.previous_page
                                    }
                                } else {
                                    style.colors.text
                                }
                            );
                            assert!(rect.x >= 0.0 && rect.y >= 0.0);
                            assert!(
                                rect.x + rect.width <= frame.size.0
                                    && rect.y + rect.height <= frame.size.1
                            );
                            if enabled.contains(&down) {
                                assert!(frame.page_hits.contains(&(down, *rect)));
                            }
                            for (_, candidate) in &frame.candidate_hits {
                                assert!(
                                    rect.x + rect.width <= candidate.x
                                        || candidate.x + candidate.width <= rect.x
                                        || rect.y + rect.height <= candidate.y
                                        || candidate.y + candidate.height <= rect.y
                                );
                            }
                            for cmd in &frame.commands {
                                if let DrawCommand::StatusIcon { rect: icon, .. } = cmd {
                                    assert!(
                                        rect.x + rect.width <= icon.x
                                            || icon.x + icon.width <= rect.x
                                            || rect.y + rect.height <= icon.y
                                            || icon.y + icon.height <= rect.y
                                    );
                                }
                            }
                        }
                        if layout.is_vertical_text() {
                            assert!(arrows[0].1.y + arrows[0].1.height <= arrows[1].1.y);
                        } else {
                            assert!(arrows[0].1.x + arrows[0].1.width <= arrows[1].1.x);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn page_indicators_require_both_colors_candidates_and_a_text_header() {
        use super::super::Color;
        let mut style = CompositionStyle::default();
        let mut input = InputContext {
            preedit: Text::new("code"),
            candidates: vec![Candidate {
                text: "候选".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let plain =
            compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        for (prev, next) in [
            (Color::TRANSPARENT, Color(1, 2, 3, 255)),
            (Color(1, 2, 3, 255), Color::TRANSPARENT),
        ] {
            style.colors.previous_page = prev;
            style.colors.next_page = next;
            assert_eq!(
                plain,
                compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap()
            );
        }
        style.colors.next_page = Color(1, 2, 3, 255);
        input.preedit = Text::default();
        let no_header =
            compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        assert!(no_header.page_hits.is_empty());
        assert!(
            !no_header.commands.iter().any(
                |c| matches!(c, DrawCommand::Text {value, ..} if value == "<" || value == ">")
            )
        );
        input.auxiliary = Text::new("aux");
        assert_eq!(
            compose_measured(&input, &InputStatus::default(), &style, test_measure)
                .unwrap()
                .page_hits
                .len(),
            1
        );
        input.candidates.clear();
        assert!(
            compose_measured(&input, &InputStatus::default(), &style, test_measure)
                .unwrap()
                .page_hits
                .is_empty()
        );
    }

    #[test]
    fn clipped_page_glyphs_never_leave_invisible_click_targets() {
        use super::super::Color;
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
        ] {
            let mut style = CompositionStyle {
                layout,
                work_area_size: (28.0, 28.0),
                ..Default::default()
            };
            style.colors.previous_page = Color(1, 2, 3, 255);
            style.colors.next_page = Color(4, 5, 6, 255);
            let input = InputContext {
                preedit: Text::new("long-code"),
                page: 1,
                candidates: vec![Candidate {
                    text: "长候选".into(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            let frame =
                compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
            assert!(frame.page_hits.is_empty());
        }
    }

    #[test]
    fn marks_reserve_all_cells_and_only_paint_the_selected_candidate() {
        use super::super::Color;
        let ink = Color(13, 57, 91, 255);
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for ltr in [false, true] {
                for wrap in [false, true] {
                    for value in ["", "◆😀"] {
                        let mut style = CompositionStyle {
                            layout,
                            mark_text: value.into(),
                            vertical_text_left_to_right: ltr,
                            vertical_text_with_wrap: wrap,
                            ..Default::default()
                        };
                        style.colors.highlighted_mark = ink;
                        let mut input = InputContext {
                            preedit: Text::new("code"),
                            candidates: vec![
                                Candidate {
                                    label: "1".into(),
                                    text: "候选".into(),
                                    comment: "注".into()
                                };
                                3
                            ],
                            highlighted: 1,
                            ..Default::default()
                        };
                        let original = input.clone();
                        let frame =
                            compose_measured(&input, &InputStatus::default(), &style, test_measure)
                                .unwrap();
                        let hit = frame.candidate_hits[1].1;
                        let marks: Vec<_> = frame
                            .commands
                            .iter()
                            .filter_map(|c| match c {
                                DrawCommand::Text {
                                    origin,
                                    metrics,
                                    color,
                                    value: text,
                                    ..
                                } if *color == ink => {
                                    assert_eq!(text, value);
                                    Some(Rect {
                                        x: origin.0,
                                        y: origin.1,
                                        width: metrics.extent.0,
                                        height: metrics.extent.1,
                                    })
                                }
                                DrawCommand::FillRoundedRect { rect, color, .. }
                                    if *color == ink =>
                                {
                                    Some(*rect)
                                }
                                _ => None,
                            })
                            .collect();
                        assert_eq!(marks.len(), 1, "{layout:?} {value}");
                        let mark = marks[0];
                        assert!(mark.width > 0.0 && mark.height > 0.0);
                        assert!(mark.x >= hit.x - 0.01 && mark.y >= hit.y - 0.01);
                        assert!(mark.x + mark.width <= hit.x + hit.width + 0.01);
                        assert!(mark.y + mark.height <= hit.y + hit.height + 0.01);
                        input.highlighted = 2;
                        let moved =
                            compose_measured(&input, &InputStatus::default(), &style, test_measure)
                                .unwrap();
                        assert_eq!(frame.size, moved.size);
                        assert_eq!(frame.candidate_hits, moved.candidate_hits);
                        input.highlighted = usize::MAX;
                        let invalid =
                            compose_measured(&input, &InputStatus::default(), &style, test_measure)
                                .unwrap();
                        assert_eq!(invalid.candidate_hits, frame.candidate_hits);
                        assert!(!invalid.commands.iter().any(|c| matches!(c,
                            DrawCommand::Text { color, .. } | DrawCommand::FillRoundedRect { color, .. } if *color == ink)));
                        style.colors.highlighted_mark = Color::TRANSPARENT;
                        let hidden = compose_measured(
                            &original,
                            &InputStatus::default(),
                            &style,
                            test_measure,
                        )
                        .unwrap();
                        style.mark_text.clear();
                        assert_eq!(
                            hidden,
                            compose_measured(
                                &original,
                                &InputStatus::default(),
                                &style,
                                test_measure
                            )
                            .unwrap()
                        );
                        input.candidates.clear();
                        style.colors.highlighted_mark = ink;
                        let empty =
                            compose_measured(&input, &InputStatus::default(), &style, test_measure)
                                .unwrap();
                        assert!(empty.candidate_hits.is_empty());
                        assert!(!empty.commands.iter().any(|c| matches!(c,
                            DrawCommand::Text { color, .. } | DrawCommand::FillRoundedRect { color, .. } if *color == ink)));
                    }
                }
            }
        }
    }

    #[test]
    fn shadows_reserve_halo_and_keep_hits_aligned_across_six_layouts() {
        use super::super::Color;
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            let mut style = CompositionStyle {
                layout,
                ..Default::default()
            };
            let plain = compose(&style);
            style.layout_settings.shadow_radius = 4.0;
            style.layout_settings.shadow_offset_x = -3.0;
            style.layout_settings.shadow_offset_y = 5.0;
            style.colors.shadow = Color(0, 0, 0, 80);
            style.colors.candidate_shadow = Color(0, 0, 0, 40);
            style.colors.highlighted_shadow = Color(0, 0, 0, 100);
            let frame = compose(&style);
            assert!(matches!(frame.commands[0], DrawCommand::Shadow { .. }));
            assert!(matches!(
                frame.commands[1],
                DrawCommand::FillRoundedRect { .. }
            ));
            assert_eq!(frame.candidate_hits.len(), plain.candidate_hits.len());
            let dx = frame.candidate_hits[0].1.x - plain.candidate_hits[0].1.x;
            let dy = frame.candidate_hits[0].1.y - plain.candidate_hits[0].1.y;
            for ((i, hit), (j, old)) in frame.candidate_hits.iter().zip(&plain.candidate_hits) {
                assert_eq!(i, j);
                assert!((hit.x - old.x - dx).abs() < 0.01 && (hit.y - old.y - dy).abs() < 0.01);
                assert_eq!((hit.width, hit.height), (old.width, old.height));
                assert!(
                    frame
                        .commands
                        .iter()
                        .any(|c| matches!(c,DrawCommand::Shadow{rect,..} if *rect==*hit))
                );
            }
            if !layout.is_fullscreen() {
                assert_eq!((dx, dy), (15.0, 7.0));
                assert_eq!(frame.size, (plain.size.0 + 24.0, plain.size.1 + 24.0));
            } else {
                assert_eq!(frame.size, plain.size);
            }
            let first_text = frame
                .commands
                .iter()
                .position(|c| matches!(c, DrawCommand::Text { .. }))
                .unwrap();
            assert!(
                !frame.commands[first_text..]
                    .iter()
                    .any(|c| matches!(c, DrawCommand::Shadow { .. }))
            );
            style.layout_settings.shadow_radius = 0.0;
            assert_eq!(compose(&style), plain);
        }
    }

    #[derive(Debug)]
    struct DrawnText {
        origin: (f32, f32),
        bounds: (f32, f32),
        value: String,
        color: super::super::Color,
    }

    fn drawn_texts(commands: &[DrawCommand], out: &mut Vec<DrawnText>) {
        for command in commands {
            if let DrawCommand::Text {
                origin,
                metrics,
                value,
                color,
                ..
            } = command
            {
                out.push(DrawnText {
                    origin: *origin,
                    bounds: metrics.extent,
                    value: value.clone(),
                    color: *color,
                });
            }
        }
    }

    fn find_caret(commands: &[DrawCommand]) -> Option<(String, u32, super::super::Color)> {
        for command in commands {
            if let DrawCommand::Text {
                value,
                caret: Some((position, color)),
                ..
            } = command
            {
                return Some((value.clone(), *position, *color));
            }
        }
        None
    }

    #[test]
    fn negative_margin_exceptions_use_absolute_margin_geometry_in_all_layouts() {
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for rtl in [false, true] {
                let mut positive = CompositionStyle {
                    layout,
                    vertical_right_to_left: rtl,
                    ..Default::default()
                };
                positive.layout_settings.margin_x = 24.0;
                positive.layout_settings.margin_y = 18.0;
                positive.layout_settings.shadow_radius = 4.0;
                positive.colors.shadow = super::super::Color(0, 0, 0, 100);
                let mut negative = positive.clone();
                negative.layout_settings.margin_x = -24.0;
                negative.layout_settings.margin_y = -18.0;
                for menu in [false, true] {
                    let context = if menu {
                        InputContext {
                            preedit: Text::new("方案"),
                            candidates: vec![crate::protocol::model::Candidate {
                                label: "1".into(),
                                text: "拼音".into(),
                                comment: "注".into(),
                            }],
                            ..Default::default()
                        }
                    } else {
                        InputContext {
                            auxiliary: Text::new("中文"),
                            auxiliary_kind: Some(AuxiliaryKind::AsciiMode),
                            ..Default::default()
                        }
                    };
                    let status = InputStatus {
                        schema_id: if menu { ".default" } else { "pinyin" }.into(),
                        ..Default::default()
                    };
                    assert!(!hide_candidates(&context, &status, &negative));
                    let plain =
                        compose_measured(&context, &status, &positive, test_measure).unwrap();
                    let signed =
                        compose_measured(&context, &status, &negative, test_measure).unwrap();
                    assert_eq!(signed, plain, "{layout:?}, rtl={rtl}, menu={menu}");
                }
            }
        }
    }

    #[test]
    fn status_icons_match_legacy_orientation_and_fullscreen_rules() {
        let input = InputContext {
            auxiliary: Text::new("自訂"),
            auxiliary_kind: Some(AuxiliaryKind::AsciiMode),
            ..Default::default()
        };
        let status = InputStatus {
            ascii_mode: true,
            ..Default::default()
        };
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            let mut style = CompositionStyle {
                layout,
                ..Default::default()
            };
            let frame = compose_measured(&input, &status, &style, test_measure).unwrap();
            let mut text = Vec::new();
            drawn_texts(&frame.commands, &mut text);
            assert_eq!(text.len(), 1);
            assert_eq!(text[0].value, "自訂");
            let icon = frame.commands.iter().find_map(|c| match c {
                DrawCommand::StatusIcon {
                    icon: StatusIcon::Ascii,
                    rect,
                } => Some(rect),
                _ => None,
            });
            if layout.is_fullscreen() {
                assert!(icon.is_none());
            } else {
                let icon = icon.unwrap();
                let line = &text[0];
                let gap = style.layout_settings.spacing;
                if layout.is_vertical_text() {
                    assert!((icon.y - line.origin.1 - line.bounds.1 - gap).abs() < 0.01);
                    assert!(
                        (icon.x + icon.width / 2.0 - line.origin.0 - line.bounds.0 / 2.0).abs()
                            < 0.01
                    );
                } else {
                    assert!((icon.x - line.origin.0 - line.bounds.0 - gap).abs() < 0.01);
                    assert!(
                        (icon.y + icon.height / 2.0 - line.origin.1 - line.bounds.1 / 2.0).abs()
                            < 0.01
                    );
                }
                assert!(
                    icon.x + icon.width <= frame.size.0 && icon.y + icon.height <= frame.size.1
                );
            }
            style.ascii_tip_mode = AsciiTipMode::Icon;
            let only =
                compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
            assert_eq!(only.size, (32.0, 32.0));
            assert!(!only.fullscreen && only.candidate_hits.is_empty());
            assert!(matches!(
                only.commands.as_slice(),
                [DrawCommand::StatusIcon {
                    icon: StatusIcon::Chinese,
                    ..
                }]
            ));
            style.ascii_tip_mode = AsciiTipMode::Text;
            let plain = compose_measured(&input, &status, &style, test_measure).unwrap();
            assert!(
                !plain
                    .commands
                    .iter()
                    .any(|cmd| matches!(cmd, DrawCommand::StatusIcon { .. }))
            );
        }
    }

    #[test]
    fn shape_icons_use_semantics_and_do_not_depend_on_the_label() {
        let input = InputContext {
            auxiliary: Text::new("ABC"),
            auxiliary_kind: Some(AuxiliaryKind::FullShape),
            ..Default::default()
        };
        let mut status = InputStatus::default();
        assert_eq!(status_icon(&input, &status), StatusIcon::Half);
        status.full_shape = true;
        assert_eq!(status_icon(&input, &status), StatusIcon::Full);
        status.ascii_mode = true;
        assert_eq!(status_icon(&input, &status), StatusIcon::Ascii);
        status.disabled = true;
        assert_eq!(status_icon(&input, &status), StatusIcon::Reload);
    }

    #[test]
    fn inline_parts_validate_utf8_offsets_and_split_segments() {
        let mut text = Text {
            value: "a😀你‸".into(),
            highlight: Some((1, 8)),
            cursor: Some(8),
        };
        let (parts, cursor) = inline_parts(&text);
        assert_eq!(cursor, Some(8));
        let values: Vec<_> = parts
            .iter()
            .map(|part| (part.kind, part.value, part.start, part.end))
            .collect();
        assert_eq!(
            values,
            vec![
                (InlinePartKind::Before, "a", 0, 1),
                (InlinePartKind::Highlighted, "😀你", 1, 8),
                (InlinePartKind::After, "‸", 8, 11),
            ]
        );
        assert_eq!(cursor_part(&parts, 8), Some((1, 3)));
        assert_eq!(cursor_part(&parts, 5), Some((1, 2)));
        assert_eq!(cursor_part(&parts, 11), Some((2, 1)));

        for range in [(2, 8), (8, 1), (0, 99), (1, 1)] {
            text.highlight = Some(range);
            text.cursor = Some(2);
            let (parts, cursor) = inline_parts(&text);
            assert_eq!(parts.len(), 1);
            assert_eq!(parts[0].kind, InlinePartKind::Plain);
            assert_eq!(parts[0].value, text.value);
            assert_eq!(cursor, None);
        }
        text.cursor = Some(text.value.len());
        let (parts, cursor) = inline_parts(&text);
        assert_eq!(cursor, Some(text.value.len()));
        assert_eq!(cursor_part(&parts, cursor.unwrap()).unwrap().1, 5);
    }

    #[test]
    fn soft_cursor_preedit_and_auxiliary_split_with_padding_clearance_in_all_layouts() {
        for kind in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            let mut input = context();
            input.preedit = Text {
                value: "ni‸".into(),
                highlight: Some((0, 2)),
                cursor: None,
            };
            input.auxiliary = Text {
                value: "AB‸z".into(),
                highlight: Some((0, 2)),
                cursor: None,
            };
            let original = input.clone();
            let style = CompositionStyle {
                layout: kind,
                ..CompositionStyle::default()
            };
            let frame =
                compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
            let mut texts = Vec::new();
            drawn_texts(&frame.commands, &mut texts);
            let backgrounds: Vec<_> = frame
                .commands
                .iter()
                .filter_map(|command| match command {
                    DrawCommand::FillRoundedRect {
                        rect,
                        radius,
                        color,
                    } if *color == style.colors.selected_text_background => Some((*rect, *radius)),
                    _ => None,
                })
                .collect();
            assert!(backgrounds.len() >= 2, "{kind:?}");
            let pad_x = style.layout_settings.hilite_padding_x;
            let pad_y = style.layout_settings.hilite_padding_y;
            for (highlight_value, after_value) in [("ni", "‸"), ("AB", "‸z")] {
                let highlight_index = texts
                    .iter()
                    .position(|text| text.value == highlight_value)
                    .unwrap_or_else(|| panic!("missing {highlight_value} for {kind:?}"));
                let highlight = &texts[highlight_index];
                let after = &texts[highlight_index + 1];
                assert_eq!(highlight.color, style.colors.selected_text);
                assert_eq!(after.value, after_value);
                assert_eq!(after.color, style.colors.text);
                let expected = Rect {
                    x: highlight.origin.0 - pad_x,
                    y: highlight.origin.1 - pad_y,
                    width: highlight.bounds.0 + 2.0 * pad_x,
                    height: highlight.bounds.1 + 2.0 * pad_y,
                };
                let (background, _) = backgrounds
                    .iter()
                    .find(|(rect, radius)| {
                        *radius == style.layout_settings.hilited_corner_radius
                            && (rect.x - expected.x).abs() < 0.01
                            && (rect.y - expected.y).abs() < 0.01
                            && (rect.width - expected.width).abs() < 0.01
                            && (rect.height - expected.height).abs() < 0.01
                    })
                    .copied()
                    .unwrap_or_else(|| panic!("missing padded highlight for {highlight_value}"));
                if kind.is_vertical_text() {
                    assert!(
                        after.origin.1 + 0.01 >= background.y + background.height,
                        "{kind:?}: soft cursor overlaps padded highlight"
                    );
                } else {
                    assert!(
                        after.origin.0 + 0.01 >= background.x + background.width,
                        "{kind:?}: soft cursor overlaps padded highlight"
                    );
                }
                assert!(highlight.origin.0 >= 0.0 && highlight.origin.1 >= 0.0);
                assert!(highlight.origin.0 + highlight.bounds.0 <= frame.size.0 + 0.01);
                assert!(highlight.origin.1 + highlight.bounds.1 <= frame.size.1 + 0.01);
                assert!(after.origin.0 >= 0.0 && after.origin.1 >= 0.0);
                assert!(after.origin.0 + after.bounds.0 <= frame.size.0 + 0.01);
                assert!(after.origin.1 + after.bounds.1 <= frame.size.1 + 0.01);
            }
            assert_eq!(input, original);
            assert_eq!(frame.candidate_hits.len(), 3);
        }
    }

    #[test]
    fn preedit_caret_uses_split_segment_local_utf16_offset() {
        for kind in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            let mut input = context();
            input.preedit = Text {
                value: "a😀你".into(),
                highlight: Some((1, 5)),
                cursor: Some(5),
            };
            let style = CompositionStyle {
                layout: kind,
                ..CompositionStyle::default()
            };
            let frame =
                compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
            let mut texts = Vec::new();
            drawn_texts(&frame.commands, &mut texts);
            assert!(
                texts
                    .iter()
                    .any(|text| text.value == "a" && text.color == style.colors.text)
            );
            assert!(
                texts
                    .iter()
                    .any(|text| text.value == "😀" && text.color == style.colors.selected_text)
            );
            assert!(
                texts
                    .iter()
                    .any(|text| text.value == "你" && text.color == style.colors.text)
            );
            assert_eq!(
                find_caret(&frame.commands),
                Some(("😀".into(), 2, style.colors.text))
            );
        }
    }
    fn context() -> InputContext {
        InputContext {
            preedit: Text::new("nihao"),
            candidates: (1..=3)
                .map(|n| Candidate {
                    label: n.to_string(),
                    text: "你好世界".into(),
                    comment: "hello".into(),
                })
                .collect(),
            ..InputContext::default()
        }
    }
    fn compose(style: &CompositionStyle) -> Frame {
        compose_measured(&context(), &InputStatus::default(), style, test_measure).unwrap()
    }

    #[test]
    fn horizontal_rows_align_first_baselines_and_share_the_tallest_hit() {
        let mut input = context();
        input.preedit = Text::default();
        input.candidates[1].text = "长\n行".into();
        input.candidates[0].comment.clear();
        let mut style = CompositionStyle {
            layout: CompositionLayout::Horizontal,
            label_font_size: 11.0,
            comment_font_size: 20.0,
            ..Default::default()
        };
        style.layout_settings.max_width = 300.0;
        let frame =
            compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        let [(0, a), (1, b), (2, c)] = frame.candidate_hits[..] else {
            panic!("missing hits")
        };
        assert_eq!((a.y, a.height), (b.y, b.height));
        assert!(c.y >= a.y + a.height && c.height < a.height);
        let mut count = 0;
        for cmd in &frame.commands {
            if let DrawCommand::Text {
                origin, metrics, ..
            } = cmd
                && origin.1 < c.y
            {
                let baseline = a.y + style.layout_settings.hilite_padding_y + 20.0 * 0.96;
                assert!((origin.1 + metrics.baseline - baseline).abs() < 0.001);
                assert!(origin.1 + metrics.extent.1 <= a.y + a.height);
                count += 1;
            }
        }
        assert_eq!(count, 5);
    }

    #[test]
    fn explicit_line_spacing_keeps_role_alignment_and_vertical_midpoint() {
        use super::super::settings::Alignment;
        let mut style = CompositionStyle {
            layout: CompositionLayout::Horizontal,
            label_font_size: 10.0,
            ..Default::default()
        };
        for (spacing, baseline) in [(150, 0), (0, 95)] {
            style.layout_settings.linespacing = spacing;
            style.layout_settings.baseline = baseline;
            assert!(compose(&style).commands.iter().any(|c| matches!(c,
                DrawCommand::Text { flow, .. } if flow.spacing == LineSpacing::Automatic)));
        }
        style.layout_settings.linespacing = 150;
        style.layout_settings.baseline = 95;
        for (align, offset) in [
            (Alignment::Top, 0.0),
            (Alignment::Center, 4.5),
            (Alignment::Bottom, 9.0),
        ] {
            style.layout_settings.align_type = align;
            let frame = compose(&style);
            let hit = frame.candidate_hits[0].1;
            let (origin, metrics) = frame
                .commands
                .iter()
                .find_map(|c| match c {
                    DrawCommand::Text {
                        value,
                        origin,
                        metrics,
                        ..
                    } if value == "1." => Some((origin, metrics)),
                    _ => None,
                })
                .unwrap();
            assert_eq!((metrics.extent.1, metrics.baseline), (15.0, 9.5));
            assert_eq!(
                origin.1 - hit.y,
                style.layout_settings.hilite_padding_y + offset
            );
        }
        style.layout = CompositionLayout::VerticalText;
        for cmd in compose(&style).commands {
            if let DrawCommand::Text { size, metrics, .. } = cmd {
                assert_eq!(metrics.extent.0, size * 1.5);
                assert_eq!(metrics.baseline, size * 0.75);
            }
        }
    }

    #[test]
    fn ink_uses_margins_then_expands_surface_and_translates_hits_with_highlights() {
        let input = InputContext {
            candidates: vec![Candidate {
                text: "字".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut style = CompositionStyle {
            layout: CompositionLayout::Horizontal,
            ..Default::default()
        };
        let l = &mut style.layout_settings;
        l.min_width = 0.0;
        l.border_width = 2.0;
        l.hilite_padding_x = 0.0;
        l.hilite_padding_y = 0.0;
        let render = |s: &CompositionStyle| {
            compose_measured(&input, &InputStatus::default(), s, |t, f, size, flow| {
                let mut m = test_measure(t, f, size, flow)?;
                m.overhang = Insets {
                    left: 3.1,
                    top: 5.1,
                    right: 1.5,
                    bottom: 3.8,
                };
                Ok::<_, std::convert::Infallible>(m)
            })
            .unwrap()
        };
        let roomy = render(&style);
        assert_eq!(roomy.size, (44.0, 48.0));
        style.layout_settings.margin_x = 0.0;
        style.layout_settings.margin_y = 0.0;
        let tight = render(&style);
        assert_eq!(tight.size, (26.0, 34.0));
        let hit = tight.candidate_hits[0].1;
        assert_eq!(
            hit,
            Rect {
                x: 6.0,
                y: 8.0,
                width: 16.0,
                height: 20.0
            }
        );
        assert!(
            tight
                .commands
                .iter()
                .any(|c| matches!(c, DrawCommand::FillRoundedRect {rect,..} if *rect == hit))
        );
        assert!(
            tight
                .commands
                .iter()
                .any(|c| matches!(c, DrawCommand::Text {origin,..} if *origin == (hit.x,hit.y)))
        );
        style.layout_settings.max_height = 25.0;
        assert_eq!(render(&style).size.1, 25.0);
    }

    #[test]
    fn fullscreen_font_probes_account_for_ink_outside_centered_text() {
        let input = InputContext {
            candidates: vec![Candidate {
                text: "A".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let style = CompositionStyle {
            layout: CompositionLayout::HorizontalFullscreen,
            work_area_size: (500.0, 160.0),
            ..Default::default()
        };
        let frame = compose_measured(
            &input,
            &InputStatus::default(),
            &style,
            |t, f, size, flow| {
                let mut m = test_measure(t, f, size, flow)?;
                m.overhang.top = size * 0.50;
                Ok::<_, std::convert::Infallible>(m)
            },
        )
        .unwrap();
        let (origin, metrics, size) = frame
            .commands
            .iter()
            .find_map(|c| match c {
                DrawCommand::Text {
                    origin,
                    metrics,
                    size,
                    ..
                } => Some((origin, metrics, *size)),
                _ => None,
            })
            .unwrap();
        assert!(size > style.font_size);
        assert!(origin.1 >= metrics.overhang.top);
        assert_eq!(frame.size, style.work_area_size);
        assert_eq!(frame.candidate_hits[0].1.height, metrics.extent.1 + 6.0);
    }

    #[test]
    fn horizontal_ink_clears_preedit_and_adjacent_rows_without_enlarging_hits() {
        let mut input = context();
        input.candidates.truncate(2);
        let mut style = CompositionStyle {
            layout: CompositionLayout::Horizontal,
            ..Default::default()
        };
        style.layout_settings.max_width = 230.0;
        let frame = compose_measured(
            &input,
            &InputStatus::default(),
            &style,
            |t, f, size, flow| {
                let mut m = test_measure(t, f, size, flow)?;
                m.overhang.top = 8.0;
                m.overhang.bottom = 7.0;
                Ok::<_, std::convert::Infallible>(m)
            },
        )
        .unwrap();
        let [(0, a), (1, b)] = frame.candidate_hits[..] else {
            panic!("missing hits")
        };
        assert_eq!(a.height, 26.0);
        assert_eq!(a.y, 15.0 + 20.0 + 15.0 - 3.0);
        assert_eq!(b.y - a.y, 35.0);
    }

    #[test]
    fn rows_columns_and_vertical_text_have_matching_hits() {
        for kind in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
        ] {
            let frame = compose(&CompositionStyle {
                layout: kind,
                ..CompositionStyle::default()
            });
            assert_eq!(frame.candidate_hits.len(), 3);
            let a = frame.candidate_hits[0].1;
            let b = frame.candidate_hits[1].1;
            if kind == CompositionLayout::Vertical {
                assert!(b.y >= a.y + a.height);
            } else if kind == CompositionLayout::VerticalText {
                assert!(b.x + b.width <= a.x);
            } else {
                assert!(b.x >= a.x + a.width);
            }
            assert!(
                frame
                    .candidate_hits
                    .iter()
                    .all(|(_, r)| r.x >= 0.0 && r.y >= 0.0 && r.x + r.width <= frame.size.0 + 0.01)
            );
        }
    }
    #[test]
    fn fullscreen_wrap_and_vertical_column_direction() {
        for kind in [
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            let frame = compose(&CompositionStyle {
                layout: kind,
                work_area_size: (1024.0, 768.0),
                ..CompositionStyle::default()
            });
            assert!(frame.fullscreen);
            assert_eq!(frame.size, (1024.0, 768.0));
        }
        let mut style = CompositionStyle {
            layout: CompositionLayout::Horizontal,
            ..CompositionStyle::default()
        };
        style.layout_settings.max_width = 240.0;
        let wrapped = compose(&style);
        assert!(wrapped.candidate_hits[1].1.y > wrapped.candidate_hits[0].1.y);
        style.layout = CompositionLayout::VerticalText;
        style.layout_settings.max_width = 0.0;
        style.vertical_text_left_to_right = true;
        let columns = compose(&style);
        assert!(columns.candidate_hits[1].1.x > columns.candidate_hits[0].1.x);
    }
    #[test]
    fn inline_wrap_reserves_icon_and_segment_gaps_only_with_an_explicit_limit() {
        let input = InputContext {
            auxiliary: Text {
                value: format!("甲{}丙", "乙".repeat(40)),
                highlight: Some((3, 123)),
                cursor: Some(123),
            },
            ..Default::default()
        };
        for layout in [
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
        ] {
            let mut style = CompositionStyle {
                layout,
                work_area_size: (200.0, 200.0),
                ..Default::default()
            };
            let render = |style: &CompositionStyle| {
                compose_measured(
                    &input,
                    &InputStatus::default(),
                    style,
                    |s, faces, size, flow| {
                        let mut extent = test_measure(s, faces, size, flow)?;
                        if let TextWrap::Character(limit) = flow.wrap {
                            assert_eq!(s, "乙".repeat(40));
                            // 200 - margins 24 - two short runs 32 - two gaps 8 - icon and gap 38.
                            assert_eq!(limit, 98.0);
                            extent.extent = if flow.vertical {
                                (100.0, limit)
                            } else {
                                (limit, 100.0)
                            };
                        }
                        Ok::<_, std::convert::Infallible>(extent)
                    },
                )
                .unwrap()
            };
            let unlimited = render(&style);
            assert!(unlimited.commands.iter().all(|cmd| match cmd {
                DrawCommand::Text { flow, .. } => flow.wrap == TextWrap::None,
                _ => true,
            }));
            style.layout_settings.max_width = 500.0;
            style.layout_settings.max_height = 500.0;
            let wrapped = render(&style);
            assert!(wrapped.commands.iter().any(|cmd| matches!(
                cmd,
                DrawCommand::Text {
                    flow: TextFlow {
                        wrap: TextWrap::Character(_),
                        ..
                    },
                    caret: Some((40, _)),
                    ..
                }
            )));
            let icon = wrapped
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    DrawCommand::StatusIcon { rect, .. } => Some(rect),
                    _ => None,
                })
                .unwrap();
            assert!(
                icon.x + icon.width <= wrapped.size.0 && icon.y + icon.height <= wrapped.size.1
            );
        }
    }

    #[test]
    fn fullscreen_scales_all_font_roles_and_centers_unclipped_content() {
        let input = InputContext {
            candidates: vec![Candidate {
                label: "1".into(),
                text: "候选".into(),
                comment: "注".into(),
            }],
            ..Default::default()
        };
        for layout in [
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for initial in [16.0, 240.0] {
                let mut style = CompositionStyle {
                    layout,
                    font_size: initial,
                    label_font_size: initial - 4.0,
                    comment_font_size: initial - 2.0,
                    work_area_size: (640.0, 420.0),
                    ..Default::default()
                };
                style.layout_settings.max_width = 120.0;
                style.layout_settings.max_height = 100.0;
                let original = style.clone();
                let frame = compose_measured(&input, &InputStatus::default(), &style, test_measure)
                    .unwrap();
                assert_eq!(style, original);
                assert_eq!(frame.size, (640.0, 420.0));
                let sizes: Vec<_> = frame
                    .commands
                    .iter()
                    .filter_map(|cmd| match cmd {
                        DrawCommand::Text { size, flow, .. } => {
                            assert_eq!(flow.wrap, TextWrap::None);
                            Some(*size)
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(sizes.len(), 3);
                assert!(if initial == 16.0 {
                    sizes[1] > initial
                } else {
                    sizes[1] < initial
                });
                assert!((sizes[1] - sizes[0] - 4.0).abs() < 0.001);
                assert!((sizes[1] - sizes[2] - 2.0).abs() < 0.001);
                let [(0, hit)] = frame.candidate_hits[..] else {
                    panic!("missing fullscreen hit")
                };
                assert!((hit.x * 2.0 + hit.width - frame.size.0).abs() < 0.01);
                assert!((hit.y * 2.0 + hit.height - frame.size.1).abs() < 0.01);
                assert!(hit.x >= 12.0 && hit.y >= 12.0);
                assert!(
                    hit.width + 24.0 > 0.94 * frame.size.0
                        || hit.height + 24.0 > 0.94 * frame.size.1
                );
            }
        }
    }

    #[test]
    fn fullscreen_stops_at_minimum_and_keeps_last_fitting_font() {
        let input = InputContext {
            preedit: Text::new("字".repeat(50)),
            ..Default::default()
        };
        for width in [4.0, 385.0] {
            let style = CompositionStyle {
                layout: CompositionLayout::VerticalFullscreen,
                work_area_size: (width, 240.0),
                ..Default::default()
            };
            let mut probes = 0;
            let frame = compose_measured(
                &input,
                &InputStatus::default(),
                &style,
                |s, f, size, flow| {
                    probes += 1;
                    test_measure(s, f, size, flow)
                },
            )
            .unwrap();
            assert!((2..=32).contains(&probes));
            let size = frame
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    DrawCommand::Text { size, .. } => Some(*size),
                    _ => None,
                })
                .unwrap();
            if width == 4.0 {
                assert_eq!(size, 96.0 / 72.0);
            } else {
                // 5pt fits with margins, 6pt would be clipped.
                assert!((size - 5.0 * 96.0 / 72.0).abs() < 0.001, "{size}");
            }
        }
    }

    #[test]
    fn wrapped_columns_fit_whole_candidates_align_runs_and_extend_last_hits() {
        use super::super::settings::Alignment;
        let input = InputContext {
            preedit: Text::new("编码"),
            candidates: vec![
                Candidate {
                    text: "甲".into(),
                    ..Default::default()
                },
                Candidate {
                    text: "乙".into(),
                    comment: "注".into(),
                    ..Default::default()
                },
                Candidate {
                    label: "3".into(),
                    text: "丙".into(),
                    comment: "释".into(),
                },
            ],
            highlighted: 2,
            ..Default::default()
        };
        let mut style = CompositionStyle {
            layout: CompositionLayout::VerticalText,
            vertical_text_with_wrap: true,
            comment_font_size: 26.0,
            candidate_spacing: 10.0,
            ..Default::default()
        };
        style.layout_settings.border_width = 2.0;
        // Manual line spacing retains the three legacy align_type choices.
        style.layout_settings.linespacing = 140;
        style.layout_settings.baseline = 96;
        // 2*(border + margin) + 16 + spacing + (16 + gap + 26) = 100.
        style.layout_settings.max_height = 100.0;
        let render = |s: &CompositionStyle| {
            compose_measured(&input, &InputStatus::default(), s, test_measure).unwrap()
        };
        for ltr in [true, false] {
            style.vertical_text_left_to_right = ltr;
            for align in [Alignment::Top, Alignment::Center, Alignment::Bottom] {
                style.layout_settings.align_type = align;
                let frame = render(&style);
                assert_eq!(frame.size.1, 100.0);
                let [(0, a), (1, b), (2, c)] = frame.candidate_hits[..] else {
                    panic!("missing hits")
                };
                assert_eq!((a.x, a.width), (b.x, b.width));
                assert!(a.y + a.height <= b.y);
                assert_eq!(a.y, c.y);
                assert_eq!(b.y + b.height, c.y + c.height);
                assert!(if ltr {
                    b.x + b.width <= c.x
                } else {
                    c.x + c.width <= b.x
                });
                assert!(frame.commands.iter().any(|cmd| matches!(cmd,
                    DrawCommand::FillRoundedRect { rect, color, .. } if *rect == c && *color == style.colors.highlight)));
                let mut texts = Vec::new();
                drawn_texts(&frame.commands, &mut texts);
                let find = |s: &str| texts.iter().find(|t| t.value == s).unwrap();
                let first = find("甲");
                let wide = find("注");
                let extra = wide.bounds.0 - first.bounds.0;
                let shift = align.offset(wide.bounds.0, first.bounds.0);
                let expected = if ltr { shift } else { extra - shift };
                assert!((first.origin.0 - wide.origin.0 - expected).abs() < 0.001);
                for part in ["3.", "丙", "释"] {
                    let run = find(part);
                    assert!(run.origin.0 >= c.x && run.origin.0 + run.bounds.0 <= c.x + c.width);
                    assert!(run.origin.1 >= c.y && run.origin.1 + run.bounds.1 <= c.y + c.height);
                }
            }
        }
        style.layout_settings.max_height = 99.0;
        let narrower = render(&style);
        assert_ne!(
            narrower.candidate_hits[0].1.x,
            narrower.candidate_hits[1].1.x
        );
        style.layout_settings.max_height = 0.0;
        let unlimited = render(&style);
        assert!(
            unlimited
                .candidate_hits
                .iter()
                .all(|(_, r)| r.x == unlimited.candidate_hits[0].1.x)
        );
        style.layout = CompositionLayout::VerticalTextFullscreen;
        style.work_area_size = (600.0, 100.0);
        style.layout_settings.max_height = 45.0;
        let full = render(&style);
        assert_eq!(full.size, style.work_area_size);
        assert_eq!(full.candidate_hits[0].1.x, full.candidate_hits[1].1.x);
        assert_ne!(full.candidate_hits[1].1.x, full.candidate_hits[2].1.x);
    }

    #[test]
    fn oversized_first_candidate_keeps_its_column_and_hits_are_clipped() {
        let mut input = context();
        input.candidates[0].text = "字".repeat(80);
        let mut style = CompositionStyle {
            layout: CompositionLayout::VerticalText,
            vertical_text_with_wrap: true,
            vertical_text_left_to_right: true,
            candidate_spacing: 8.0,
            ..Default::default()
        };
        style.layout_settings.max_height = 180.0;
        let frame =
            compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        assert_eq!(frame.candidate_hits.len(), 3);
        let first = frame.candidate_hits[0].1;
        assert_eq!(first.y + first.height, frame.size.1);
        assert!(first.x + first.width <= frame.candidate_hits[1].1.x);
        assert_eq!(first.y, frame.candidate_hits[1].1.y);
    }

    #[test]
    fn abbreviation_precedes_measurement_and_preserves_source_and_comments() {
        assert_eq!(candidate_text("完整", 0), "完整");
        assert_eq!(candidate_text("完整", 2), "完整");
        assert_eq!(candidate_text("完整", 1), "...整");
        assert_eq!(candidate_text("甲😀乙丙", 3), "甲...丙");
        assert_eq!(candidate_text("甲😀乙丙", 4), "甲😀...丙");
        assert_eq!(candidate_text("甲乙丙😀", 3), "甲乙...😀");
        let mut input = context();
        input.candidates[0].text = "甲乙丙丁戊己庚辛壬癸".into();
        let original = input.clone();
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
        ] {
            let style = CompositionStyle {
                layout,
                candidate_abbreviate_length: 3,
                ..Default::default()
            };
            let mut measured = Vec::new();
            let frame = compose_measured(
                &input,
                &InputStatus::default(),
                &style,
                |s, f, size, vertical| {
                    measured.push(s.to_string());
                    test_measure(s, f, size, vertical)
                },
            )
            .unwrap();
            assert!(!measured.contains(&input.candidates[0].text));
            let mut texts = Vec::new();
            drawn_texts(&frame.commands, &mut texts);
            assert_eq!(
                measured,
                texts.iter().map(|t| t.value.clone()).collect::<Vec<_>>()
            );
            assert_eq!(
                (
                    &*texts[0].value,
                    &*texts[1].value,
                    &*texts[2].value,
                    &*texts[3].value
                ),
                ("nihao", "1.", "甲乙...癸", "hello")
            );
        }
        assert_eq!(input, original);
    }

    #[test]
    fn font_roles_colors_and_candidate_limit_are_independent() {
        let mut input = context();
        input.candidates = vec![input.candidates[0].clone(); 120];
        let style = CompositionStyle {
            label_font_size: 10.0,
            comment_font_size: 12.0,
            work_area_size: (900.0, 8192.0),
            ..CompositionStyle::default()
        };
        let frame =
            compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        assert_eq!(frame.candidate_hits.len(), 100);
        assert!(
            frame
                .commands
                .iter()
                .any(|c| matches!(c, DrawCommand::Text { size, .. } if *size == 10.0))
        );
        assert!(
            frame
                .commands
                .iter()
                .any(|c| matches!(c, DrawCommand::Text { size, .. } if *size == 12.0))
        );
    }

    #[test]
    fn candidate_colors_and_transparent_comments_work_in_all_six_layouts() {
        use super::super::Color;
        let input = context();
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            let mut style = CompositionStyle {
                layout,
                ..Default::default()
            };
            style.layout_settings.border_width = 2.0;
            style.colors.candidate_background = Color(1, 2, 3, 128);
            style.colors.candidate_border = Color(4, 5, 6, 255);
            style.colors.highlighted_border = Color(7, 8, 9, 255);
            style.colors.comment = Color::TRANSPARENT;
            style.colors.highlighted_comment = Color::TRANSPARENT;
            let frame = compose_measured(
                &input,
                &InputStatus::default(),
                &style,
                |s, faces, size, flow| {
                    assert!(
                        !input
                            .candidates
                            .iter()
                            .any(|c| !c.comment.is_empty() && c.comment == s)
                    );
                    test_measure(s, faces, size, flow)
                },
            )
            .unwrap();
            assert_eq!(frame.candidate_hits.len(), input.candidates.len());
            assert!(frame.commands.iter().any(|c| matches!(c,DrawCommand::FillRoundedRect {color,..} if *color == style.colors.candidate_background)));
            for border in [
                style.colors.candidate_border,
                style.colors.highlighted_border,
            ] {
                assert!(frame.commands.iter().any(
                    |c| matches!(c,DrawCommand::StrokeRoundedRect {color,..} if *color == border)
                ));
            }
            let mut cleared = input.clone();
            for candidate in &mut cleared.candidates {
                candidate.comment.clear();
            }
            let reference =
                compose_measured(&cleared, &InputStatus::default(), &style, test_measure).unwrap();
            assert_eq!(frame, reference);
        }
    }

    #[test]
    fn disabled_roles_never_enter_measurement_even_in_fullscreen_or_wrapped_columns() {
        let input = context();
        let original = input.clone();
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for (label, comment) in [(0.0, 0.0), (0.0, 13.0), (12.0, 0.0)] {
                let style = CompositionStyle {
                    layout,
                    label_font_size: label,
                    comment_font_size: comment,
                    vertical_text_with_wrap: true,
                    ..Default::default()
                };
                let mut without_hidden = input.clone();
                for candidate in &mut without_hidden.candidates {
                    if label == 0.0 {
                        candidate.label.clear();
                    }
                    if comment == 0.0 {
                        candidate.comment.clear();
                    }
                }
                let frame = compose_measured(
                    &input,
                    &InputStatus::default(),
                    &style,
                    |s, f, size, flow| {
                        assert!(size > 0.0);
                        assert!(label != 0.0 || !s.ends_with('.'));
                        assert!(comment != 0.0 || s != "hello");
                        test_measure(s, f, size, flow)
                    },
                )
                .unwrap();
                let reference = compose_measured(
                    &without_hidden,
                    &InputStatus::default(),
                    &style,
                    test_measure,
                )
                .unwrap();
                assert_eq!(frame, reference);
                assert_eq!(frame.candidate_hits.len(), input.candidates.len());
                let runs = frame
                    .commands
                    .iter()
                    .filter(|cmd| matches!(cmd, DrawCommand::Text { .. }))
                    .count();
                assert_eq!(
                    runs,
                    1 + 3 * (1 + usize::from(label > 0.0) + usize::from(comment > 0.0))
                );
            }
        }
        assert_eq!(input, original);
    }

    #[test]
    fn resolved_role_modifiers_labels_and_antialias_mode_reach_the_frame() {
        let settings: super::super::settings::BackendSettings = toml::from_str(
            r#"
            [style]
            font_face = "Arial:bold"
            label_font_face = "Arial:light"
            comment_font_face = "Arial:semi_bold"
            label_format = "%%[%3ls]"
            antialias_mode = "grayscale"
        "#,
        )
        .unwrap();
        let frame = compose(&settings.resolve().unwrap());
        assert_eq!(
            frame.antialias_mode,
            super::super::settings::AntialiasMode::Grayscale
        );
        for (value, weight) in [("%[  1]", 300), ("你好世界", 700), ("hello", 600)] {
            assert!(
                frame
                    .commands
                    .iter()
                    .any(|cmd| matches!(cmd,DrawCommand::Text {value:s,faces,..}
                if s == value && faces[0].weight == Some(weight)))
            );
        }
    }

    #[test]
    fn labels_are_formatted_by_ui_and_can_be_hidden_without_changing_model() {
        let input = context();
        let style = CompositionStyle {
            label_format: super::super::LabelFormat::parse("[%s]").unwrap(),
            ..CompositionStyle::default()
        };
        let shown =
            compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        assert!(
            shown
                .commands
                .iter()
                .any(|c| matches!(c, DrawCommand::Text { value, .. } if value == "[1]"))
        );
        let hidden = compose_measured(
            &input,
            &InputStatus::default(),
            &CompositionStyle {
                label_format: super::super::LabelFormat::parse("").unwrap(),
                ..style
            },
            test_measure,
        )
        .unwrap();
        assert!(!hidden.commands.iter().any(
            |c| matches!(c, DrawCommand::Text { value, .. } if value == "[1]" || value == "1")
        ));
        assert_eq!(input.candidates[0].label, "1");
        assert_eq!(hidden.candidate_hits.len(), shown.candidate_hits.len());
    }

    #[test]
    fn padding_changes_row_hit_and_highlight_and_margin_is_outside() {
        let mut input = context();
        input.preedit = Text::default();
        input.candidates[0].text = "短".into();
        let mut style = CompositionStyle::default();
        style.layout_settings.min_width = 600.0;
        style.layout_settings.margin_x = 20.0;
        style.layout_settings.margin_y = 10.0;
        style.layout_settings.hilite_padding_x = 8.0;
        style.layout_settings.hilite_padding_y = 6.0;
        let frame =
            compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        let hit = frame.candidate_hits[0].1;
        assert_eq!((hit.x, hit.y), (20.0, 10.0));
        assert_eq!(hit.x + hit.width, 580.0);
        assert_eq!(frame.candidate_hits[1].1.width, hit.width);
        assert!(frame.commands.iter().any(|c| matches!(c, DrawCommand::FillRoundedRect { rect, color, .. } if *rect == hit && *color == style.colors.highlight)));
        let label = frame
            .commands
            .iter()
            .find_map(|c| match c {
                DrawCommand::Text { value, origin, .. } if value == "1." => Some(origin),
                _ => None,
            })
            .unwrap();
        assert_eq!(label.0 - hit.x, 8.0);
        assert_eq!(label.1 - hit.y, 6.0);
        assert_eq!(
            frame.candidate_hits[1].1.y - (hit.y + hit.height),
            style.candidate_spacing
        );
        style.layout_settings.hilite_padding_y = 12.0;
        let padded =
            compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        assert!((padded.candidate_hits[0].1.height - hit.height - 12.0).abs() < 0.01);
    }

    #[test]
    fn different_font_sizes_align_and_vertical_comments_share_column() {
        let mut input = context();
        input.candidates[0].text = "短".into();
        let mut style = CompositionStyle {
            label_font_size: 10.0,
            comment_font_size: 12.0,
            ..CompositionStyle::default()
        };
        let centered =
            compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        let positions = |frame: &Frame, text: &str| {
            frame
                .commands
                .iter()
                .filter_map(|c| match c {
                    DrawCommand::Text { value, origin, .. } if value == text => Some(*origin),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let comments = positions(&centered, "hello");
        assert_eq!(comments[0].0, comments[1].0);
        assert!(positions(&centered, "1.")[0].1 > positions(&centered, "短")[0].1);
        style.layout_settings.align_type = super::super::settings::Alignment::Top;
        let auto = compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        assert_eq!(positions(&auto, "1."), positions(&centered, "1."));
        style.layout_settings.linespacing = 140;
        style.layout_settings.baseline = 96;
        let top = compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
        assert_eq!(positions(&top, "1.")[0].1, positions(&top, "短")[0].1);
    }

    #[test]
    fn stacked_candidates_keep_equal_single_rows_and_align_multiline_first_baselines() {
        let mut input = context();
        input.preedit = Text::default();
        input.candidates[0].comment.clear();
        input.candidates[2].text = "上\n下".into();
        input.highlighted = 1;
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::VerticalFullscreen,
        ] {
            let style = CompositionStyle {
                layout,
                label_font_size: 10.0,
                comment_font_size: 23.0,
                ..Default::default()
            };
            let frame =
                compose_measured(&input, &InputStatus::default(), &style, test_measure).unwrap();
            let [(0, a), (1, b), (2, c)] = frame.candidate_hits[..] else {
                panic!("missing rows")
            };
            assert_eq!(a.height, b.height);
            assert!(c.height > b.height);
            assert_eq!((a.x, a.width), (b.x, b.width));
            assert!(frame.commands.iter().any(|cmd| matches!(cmd,
                DrawCommand::FillRoundedRect {rect,color,..} if *rect == b && *color == style.colors.highlight)));
            let mut by_row = [None; 3];
            for cmd in &frame.commands {
                if let DrawCommand::Text {
                    origin, metrics, ..
                } = cmd
                {
                    let (index, hit) = frame
                        .candidate_hits
                        .iter()
                        .find(|(_, r)| origin.1 >= r.y && origin.1 < r.y + r.height)
                        .unwrap();
                    let baseline = origin.1 + metrics.baseline - hit.y;
                    assert!((*by_row[*index].get_or_insert(baseline) - baseline).abs() < 0.001);
                    assert!(origin.1 + metrics.extent.1 <= hit.y + hit.height + 0.001);
                }
            }
            assert!((by_row[0].unwrap() - by_row[1].unwrap()).abs() < 0.001);
            assert!(by_row[2].is_some());
        }
    }

    #[test]
    fn vertical_writing_centers_roles_and_reserves_missing_comments_for_each_column() {
        let mut input = context();
        input.preedit = Text::default();
        input.candidates[0].comment.clear();
        input.candidates[1].label.clear();
        for layout in [
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for wrap in [false, true] {
                for ltr in [false, true] {
                    let mut style = CompositionStyle {
                        layout,
                        label_font_size: 11.0,
                        comment_font_size: 20.0,
                        vertical_text_with_wrap: wrap,
                        vertical_text_left_to_right: ltr,
                        candidate_spacing: 10.0,
                        ..Default::default()
                    };
                    style.layout_settings.align_type = Alignment::Bottom;
                    style.layout_settings.max_height = 200.0;
                    let frame =
                        compose_measured(&input, &InputStatus::default(), &style, test_measure)
                            .unwrap();
                    assert_eq!(frame.candidate_hits.len(), 3);
                    let first = frame.candidate_hits[0].1;
                    assert!(
                        frame
                            .candidate_hits
                            .iter()
                            .all(|(_, h)| (h.width - first.width).abs() < 0.001)
                    );
                    if !layout.is_fullscreen() {
                        assert_eq!(
                            first.width,
                            26.0 + 2.0 * style.layout_settings.hilite_padding_x
                        );
                    }
                    let mut count = 0;
                    for cmd in &frame.commands {
                        if let DrawCommand::Text {
                            origin,
                            metrics,
                            size,
                            ..
                        } = cmd
                        {
                            assert_eq!(metrics.extent.0, (size * 1.30).ceil());
                            let center = origin.0 + metrics.baseline;
                            assert!(frame.candidate_hits.iter().any(|(_, r)| {
                                (center - (r.x + r.width / 2.0)).abs() < 0.001
                                    && origin.1 >= r.y
                                    && origin.1 + metrics.extent.1 <= r.y + r.height + 0.001
                            }));
                            count += 1;
                        }
                    }
                    assert_eq!(count, 7);
                }
            }
        }
    }

    #[test]
    fn vertical_ink_clearance_follows_column_direction_for_preedit_and_candidates() {
        let input = InputContext {
            preedit: Text::new("甲"),
            candidates: ["乙", "丙"]
                .map(|s| Candidate {
                    text: s.into(),
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        for ltr in [false, true] {
            for wrap in [false, true] {
                let mut style = CompositionStyle {
                    layout: CompositionLayout::VerticalText,
                    vertical_text_left_to_right: ltr,
                    vertical_text_with_wrap: wrap,
                    ..Default::default()
                };
                let l = &mut style.layout_settings;
                l.hilite_padding_x = 0.0;
                l.margin_x = 0.0;
                l.max_height = 50.0;
                l.min_width = 0.0;
                let frame = compose_measured(
                    &input,
                    &InputStatus::default(),
                    &style,
                    |text, f, size, flow| {
                        let mut m = test_measure(text, f, size, flow)?;
                        let (before, after) = match text {
                            "甲" => (2., 10.),
                            "乙" => (8., 6.),
                            _ => (11., 3.),
                        };
                        (m.overhang.left, m.overhang.right) = if ltr {
                            (before, after)
                        } else {
                            (after, before)
                        };
                        Ok::<_, std::convert::Infallible>(m)
                    },
                )
                .unwrap();
                let [(0, a), (1, b)] = frame.candidate_hits[..] else {
                    panic!("missing columns")
                };
                assert_eq!(a.width, 21.0);
                assert_eq!(frame.size.0, 2.0 + 3.0 * 21.0 + 18.0 + 17.0 + 3.0);
                let logical_x = |r: Rect| {
                    if ltr {
                        r.x
                    } else {
                        frame.size.0 - r.x - r.width
                    }
                };
                assert_eq!(logical_x(a), 2.0 + 21.0 + 18.0);
                assert_eq!(logical_x(b) - logical_x(a), 21.0 + 17.0);
            }
        }
    }
}
