//! Shared Windows candidate-window placement and legacy sticky-anchor state.
use crate::protocol::model::Rect;

const POINT_ANCHOR_OFFSET: f32 = 20.0;

pub(super) fn insert_after() -> Option<windows::Win32::Foundation::HWND> {
    #[cfg(feature = "settings-ui")]
    if super::preview::embedded() {
        return None;
    }
    Some(windows::Win32::UI::WindowsAndMessaging::HWND_TOPMOST)
}

pub(crate) fn place_position(
    position: crate::protocol::model::PanelPosition,
    anchor: Rect,
    size: (f32, f32),
    work: Rect,
    above: Option<bool>,
) -> (i32, i32) {
    use crate::protocol::model::PanelPosition::*;
    if position == Follow {
        return place(anchor, size, work, above);
    }
    let available_x = (work.width - size.0).max(0.0);
    let available_y = (work.height - size.1).max(0.0);
    let x = match position {
        TopLeft | BottomLeft => 0.0,
        TopRight | BottomRight => available_x,
        _ => available_x / 2.0,
    };
    let y = match position {
        TopLeft | TopCenter | TopRight => 0.0,
        BottomLeft | BottomCenter | BottomRight => available_y,
        _ => available_y / 2.0,
    };
    ((work.x + x) as i32, (work.y + y) as i32)
}

/// Sticky tracks the input anchor, never the already placed candidate window.
/// Coordinates and the legacy 50px release threshold are physical pixels.
#[derive(Clone, Default)]
pub(crate) struct Sticky {
    previous: Option<(Rect, Rect, f32)>,
    above: bool,
}

impl Sticky {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn update(
        &mut self,
        anchor: Rect,
        height: f32,
        work: Rect,
        scale: f32,
        active: bool,
    ) -> bool {
        let reset = self.previous.is_some_and(|(old, old_work, old_scale)| {
            (anchor.x - old.x).abs() > 50.0
                || ((anchor.y + anchor.height) - (old.y + old.height)).abs() > 50.0
                || (anchor.height > 0.0) != (old.height > 0.0)
                || old_work != work
                || old_scale != scale
        });
        if !active || reset {
            self.reset();
        }
        let above = self.above || flips_above(anchor, height, work.y + work.height);
        if active {
            self.above = above;
            self.previous = Some((anchor, work, scale));
        }
        above
    }
}

pub(super) fn flips_above(anchor: Rect, height: f32, work_bottom: f32) -> bool {
    let below = anchor.y
        + if anchor.height > 0.0 {
            anchor.height
        } else {
            POINT_ANCHOR_OFFSET
        };
    below + height > work_bottom
}

pub(super) fn place(anchor: Rect, size: (f32, f32), work: Rect, above: Option<bool>) -> (i32, i32) {
    let max_x = (work.x + work.width - size.0).max(work.x);
    let max_y = (work.y + work.height - size.1).max(work.y);
    let below = anchor.y
        + if anchor.height > 0.0 {
            anchor.height
        } else {
            POINT_ANCHOR_OFFSET
        };
    let y = if above.unwrap_or_else(|| flips_above(anchor, size.1, work.y + work.height)) {
        anchor.y - size.1
    } else {
        below
    };
    (
        anchor.x.clamp(work.x, max_x) as i32,
        y.clamp(work.y, max_y) as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_positions_use_current_surface_dimensions_on_negative_monitor_and_do_not_follow_caret()
    {
        use crate::protocol::model::PanelPosition::*;
        let work = rect(-1600.0, -200.0, 1200.0, 900.0);
        for (position, expected) in [
            (TopLeft, (-1600, -200)),
            (TopCenter, (-1100, -200)),
            (TopRight, (-600, -200)),
            (Center, (-1100, 200)),
            (BottomLeft, (-1600, 600)),
            (BottomCenter, (-1100, 600)),
            (BottomRight, (-600, 600)),
        ] {
            assert_eq!(
                place_position(
                    position,
                    rect(99.0, 99.0, 0.0, 0.0),
                    (200.0, 100.0),
                    work,
                    Some(true)
                ),
                expected
            );
            assert_eq!(
                place_position(position, Rect::default(), (1400.0, 1000.0), work, None),
                (-1600, -200)
            );
        }
        assert_eq!(
            place_position(Center, Rect::default(), (400.0, 200.0), work, None),
            (-1200, 150)
        );
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn sticky_survives_height_changes_and_small_motion_but_releases_past_50_physical_pixels() {
        let work = rect(-1920.0, -200.0, 1920.0, 1040.0);
        let anchor = rect(-500.0, 700.0, 1.0, 20.0);
        let mut sticky = Sticky::default();
        assert!(sticky.update(anchor, 200.0, work, 1.5, true));
        assert!(!flips_above(anchor, 40.0, work.y + work.height));
        assert!(sticky.update(anchor, 40.0, work, 1.5, true));
        assert_eq!(place(anchor, (200.0, 40.0), work, Some(true)), (-500, 660));
        let small = rect(-450.0, 650.0, 1.0, 20.0);
        assert!(sticky.update(small, 40.0, work, 1.5, true));
        let moved = rect(-399.0, 650.0, 1.0, 20.0);
        assert!(!sticky.update(moved, 40.0, work, 1.5, true));
        assert!(sticky.update(anchor, 200.0, work, 1.5, true));
        assert!(!sticky.update(rect(-500.0, 649.0, 1.0, 20.0), 40.0, work, 1.5, true));
    }

    #[test]
    fn sticky_releases_on_candidate_loss_work_area_dpi_and_anchor_kind_changes() {
        let work = rect(0.0, 0.0, 1000.0, 800.0);
        let anchor = rect(200.0, 700.0, 1.0, 20.0);
        for cause in 0..5 {
            let mut sticky = Sticky::default();
            assert!(sticky.update(anchor, 200.0, work, 1.0, true));
            let (next_anchor, next_work, scale, active) = match cause {
                0 => (anchor, work, 1.0, false),
                1 => (anchor, rect(0.0, 0.0, 1000.0, 900.0), 1.0, true),
                2 => (anchor, work, 1.5, true),
                3 => (rect(200.0, 700.0, 0.0, 0.0), work, 1.0, true),
                _ => {
                    sticky.reset();
                    (anchor, work, 1.0, true)
                }
            };
            assert!(!sticky.update(next_anchor, 40.0, next_work, scale, active));
            if !active {
                // An AUX-only panel can still flip, but cannot latch the next
                // candidate list into that placement.
                assert!(sticky.update(anchor, 200.0, work, 1.0, false));
                assert!(!sticky.update(anchor, 40.0, work, 1.0, true));
            }
        }
    }

    #[test]
    fn follows_caret_bottom_and_flips_above_at_work_area_edge() {
        let work = rect(0.0, 0.0, 1920.0, 1040.0);
        assert_eq!(
            place(rect(400.0, 300.0, 1.0, 20.0), (240.0, 160.0), work, None),
            (400, 320)
        );
        assert_eq!(
            place(rect(1900.0, 1000.0, 1.0, 20.0), (240.0, 160.0), work, None),
            (1680, 840)
        );
        assert_eq!(
            place(rect(400.0, 300.0, 0.0, 0.0), (240.0, 160.0), work, None),
            (400, 320)
        );
    }

    #[test]
    fn negative_monitor_coordinates_and_oversized_windows_are_supported() {
        let work = rect(-1920.0, -200.0, 1920.0, 1040.0);
        assert_eq!(
            place(rect(-10.0, 800.0, 1.0, 20.0), (240.0, 160.0), work, None),
            (-240, 640)
        );
        assert_eq!(
            place(rect(-1000.0, 0.0, 1.0, 20.0), (2500.0, 1500.0), work, None),
            (-1920, -200)
        );
    }
}
