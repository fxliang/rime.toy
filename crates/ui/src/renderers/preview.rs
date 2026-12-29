//! Settings-thread-only projection into a disabled, clipped child viewport.
//! Backends still compose their normal scenes against the real environment.
use crate::Rect;
use crate::render::{RenderSurface, SceneNode, TextWrapMode};
use std::cell::Cell;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy)]
pub struct Target {
    pub parent: HWND,
    /// Physical client pixels available inside the viewport.
    pub size: (i32, i32),
}

thread_local! {
    static TARGET: Cell<Option<Target>> = const { Cell::new(None) };
    static REPAINT: Cell<bool> = const { Cell::new(false) };
}

pub fn set_target(target: Option<Target>) {
    TARGET.set(target);
    if target.is_none() {
        REPAINT.set(false);
    }
}

/// Settings owns this thread's event loop, so preview paints cannot rely on the
/// candidate process's PostThreadMessage consumer.
pub fn request_repaint() -> bool {
    if !embedded() {
        return false;
    }
    REPAINT.set(true);
    true
}

pub fn take_repaint() -> bool {
    REPAINT.replace(false)
}

pub(crate) fn embedded() -> bool {
    TARGET.get().is_some()
}

pub(crate) fn target() -> Option<Target> {
    TARGET.get()
}

pub(crate) fn attach(hwnd: HWND) -> windows::core::Result<()> {
    let Some(target) = TARGET.get() else {
        return Ok(());
    };
    unsafe {
        if GetParent(hwnd).ok() != Some(target.parent) {
            // No preview window is shown until it is a disabled child. Native
            // clipping then applies even during moves, resize and fullscreen.
            let _ = ShowWindow(hwnd, SW_HIDE);
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            SetWindowLongW(
                hwnd,
                GWL_STYLE,
                ((style & !WS_POPUP.0) | WS_CHILD.0 | WS_DISABLED.0 | WS_CLIPSIBLINGS.0) as i32,
            );
            let extended = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                (extended & !(WS_EX_TOPMOST.0 | WS_EX_APPWINDOW.0)) as i32,
            );
            let _ = SetParent(hwnd, Some(target.parent));
            if GetParent(hwnd).ok() != Some(target.parent) {
                return Err(windows::core::Error::from_thread());
            }
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                1,
                1,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSENDCHANGING,
            );
        }
    }
    Ok(())
}

/// Project the complete surface group at one scale, preserving the relative
/// placement of ABC/Lua/WASM windows rather than stacking individual windows.
pub(crate) fn project(
    mut surfaces: Vec<RenderSurface>,
) -> windows::core::Result<Vec<RenderSurface>> {
    let Some(target) = TARGET.get() else {
        return Ok(surfaces);
    };
    if surfaces.is_empty() {
        return Ok(surfaces);
    }
    let output_scale =
        crate::environment::query(Some(surfaces[0].presentation.input_position))?.scale;
    let mut geometry = Vec::with_capacity(surfaces.len());
    for surface in &surfaces {
        let p = surface.presentation;
        let environment = crate::environment::query(Some(p.input_position))?;
        let scale = p.scale.unwrap_or(environment.scale);
        let size = (p.size.0 * scale, p.size.1 * scale);
        let origin = p.explicit_origin.unwrap_or_else(|| {
            if p.fullscreen {
                (
                    environment.work_area.x as i32,
                    environment.work_area.y as i32,
                )
            } else {
                super::placement::place_position(
                    p.panel_position,
                    p.input_position,
                    size,
                    environment.work_area,
                    p.placement_above,
                )
            }
        });
        geometry.push((origin.0 as f32, origin.1 as f32, size.0, size.1, scale));
    }
    fit(&mut surfaces, &geometry, target.size, output_scale);
    Ok(surfaces)
}

fn fit(
    surfaces: &mut [RenderSurface],
    geometry: &[(f32, f32, f32, f32, f32)],
    size: (i32, i32),
    output_scale: f32,
) {
    let left = geometry.iter().map(|r| r.0).fold(f32::INFINITY, f32::min);
    let top = geometry.iter().map(|r| r.1).fold(f32::INFINITY, f32::min);
    let width = geometry
        .iter()
        .map(|r| r.0 + r.2 - left)
        .fold(1.0, f32::max);
    let height = geometry.iter().map(|r| r.1 + r.3 - top).fold(1.0, f32::max);
    // One-pixel rounding allowance keeps ceil() inside the child viewport.
    let available = ((size.0 - 1).max(1) as f32, (size.1 - 1).max(1) as f32);
    let factor = (available.0 / width).min(available.1 / height).min(1.0);
    let offset = (
        (available.0 - width * factor) / 2.0,
        (available.1 - height * factor) / 2.0,
    );
    for (surface, &(x, y, _, _, scale)) in surfaces.iter_mut().zip(geometry) {
        // Keep the monitor's DPI so XAML and the D2D renderers use the same
        // physical result, including on a 150%/200% settings window.
        let s = factor * scale / output_scale;
        surface.scene.size.width *= s;
        surface.scene.size.height *= s;
        for node in &mut surface.scene.nodes {
            scale_node(node, s);
        }
        surface.scene.hit_regions.clear(); // Preview never handles engine input.
        surface.presentation.size = (surface.scene.size.width, surface.scene.size.height);
        surface.presentation.scale = Some(output_scale);
        surface.presentation.fullscreen = false;
        surface.presentation.explicit_origin = Some((
            (offset.0 + (x - left) * factor).floor() as i32,
            (offset.1 + (y - top) * factor).floor() as i32,
        ));
    }
}

fn scale_rect(rect: &mut Rect, s: f32) {
    rect.x *= s;
    rect.y *= s;
    rect.width *= s;
    rect.height *= s;
}

fn scale_node(node: &mut SceneNode, s: f32) {
    match node {
        SceneNode::RoundedCorners { child, .. } => scale_node(child, s),
        SceneNode::FillRect {
            rect,
            corner_radius,
            ..
        } => {
            scale_rect(rect, s);
            *corner_radius *= s;
        }
        SceneNode::StrokeRect {
            rect,
            corner_radius,
            width,
            ..
        } => {
            scale_rect(rect, s);
            *corner_radius *= s;
            *width *= s;
        }
        SceneNode::StrokeLine {
            start, end, width, ..
        } => {
            start.0 *= s;
            start.1 *= s;
            end.0 *= s;
            end.1 *= s;
            *width *= s;
        }
        SceneNode::Shadow {
            rect,
            blur,
            offset,
            corner_radius,
            ..
        } => {
            scale_rect(rect, s);
            *blur *= s;
            offset.0 *= s;
            offset.1 *= s;
            *corner_radius *= s;
        }
        SceneNode::Text {
            rect,
            font,
            flow,
            line_spacing,
            ..
        } => {
            scale_rect(rect, s);
            font.point_size *= s;
            match &mut flow.wrap {
                TextWrapMode::Character(limit) | TextWrapMode::WholeWord(limit) => *limit *= s,
                TextWrapMode::None => {}
            }
            if let Some(spacing) = line_spacing {
                spacing.height *= s;
                spacing.baseline *= s;
            }
        }
        SceneNode::Image { rect, .. } => scale_rect(rect, s),
        SceneNode::Clip { rect, children } => {
            scale_rect(rect, s);
            for child in children {
                scale_node(child, s);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::*;
    #[test]
    fn fullscreen_and_separated_surfaces_fit_as_one_group_at_each_dpi() {
        for dpi in [1.0, 1.5, 2.0] {
            let mut surfaces: Vec<_> = [SurfaceId::Main, SurfaceId::Custom(1)]
                .into_iter()
                .map(|id| RenderSurface {
                    id,
                    scene: RenderScene {
                        size: Size {
                            width: 1920.0,
                            height: 1080.0,
                        },
                        nodes: vec![SceneNode::Text {
                            rect: Rect {
                                x: 20.0,
                                y: 10.0,
                                width: 100.0,
                                height: 50.0,
                            },
                            text: "sample".into(),
                            font: FontSpec {
                                point_size: 20.0,
                                ..Default::default()
                            },
                            color: Color::TRANSPARENT,
                            flow: TextFlowSpec::default(),
                            line_spacing: Some(TextLineSpacing {
                                height: 25.0,
                                baseline: 20.0,
                            }),
                            caret: None,
                        }],
                        ..Default::default()
                    },
                    presentation: RenderPresentation {
                        fullscreen: true,
                        ..Default::default()
                    },
                })
                .collect();
            let geometry = [
                (-1920.0, -200.0, 1920.0 * dpi, 1080.0 * dpi, dpi),
                (2000.0, 1000.0, 1920.0 * dpi, 1080.0 * dpi, dpi),
            ];
            fit(&mut surfaces, &geometry, (284, 300), dpi);
            let mut original_ratio = None;
            for surface in &surfaces {
                let p = surface.presentation;
                let (x, y) = p.explicit_origin.unwrap();
                assert!(x >= 0 && y >= 0);
                assert!(x + (p.size.0 * dpi).ceil() as i32 <= 284);
                assert!(y + (p.size.1 * dpi).ceil() as i32 <= 300);
                assert!(!p.fullscreen);
                let ratio = surface.scene.size.width / 1920.0;
                if let Some(old) = original_ratio {
                    assert_eq!(ratio, old);
                }
                original_ratio = Some(ratio);
                let SceneNode::Text {
                    rect,
                    font,
                    line_spacing,
                    ..
                } = &surface.scene.nodes[0]
                else {
                    panic!()
                };
                assert!((rect.x - 20.0 * ratio).abs() < 0.001);
                assert!((font.point_size - 20.0 * ratio).abs() < 0.001);
                assert!((line_spacing.unwrap().baseline - 20.0 * ratio).abs() < 0.001);
            }
        }
    }
}
