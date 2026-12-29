//! WeaselUI StandardLayout/HorizontalLayout/VHorizontalLayout corner rules.
//! Geometry is in the layout's left-to-right coordinates; the final transform
//! mirrors both rectangles and corner masks for right-to-left vertical text.
use super::CompositionStyle;
use crate::ui::render::{CornerStyle, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RoundInfo {
    pub corners: [bool; 4], // TL, TR, BR, BL
    pub hemispherical: bool,
}

impl Default for RoundInfo {
    fn default() -> Self {
        Self {
            corners: [true; 4],
            hemispherical: false,
        }
    }
}

fn over(rect: Rect, panel: Rect, inner: f32, outer: f32, curve: CornerStyle) -> bool {
    if rect.x <= panel.x
        || rect.y <= panel.y
        || rect.x + rect.width >= panel.x + panel.width
        || rect.y + rect.height >= panel.y + panel.height
    {
        return true;
    }
    let radius = outer
        .min(panel.width / 2.0)
        .min(panel.height / 2.0)
        .max(0.0);
    let inside = |x: f32, y: f32| {
        if radius == 0.0 {
            return true;
        }
        let u = (x - panel.x).min(panel.x + panel.width - x) / radius;
        let v = (y - panel.y).min(panel.y + panel.height - y) / radius;
        if u >= 1.0 || v >= 1.0 {
            return true;
        }
        if curve == CornerStyle::Circular {
            return (1.0 - u).powi(2) + (1.0 - v).powi(2) <= 1.0;
        }
        // Invert the monotone cubic's x coordinate, then test its y boundary.
        let q = if curve == CornerStyle::Legacy {
            0.382
        } else {
            0.42
        };
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..20 {
            let t = (lo + hi) / 2.0;
            let bx = 3.0 * q * (1.0 - t) * t * t + t * t * t;
            if bx < u {
                lo = t;
            } else {
                hi = t;
            }
        }
        let t = (lo + hi) / 2.0;
        let s = 1.0 - t;
        v >= s * s * s + 3.0 * q * s * s * t
    };
    let d = inner * (std::f32::consts::SQRT_2 - 1.0);
    ![
        (rect.x + d, rect.y + d),
        (rect.x + rect.width - d, rect.y + d),
        (rect.x + rect.width - d, rect.y + rect.height - d),
        (rect.x + d, rect.y + rect.height - d),
    ]
    .into_iter()
    .all(|(x, y)| inside(x, y))
}

pub(super) fn prepare(
    style: &CompositionStyle,
    size: (f32, f32),
    header: Option<Rect>,
    candidates: &[(usize, Rect)],
) -> (RoundInfo, Vec<RoundInfo>) {
    let l = &style.layout_settings;
    let panel = Rect {
        x: 1.0,
        y: 1.0,
        width: (size.0 - 2.0).max(0.0),
        height: (size.1 - 2.0).max(0.0),
    };
    let exceeds = |rect| {
        over(
            rect,
            panel,
            l.hilited_corner_radius,
            l.corner_radius,
            style.corner_style,
        )
    };
    let text_hemi = header.is_some_and(exceeds);
    let vertical = style.layout.is_vertical_text();
    let horizontal = matches!(
        style.layout,
        super::CompositionLayout::Horizontal | super::CompositionLayout::HorizontalFullscreen
    );
    let mut text = RoundInfo {
        hemispherical: text_hemi,
        ..Default::default()
    };
    if text_hemi {
        // StandardLayout's text table in clockwise order, mirrored to our
        // initial left-to-right vertical-text coordinate system.
        text.corners = if vertical {
            [true, candidates.is_empty(), false, false]
        } else {
            [true, false, false, candidates.is_empty()]
        };
    }
    let first_hemi = candidates.first().is_some_and(|(_, r)| exceeds(*r));
    let mut result = vec![RoundInfo::default(); candidates.len()];
    if text_hemi || first_hemi {
        for (i, ((_, rect), info)) in candidates.iter().zip(&mut result).enumerate() {
            let last = i + 1 == candidates.len();
            info.hemispherical = exceeds(*rect);
            info.corners = if vertical {
                if candidates.len() == 1 && !style.vertical_text_left_to_right {
                    [true, false, false, true]
                } else if last {
                    [false, true, true, false]
                } else {
                    [false; 4]
                }
            } else if horizontal {
                [false, false, last, i == 0]
            } else {
                [false, false, last, last]
            };
        }
    }
    if horizontal && candidates.len() > 1 {
        let mut rows = vec![0usize; candidates.len()];
        for i in 1..candidates.len() {
            rows[i] = rows[i - 1]
                + usize::from(
                    candidates[i].1.x <= candidates[i - 1].1.x
                        && candidates[i].1.y > candidates[i - 1].1.y,
                );
        }
        let last_row = *rows.last().unwrap();
        if last_row > 0 {
            result[0].corners[3] = !result[0].hemispherical;
            let last = result.len() - 1;
            result[last].corners[1] = !result[last].hemispherical;
            for i in 1..result.len() {
                if result[i].hemispherical && rows[i] == rows[i - 1] + 1 {
                    if rows[i] == last_row {
                        result[i].corners[3] = true;
                    }
                    result[i - 1].corners[1] = !result[i - 1].hemispherical;
                }
            }
        }
    }
    if vertical && style.vertical_text_with_wrap {
        let mut cols = vec![0usize; candidates.len()];
        for i in 1..candidates.len() {
            cols[i] = cols[i - 1]
                + usize::from(
                    candidates[i].1.y <= candidates[i - 1].1.y
                        && candidates[i].1.x > candidates[i - 1].1.x,
                );
        }
        let last_col = cols.last().copied().unwrap_or(0);
        for i in 0..result.len() {
            result[i].hemispherical = first_hemi;
            if !first_hemi {
                continue;
            }
            let c = &mut result[i].corners;
            if cols[i] == last_col {
                c[1] = false;
                c[2] = false;
            }
            if cols[i] == 0 {
                c[0] = false;
                c[3] = false;
            }
            if i == 0 {
                c[0] = false;
                if last_col == 0 {
                    c[1] = true;
                }
            }
            if i + 1 == candidates.len() {
                c[2] = true;
                if last_col == 0 {
                    c[3] = false;
                }
            }
            if cols[i] == last_col && last_col > 0 && i > 0 && cols[i - 1] == last_col - 1 {
                c[1] = true;
            }
            if cols[i] == 0 && last_col > 0 && i + 1 < candidates.len() && cols[i + 1] == 1 {
                c[3] = false;
            }
        }
    }
    (text, result)
}

#[cfg(test)]
mod tests {
    use super::super::CompositionLayout;
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn vertical_first_middle_last_and_isolated_rounding_match_weasel_tables() {
        let style = CompositionStyle::default();
        let rows = [
            (0, rect(0.0, 20.0, 100.0, 20.0)),
            (1, rect(0.0, 40.0, 100.0, 20.0)),
            (2, rect(0.0, 60.0, 100.0, 20.0)),
        ];
        let (text, candidates) = prepare(
            &style,
            (100.0, 80.0),
            Some(rect(0.0, 0.0, 100.0, 20.0)),
            &rows,
        );
        assert_eq!(text.corners, [true, false, false, false]);
        assert_eq!(
            candidates.iter().map(|c| c.corners).collect::<Vec<_>>(),
            [[false; 4], [false; 4], [false, false, true, true]]
        );
        assert!(candidates.iter().all(|c| c.hemispherical));
        let (_, isolated) = prepare(
            &style,
            (100.0, 80.0),
            None,
            &[(0, rect(20.0, 20.0, 60.0, 40.0))],
        );
        assert_eq!(isolated, [RoundInfo::default()]);
    }

    #[test]
    fn wrapping_rows_and_columns_preserve_only_outer_corners() {
        let mut style = CompositionStyle::default();
        style.layout = CompositionLayout::Horizontal;
        let rows = [
            (0, rect(0.0, 20.0, 50.0, 20.0)),
            (1, rect(50.0, 20.0, 50.0, 20.0)),
            (2, rect(0.0, 40.0, 50.0, 20.0)),
            (3, rect(50.0, 40.0, 50.0, 20.0)),
        ];
        let (_, info) = prepare(&style, (100.0, 60.0), None, &rows);
        assert_eq!(
            info.iter().map(|c| c.corners).collect::<Vec<_>>(),
            [
                [false; 4],
                [false; 4],
                [false, false, false, true],
                [false, false, true, false]
            ]
        );
        style.layout = CompositionLayout::VerticalText;
        style.vertical_text_with_wrap = true;
        let cols = [
            (0, rect(20.0, 0.0, 20.0, 50.0)),
            (1, rect(20.0, 50.0, 20.0, 50.0)),
            (2, rect(40.0, 0.0, 20.0, 50.0)),
            (3, rect(40.0, 50.0, 20.0, 50.0)),
        ];
        for ltr in [false, true] {
            style.vertical_text_left_to_right = ltr;
            let (_, info) = prepare(&style, (60.0, 100.0), None, &cols);
            assert_eq!(
                info.iter().map(|c| c.corners).collect::<Vec<_>>(),
                [
                    [false; 4],
                    [false; 4],
                    [false, true, false, false],
                    [false, false, true, false]
                ]
            );
        }
    }
}
