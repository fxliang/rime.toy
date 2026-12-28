//! Native candidate-window pointer input, queued for the UI thread.
//!
//! Renderer windows translate their own mouse messages into backend-neutral
//! [`PointerEvent`]s; the shell drains them on its message loop. No global
//! mouse hook is involved, so motion outside the panel never wakes the UI.

use crate::ui::PointerEvent;
use crate::ui::render::SurfaceId;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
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
    static QUEUE: RefCell<VecDeque<SurfacePointerEvent>> = const { RefCell::new(VecDeque::new()) };
    static WAKE: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
    static TRACKING: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    static CAPTURED: Cell<Option<isize>> = const { Cell::new(None) };
    static SOURCES: RefCell<HashMap<isize, (SurfaceId, u64)>> = RefCell::new(HashMap::new());
    static NEXT_SOURCE: Cell<u64> = const { Cell::new(1) };
}

#[derive(Clone, Copy, Debug)]
pub struct SurfacePointerEvent {
    pub surface: SurfaceId,
    pub event: PointerEvent,
    /// Opaque window-instance identity. Never sent to a script or engine.
    source: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct EventSource {
    surface: SurfaceId,
    source: u64,
}
impl EventSource {
    pub(crate) fn push(self, event: PointerEvent) {
        push_surface(self.surface, self.source, event);
    }
}
pub(crate) fn source(hwnd: HWND) -> Option<EventSource> {
    SOURCES.with(|sources| {
        sources
            .borrow()
            .get(&(hwnd.0 as isize))
            .map(|&(surface, source)| EventSource { surface, source })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destroyed_window_events_and_late_callbacks_cannot_target_reused_surface_or_handle() {
        let hwnd = HWND(0x123456usize as *mut _);
        register_surface(hwnd, SurfaceId::Custom(2));
        let old = source(hwnd).unwrap();
        old.push(PointerEvent::LeftRelease { x: 10, y: 10 });
        unregister_surface(hwnd);
        register_surface(hwnd, SurfaceId::Custom(2));
        old.push(PointerEvent::LeftRelease { x: 10, y: 10 });
        source(hwnd)
            .unwrap()
            .push(PointerEvent::Move { x: 20, y: 20 });
        assert!(matches!(
            take_with_surface().unwrap().event,
            PointerEvent::Move { x: 20, y: 20 }
        ));
        assert!(take_with_surface().is_none());
        unregister_surface(hwnd);
    }
}

pub(crate) fn register_surface(hwnd: HWND, id: SurfaceId) {
    let token = NEXT_SOURCE.with(|next| {
        let token = next.get();
        next.set(
            token
                .checked_add(1)
                .expect("window source identity exhausted"),
        );
        token
    });
    SOURCES.with(|sources| sources.borrow_mut().insert(hwnd.0 as isize, (id, token)));
}

pub(crate) fn unregister_surface(hwnd: HWND) {
    let source = SOURCES.with(|sources| sources.borrow_mut().remove(&(hwnd.0 as isize)));
    if let Some((_, token)) = source {
        QUEUE.with(|queue| queue.borrow_mut().retain(|input| input.source != token));
    }
    TRACKING.with(|tracking| tracking.borrow_mut().remove(&(hwnd.0 as isize)));
    CAPTURED.with(|captured| {
        if captured.get() == Some(hwnd.0 as isize) {
            captured.set(None);
        }
    });
}

/// Thread message posted when the queue becomes non-empty.
pub fn set_wake(thread: u32, message: u32) {
    WAKE.with(|wake| wake.set(Some((thread, message))));
}

/// Next queued event in arrival order. Drain fully on each wake message.
pub fn take() -> Option<PointerEvent> {
    take_with_surface().map(|input| input.event)
}

pub fn take_with_surface() -> Option<SurfacePointerEvent> {
    loop {
        let input = QUEUE.with(|queue| queue.borrow_mut().pop_front())?;
        if SOURCES.with(|sources| {
            sources
                .borrow()
                .values()
                .any(|(_, token)| *token == input.source)
        }) {
            return Some(input);
        }
    }
}

fn push_surface(surface: SurfaceId, source: u64, event: PointerEvent) {
    let wake = QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        // Coalesce consecutive moves; ordering against press/release is kept.
        if matches!(event, PointerEvent::Move { .. })
            && let Some(last) = queue.back_mut()
            && last.surface == surface
            && last.source == source
            && matches!(last.event, PointerEvent::Move { .. })
        {
            last.event = event;
            return false;
        }
        queue.push_back(SurfacePointerEvent {
            surface,
            event,
            source,
        });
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
    let key = hwnd.0 as isize;
    let (surface, source) = SOURCES.with(|sources| sources.borrow().get(&key).copied())?;
    let push = |event| push_surface(surface, source, event);
    match msg {
        // The STATIC class answers HTTRANSPARENT, which routes input to the
        // window underneath. The panel owns its own pointer input.
        WM_NCHITTEST => Some(LRESULT(HTCLIENT as isize)),
        WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
        WM_MOUSEMOVE => {
            if !TRACKING.with(|tracking| tracking.borrow().contains(&key)) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                    TRACKING.with(|tracking| tracking.borrow_mut().insert(key));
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
            TRACKING.with(|tracking| tracking.borrow_mut().remove(&key));
            // A held press keeps its candidate until release or cancel.
            if CAPTURED.with(Cell::get) != Some(key) {
                push(PointerEvent::Leave);
            }
            Some(LRESULT(0))
        }
        WM_LBUTTONDOWN => {
            CAPTURED.with(|captured| captured.set(Some(key)));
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
            if CAPTURED.with(Cell::get) == Some(key) && unsafe { GetCapture() } == hwnd {
                CAPTURED.with(|captured| captured.set(None));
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
            if CAPTURED.with(Cell::get) == Some(key) {
                CAPTURED.with(|captured| captured.set(None));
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
