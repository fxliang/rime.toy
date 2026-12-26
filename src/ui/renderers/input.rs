//! Native candidate-window pointer input, queued for the UI thread.
//!
//! Renderer windows translate their own mouse messages into backend-neutral
//! [`PointerEvent`]s; the shell drains them on its message loop. No global
//! mouse hook is involved, so motion outside the panel never wakes the UI.

use crate::ui::PointerEvent;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, HTCLIENT, MA_NOACTIVATE, PostThreadMessageW, WM_CANCELMODE, WM_CAPTURECHANGED,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST,
};

/// `WinUser.h` value; windows-rs only exports it behind `Win32_UI_Controls`.
const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local! {
    static QUEUE: RefCell<VecDeque<PointerEvent>> = const { RefCell::new(VecDeque::new()) };
    static WAKE: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static CAPTURED: Cell<bool> = const { Cell::new(false) };
}

/// Thread message posted when the queue becomes non-empty.
pub fn set_wake(thread: u32, message: u32) {
    WAKE.with(|wake| wake.set(Some((thread, message))));
}

/// Next queued event in arrival order. Drain fully on each wake message.
pub fn take() -> Option<PointerEvent> {
    QUEUE.with(|queue| queue.borrow_mut().pop_front())
}

pub(crate) fn push(event: PointerEvent) {
    let wake = QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        // Coalesce consecutive moves; ordering against press/release is kept.
        if matches!(event, PointerEvent::Move { .. })
            && let Some(last @ PointerEvent::Move { .. }) = queue.back_mut()
        {
            *last = event;
            return false;
        }
        queue.push_back(event);
        queue.len() == 1
    });
    if wake
        && let Some((thread, message)) = WAKE.with(Cell::get)
        && unsafe { PostThreadMessageW(thread, message, WPARAM(0), LPARAM(0)) }.is_err()
    {
        QUEUE.with(|queue| queue.borrow_mut().clear());
    }
}

fn client_point(lp: LPARAM) -> POINT {
    POINT {
        x: (lp.0 as u32 as u16 as i16) as i32,
        y: ((lp.0 as u32 >> 16) as u16 as i16) as i32,
    }
}

fn screen_point(hwnd: HWND, lp: LPARAM) -> POINT {
    let mut point = client_point(lp);
    let _ = unsafe { ClientToScreen(hwnd, &mut point) };
    point
}

/// Handles mouse messages for a no-activate candidate window. Returns the
/// message result when consumed; other messages go to the default procedure.
///
/// # Safety
/// Must be called from the window procedure of `hwnd` on its owning thread.
pub(crate) unsafe fn handle_message(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    match msg {
        // The STATIC class answers HTTRANSPARENT, which routes input to the
        // window underneath. The panel owns its own pointer input.
        WM_NCHITTEST => Some(LRESULT(HTCLIENT as isize)),
        WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
        WM_MOUSEMOVE => {
            if !TRACKING.with(Cell::get) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                    TRACKING.with(|tracking| tracking.set(true));
                }
            }
            let point = screen_point(hwnd, lp);
            push(PointerEvent::Move {
                x: point.x,
                y: point.y,
            });
            Some(LRESULT(0))
        }
        WM_MOUSELEAVE => {
            TRACKING.with(|tracking| tracking.set(false));
            // A held press keeps its candidate until release or cancel.
            if !CAPTURED.with(Cell::get) {
                push(PointerEvent::Leave);
            }
            Some(LRESULT(0))
        }
        WM_LBUTTONDOWN => {
            CAPTURED.with(|captured| captured.set(true));
            let _ = unsafe { SetCapture(hwnd) };
            let point = screen_point(hwnd, lp);
            push(PointerEvent::LeftPress {
                x: point.x,
                y: point.y,
            });
            Some(LRESULT(0))
        }
        WM_LBUTTONUP => {
            let point = screen_point(hwnd, lp);
            push(PointerEvent::LeftRelease {
                x: point.x,
                y: point.y,
            });
            // Clear before releasing: ReleaseCapture sends WM_CAPTURECHANGED.
            if CAPTURED.with(|captured| captured.replace(false)) && unsafe { GetCapture() } == hwnd
            {
                let _ = unsafe { ReleaseCapture() };
            }
            let local = client_point(lp);
            let mut client = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut client) }.is_ok()
                && (local.x < client.left
                    || local.y < client.top
                    || local.x >= client.right
                    || local.y >= client.bottom)
            {
                push(PointerEvent::Leave);
            }
            Some(LRESULT(0))
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            if CAPTURED.with(|captured| captured.replace(false)) {
                if msg == WM_CANCELMODE && unsafe { GetCapture() } == hwnd {
                    let _ = unsafe { ReleaseCapture() };
                }
                push(PointerEvent::Cancel);
            }
            if msg == WM_CANCELMODE {
                push(PointerEvent::Leave);
            }
            Some(LRESULT(0))
        }
        WM_MOUSEWHEEL => {
            // Wheel coordinates are already in screen space.
            let point = client_point(lp);
            push(PointerEvent::Wheel {
                x: point.x,
                y: point.y,
                delta: (wp.0 >> 16) as u16 as i16,
            });
            Some(LRESULT(0))
        }
        _ => None,
    }
}
