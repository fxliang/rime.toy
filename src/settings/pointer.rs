//! Native title dragging, fixed-window bounds and current wheel coordinates.
use std::cell::Cell;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const SUBCLASS: usize = 0x52545748;
thread_local! {
    static TITLE: Cell<Option<(i32, i32, i32, i32)>> = const { Cell::new(None) };
}

pub(super) fn title_rect(rect: cpui::Rect, right: f32, scale: f32) {
    TITLE.set(Some((
        (rect.x * scale) as i32,
        (rect.y * scale) as i32,
        (right * scale) as i32,
        ((rect.y + rect.h) * scale) as i32,
    )));
}

pub(super) fn install(hwnd: HWND) -> windows::core::Result<()> {
    unsafe {
        SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS, 0).ok()?;
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        SetWindowLongW(
            hwnd,
            GWL_STYLE,
            (style & !(WS_THICKFRAME.0 | WS_MAXIMIZEBOX.0)) as i32,
        );
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
    }
    fit_work_area(hwnd, true)
}

/// Only adapt to a screen/work-area change. User moves retain the same size
/// unless it no longer fits; ordinary input does not reposition the window.
fn fit_work_area(hwnd: HWND, center: bool) -> windows::core::Result<()> {
    unsafe {
        let mut rect = windows::Win32::Foundation::RECT::default();
        GetWindowRect(hwnd, &mut rect)?;
        let anchor = (!center).then_some(crate::Rect {
            x: rect.left as f32,
            y: rect.top as f32,
            width: (rect.right - rect.left) as f32,
            height: (rect.bottom - rect.top) as f32,
        });
        let environment = crate::ui::environment::query(anchor)?;
        let area = environment.work_area;
        let margin = 16.min((area.width.min(area.height) as i32 / 4).max(0));
        let left = area.x as i32 + margin;
        let top = area.y as i32 + margin;
        let right = (area.x + area.width) as i32 - margin;
        let bottom = (area.y + area.height) as i32 - margin;
        let width = (rect.right - rect.left).min((right - left).max(1));
        let height = (rect.bottom - rect.top).min((bottom - top).max(1));
        let x = if center {
            left + (right - left - width) / 2
        } else {
            rect.left.clamp(left, right - width)
        };
        let y = if center {
            top + (bottom - top - height) / 2
        } else {
            rect.top.clamp(top, bottom - height)
        };
        if rect.left != x
            || rect.top != y
            || rect.right - rect.left != width
            || rect.bottom - rect.top != height
        {
            SetWindowPos(
                hwnd,
                None,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
        }
    }
    Ok(())
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if message == WM_STYLECHANGING && wparam.0 as isize == GWL_STYLE.0 as isize {
            // winit can reapply its cached style on theme/focus changes.
            let style = &mut *(lparam.0 as *mut STYLESTRUCT);
            style.styleNew &= !(WS_THICKFRAME.0 | WS_MAXIMIZEBOX.0);
        }
        if message == WM_SYSCOMMAND && matches!(wparam.0 as u32 & 0xfff0, SC_MAXIMIZE | SC_SIZE) {
            return LRESULT(0);
        }
        if message == WM_NCLBUTTONDBLCLK && wparam.0 == HTCAPTION as usize {
            return LRESULT(0);
        }
        if matches!(
            message,
            WM_EXITSIZEMOVE | WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE
        ) {
            let result = DefSubclassProc(hwnd, message, wparam, lparam);
            if !IsIconic(hwnd).as_bool() {
                let _ = fit_work_area(hwnd, false);
            }
            return result;
        }
        if message == WM_NCHITTEST {
            let mut point = POINT {
                x: lparam.0 as u16 as i16 as i32,
                y: (lparam.0 >> 16) as u16 as i16 as i32,
            };
            if ScreenToClient(hwnd, &mut point).as_bool()
                && TITLE.get().is_some_and(|(l, t, r, b)| {
                    point.x >= l && point.x < r && point.y >= t && point.y < b
                })
            {
                return LRESULT(HTCAPTION as isize);
            }
        }
        if matches!(message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
            let mut point = POINT {
                x: lparam.0 as u16 as i16 as i32,
                y: (lparam.0 >> 16) as u16 as i16 as i32,
            };
            if ScreenToClient(hwnd, &mut point).as_bool() {
                let position =
                    LPARAM(((point.x as u16 as u32) | ((point.y as u16 as u32) << 16)) as isize);
                // Feed winit the event's client position before its wheel
                // handler; CPUI otherwise uses the preceding pointer position.
                // No OS cursor movement, duplicate wheel or input injection.
                DefSubclassProc(hwnd, WM_MOUSEMOVE, WPARAM(wparam.0 & 0xffff), position);
            }
        } else if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(window_proc), SUBCLASS);
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}
