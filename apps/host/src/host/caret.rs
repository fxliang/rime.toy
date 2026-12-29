//! 文字游标探测；跨进程 accessibility 查询不进入键盘 hook。
// Based on ../rime.toy/src/caret.cpp and Rabbit GetCaretPosEx (MIT).

use super::config::PositionMode;
use crate::protocol::model::Rect;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize,
    SafeArrayGetLBound, SafeArrayGetUBound,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetClassNameW, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, OBJID_CARET,
    PostThreadMessageW,
};
use windows::core::{BOOL, Interface};

const MIN_CARET_HEIGHT: f32 = 12.0;
const MAX_QUERY_AGE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    foreground: usize,
    focus: usize,
    epoch: u64,
}

fn target() -> (Target, Option<Rect>) {
    let foreground = unsafe { GetForegroundWindow() };
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let have_info = unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok();
    let focus = if have_info && !info.hwndFocus.is_invalid() {
        info.hwndFocus
    } else {
        foreground
    };
    let caret = if have_info
        && !info.hwndCaret.is_invalid()
        && info.rcCaret.bottom > info.rcCaret.top
        && info.rcCaret.right >= info.rcCaret.left
    {
        let mut top = POINT {
            x: info.rcCaret.left,
            y: info.rcCaret.top,
        };
        let mut bottom = POINT {
            x: info.rcCaret.right,
            y: info.rcCaret.bottom,
        };
        if unsafe { ClientToScreen(info.hwndCaret, &mut top) }.as_bool()
            && unsafe { ClientToScreen(info.hwndCaret, &mut bottom) }.as_bool()
        {
            Some(Rect {
                x: top.x as f32,
                y: top.y as f32,
                width: (bottom.x - top.x).max(1) as f32,
                height: (bottom.y - top.y).max(1) as f32,
            })
        } else {
            None
        }
    } else {
        None
    };
    (
        Target {
            foreground: foreground.0 as usize,
            focus: focus.0 as usize,
            epoch: super::focus::epoch(),
        },
        caret,
    )
}

fn mouse_rect() -> Option<Rect> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(Rect {
        x: point.x as f32,
        y: point.y as f32,
        width: 0.0,
        height: 0.0,
    })
}

#[derive(Clone, Copy)]
struct Request {
    id: u64,
    target: Target,
    time: Instant,
}

impl Request {
    fn is_current(self, id: u64, current: Target) -> bool {
        self.id == id && self.target == current && self.time.elapsed() <= MAX_QUERY_AGE
    }
}

#[derive(Default)]
struct Mailbox {
    request: Option<Request>,
    result: Option<(Request, Option<Rect>)>,
    stopped: bool,
}

pub(super) struct CaretTracker {
    mode: PositionMode,
    mailbox: Arc<(Mutex<Mailbox>, Condvar)>,
    request_id: u64,
    cached: Option<(Target, Rect, Instant)>,
}

impl CaretTracker {
    pub(super) fn invalidate(&mut self) {
        self.request_id = self.request_id.wrapping_add(1);
        self.cached = None;
        if let Ok(mut state) = self.mailbox.0.lock() {
            state.request = None;
            state.result = None;
        }
    }
    #[cfg(test)]
    pub(super) fn new(mode: PositionMode, thread: u32) -> std::io::Result<Self> {
        Self::with_hook(mode, thread, false)
    }
    pub(super) fn with_hook(
        mode: PositionMode,
        thread: u32,
        use_hook: bool,
    ) -> std::io::Result<Self> {
        let mailbox = Arc::new((Mutex::new(Mailbox::default()), Condvar::new()));
        if mode == PositionMode::Auto {
            let shared = mailbox.clone();
            std::thread::Builder::new()
                .name("caret-query".into())
                .spawn(move || {
                    let Ok(_com) = ComApartment::new() else {
                        return;
                    };
                    // COM 对象只在创建它的 MTA 线程中使用。
                    let automation: Option<IUIAutomation> = unsafe {
                        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
                    };
                    let mut probe = super::caret_hook::Probe::default();
                    loop {
                        let (lock, wake) = &*shared;
                        let request = {
                            let Ok(mut state) = lock.lock() else { return };
                            while state.request.is_none() && !state.stopped {
                                state = match wake.wait(state) {
                                    Ok(state) => state,
                                    Err(_) => return,
                                };
                            }
                            if state.stopped {
                                return;
                            }
                            state.request.take().unwrap()
                        };
                        let rect = if target().0 == request.target {
                            query_accessibility(request.target, automation.as_ref()).or_else(|| {
                                if use_hook
                                    && request.time.elapsed() <= MAX_QUERY_AGE
                                    && target().0 == request.target
                                {
                                    probe.query(HWND(request.target.focus as *mut _))
                                } else {
                                    None
                                }
                            })
                        } else {
                            None
                        };
                        let Ok(mut state) = lock.lock() else { return };
                        if state.stopped {
                            return;
                        }
                        state.result = Some((request, rect));
                        drop(state);
                        if unsafe {
                            PostThreadMessageW(thread, super::WM_CARET_READY, WPARAM(0), LPARAM(0))
                        }
                        .is_err()
                        {
                            return;
                        }
                    }
                })?;
        }
        Ok(Self {
            mode,
            mailbox,
            request_id: 0,
            cached: None,
        })
    }

    /// 在延迟发布 model 时调用，而不是在 low-level keyboard hook 中调用。
    pub(super) fn refresh(&mut self) -> Option<Rect> {
        if self.mode != PositionMode::Auto {
            return mouse_rect();
        }
        let (current, native) = target();
        self.request_id = self.request_id.wrapping_add(1);
        if let Some(rect) = native {
            self.cached = Some((current, rect, Instant::now()));
            return Some(rect);
        }
        let (lock, wake) = &*self.mailbox;
        if let Ok(mut state) = lock.lock() {
            // 只保留最新请求，不积压输入事件。
            state.request = Some(Request {
                id: self.request_id,
                target: current,
                time: Instant::now(),
            });
            wake.notify_one();
        }
        // A known caret for the same target stays valid until the async query
        // replaces it. Falling back to the mouse here would move the candidate
        // window under the pointer (e.g. on hover) and back once the query lands.
        if let Some((cached_target, rect, _)) = self.cached
            && cached_target == current
        {
            return Some(rect);
        }
        self.cached = None;
        mouse_rect()
    }

    pub(super) fn take_result(&mut self) -> Option<Rect> {
        let result = self.mailbox.0.lock().ok()?.result.take()?;
        let (request, rect) = result;
        if !request.is_current(self.request_id, target().0) {
            return None;
        }
        match rect {
            Some(rect) => {
                self.cached = Some((request.target, rect, Instant::now()));
                Some(rect)
            }
            // Keep the known caret instead of jumping to the pointer.
            None if self
                .cached
                .is_some_and(|(target, _, _)| target == request.target) =>
            {
                None
            }
            None => mouse_rect(),
        }
    }
}

impl Drop for CaretTracker {
    fn drop(&mut self) {
        if let Ok(mut state) = self.mailbox.0.lock() {
            state.stopped = true;
            self.mailbox.1.notify_one();
        }
        // 不等待可能被目标应用阻塞的 COM 调用；线程返回后自行释放资源。
    }
}

struct ComApartment;
impl ComApartment {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn query_accessibility(target: Target, automation: Option<&IUIAutomation>) -> Option<Rect> {
    let hwnd = HWND(target.focus as *mut _);
    if hwnd.is_invalid() {
        return None;
    }
    let mut class = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    let class = String::from_utf16_lossy(&class[..length]);
    let uia = || automation.and_then(uia_caret);
    if class.starts_with("Windows.UI") || class.starts_with("Microsoft.UI") {
        uia().or_else(|| msaa_caret(hwnd))
    } else {
        msaa_caret(hwnd).or_else(uia)
    }
}

fn msaa_caret(hwnd: HWND) -> Option<Rect> {
    let mut raw = std::ptr::null_mut();
    unsafe { AccessibleObjectFromWindow(hwnd, OBJID_CARET.0 as u32, &IAccessible::IID, &mut raw) }
        .ok()?;
    if raw.is_null() {
        return None;
    }
    let accessible = unsafe { IAccessible::from_raw(raw) };
    let (mut x, mut y, mut width, mut height) = (0, 0, 0, 0);
    unsafe {
        accessible.accLocation(
            &mut x,
            &mut y,
            &mut width,
            &mut height,
            &VARIANT::from(0i32),
        )
    }
    .ok()?;
    if width < 0 || height <= 0 {
        return None;
    }
    Some(Rect {
        x: x as f32,
        y: y as f32,
        width: width.max(1) as f32,
        height: height as f32,
    })
}

fn uia_caret(automation: &IUIAutomation) -> Option<Rect> {
    unsafe {
        let focused = automation.GetFocusedElement().ok()?;
        if let Ok(text) =
            focused.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
        {
            let mut active = BOOL::default();
            if let Ok(range) = text.GetCaretRange(&mut active)
                && let Some(rect) = range_rect(&range)
            {
                return Some(rect);
            }
        }
        let text: IUIAutomationTextPattern = focused.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let selection = text.GetSelection().ok()?;
        let count = selection.Length().ok()?;
        if count <= 0 {
            return None;
        }
        let range = selection.GetElement(count - 1).ok()?;
        range
            .MoveEndpointByRange(
                TextPatternRangeEndpoint_Start,
                &range,
                TextPatternRangeEndpoint_End,
            )
            .ok()?;
        range_rect(&range)
    }
}

fn range_rect(range: &IUIAutomationTextRange) -> Option<Rect> {
    if let Some(rect) = bounding_rect(range) {
        return Some(rect);
    }
    // 每次扩展使用独立 clone，避免行范围覆盖字符范围。
    for unit in [TextUnit_Character, TextUnit_Line] {
        let expanded = unsafe { range.Clone() }.ok()?;
        if unsafe { expanded.ExpandToEnclosingUnit(unit) }.is_ok()
            && let Some(rect) = bounding_rect(&expanded)
        {
            return Some(rect);
        }
    }
    None
}

struct OwnedArray(*mut SAFEARRAY);
impl Drop for OwnedArray {
    fn drop(&mut self) {
        let _ = unsafe { SafeArrayDestroy(self.0) };
    }
}

fn bounding_rect(range: &IUIAutomationTextRange) -> Option<Rect> {
    let array = OwnedArray(unsafe { range.GetBoundingRectangles() }.ok()?);
    if array.0.is_null()
        || unsafe { SafeArrayGetDim(array.0) } != 1
        || unsafe { SafeArrayGetElemsize(array.0) } != size_of::<f64>() as u32
    {
        return None;
    }
    let lower = unsafe { SafeArrayGetLBound(array.0, 1) }.ok()?;
    let upper = unsafe { SafeArrayGetUBound(array.0, 1) }.ok()?;
    if i64::from(upper) - i64::from(lower) + 1 < 4 {
        return None;
    }
    let mut values = [0.0f64; 4];
    for (offset, value) in values.iter_mut().enumerate() {
        let index = lower.checked_add(offset as i32)?;
        unsafe { SafeArrayGetElement(array.0, &index, (value as *mut f64).cast()) }.ok()?;
    }
    let [x, y, width, height] = values;
    if !values.iter().all(|v| v.is_finite()) || width < 0.0 || height <= 0.0 {
        return None;
    }
    Some(Rect {
        x: x as f32,
        y: y as f32,
        width: 1.0,
        height: (height as f32).max(MIN_CARET_HEIGHT),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_superseded_expired_and_other_focus_results() {
        let target = Target {
            foreground: 1,
            focus: 2,
            epoch: 7,
        };
        let request = Request {
            id: 5,
            target,
            time: Instant::now(),
        };
        assert!(request.is_current(5, target));
        assert!(!request.is_current(6, target));
        assert!(!request.is_current(
            5,
            Target {
                foreground: 3,
                ..target
            }
        ));
        assert!(!request.is_current(5, Target { focus: 4, ..target }));
        assert!(!request.is_current(5, Target { epoch: 8, ..target }));
        let expired = Request {
            time: Instant::now() - MAX_QUERY_AGE - Duration::from_secs(1),
            ..request
        };
        assert!(!expired.is_current(5, target));
    }

    #[test]
    fn invalidating_target_drops_cached_and_queued_geometry() {
        let mut tracker = CaretTracker::new(PositionMode::Mouse, 0).unwrap();
        let target = Target {
            foreground: 1,
            focus: 2,
            epoch: 1,
        };
        let request = Request {
            id: 0,
            target,
            time: Instant::now(),
        };
        tracker.cached = Some((target, Rect::default(), Instant::now()));
        {
            let mut state = tracker.mailbox.0.lock().unwrap();
            state.request = Some(request);
            state.result = Some((request, Some(Rect::default())));
        }
        tracker.invalidate();
        assert!(tracker.cached.is_none());
        let state = tracker.mailbox.0.lock().unwrap();
        assert!(state.request.is_none() && state.result.is_none());
        assert!(!request.is_current(tracker.request_id, target));
    }
}
