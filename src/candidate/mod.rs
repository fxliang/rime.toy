//! Candidate UI process event loop. No engine or text injection.
mod backend;
use crate::startup::{self, measure};
use crate::transport::named_pipe::PipeViewPort;
use crate::ui::{PointerEvent, UiAction, UiBackend, UiSession, UiSessionError};
use std::cell::RefCell;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_MODEL: u32 = WM_APP + 2;
const WM_THEME: u32 = WM_APP + 3;
const WM_POINTER: u32 = WM_APP + 4;
const WM_CAPTURE: u32 = WM_APP + 5;
const WM_REPAINT: u32 = WM_APP + 6;
thread_local! { static PRESS_TIMER: RefCell<usize> = const { RefCell::new(0) }; }
struct CaptureClick {
    revision: u64,
    presentation_id: u64,
    rect: crate::protocol::model::Rect,
    origin: (f32, f32),
    action: Option<UiAction>,
}
type Session = UiSession<PipeViewPort, backend::Backend>;
thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static BUTTON_DOWN: RefCell<bool> = const { RefCell::new(false) };
    static POINTER: RefCell<Option<(i32, i32)>> = const { RefCell::new(None) };
    static CAPTURE_CLICK: RefCell<Option<CaptureClick>> = const { RefCell::new(None) };
}

/// Queue a native candidate-window mouse move for the UI thread. Hover input
/// should not depend on the global low-level hook or block that hook on IPC.
pub(crate) fn queue_pointer(x: i32, y: i32) {
    let post = POINTER.with(|point| point.replace(Some((x, y))).is_none());
    if post
        && unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_POINTER, WPARAM(0), LPARAM(0)) }
            .is_err()
    {
        POINTER.with(|point| point.borrow_mut().take());
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    startup::initialize("ui");
    let result = run_inner();
    if let Err(error) = &result {
        startup::event(format_args!("UI ERROR {error}"));
    }
    startup::event("UI EXIT");
    result
}

fn run_inner() -> Result<(), Box<dyn std::error::Error>> {
    let _ = measure("ui.dpi", || unsafe {
        windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
    });
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 4 || args[0] != "--pipe" || args[2] != "--parent" {
        return Err("UI must be launched by the application host".into());
    }
    let parent: u32 = args[3].parse()?;
    startup::event(format_args!("UI parent_pid={parent}"));
    let mut message = MSG::default();
    // 在 COM 初始化与 IPC worker 启动前建立线程消息队列。
    measure("ui.message_queue", || unsafe {
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
    });
    // 候选窗只呈现图形，不使用要求 STA 的 OLE 功能；图形资源仍由本线程独占。
    startup::event("UI COM model=MTA");
    measure("ui.com", || unsafe {
        let result = CoInitializeEx(None, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE);
        startup::event(format_args!(
            "UI COM returned HRESULT=0x{:08X}",
            result.0 as u32
        ));
        result.ok()
    })?;
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            SESSION.with(|session| session.borrow_mut().take());
            unsafe {
                CoUninitialize();
            }
        }
    }
    let _cleanup = Cleanup;
    let link = measure("ui.pipe.worker", || {
        PipeViewPort::connect(
            args[1].clone(),
            parent,
            unsafe { GetCurrentThreadId() },
            WM_MODEL,
        )
    })?;
    let executable = std::env::current_exe()?;
    startup::event(format_args!("UI EXECUTABLE {}", executable.display()));
    let config_path = executable
        .parent()
        .ok_or("UI directory unavailable")?
        .join("rime.toy.ui.toml");
    let view = measure("ui.graphics.initialize", || {
        backend::Backend::load(&config_path)
    })?;
    startup::event(format_args!("UI BACKEND {}", view.name()));
    startup::event("UI GRAPHICS READY");
    SESSION.with(|session| *session.borrow_mut() = Some(UiSession::new(link, view)));
    let module = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None)? };
    let hook = measure("ui.mouse_hook", || unsafe {
        SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), Some(HINSTANCE(module.0)), 0)
    })?;
    struct Hook(HHOOK);
    impl Drop for Hook {
        fn drop(&mut self) {
            let _ = unsafe { UnhookWindowsHookEx(self.0) };
        }
    }
    let _hook = Hook(hook);
    startup::event("UI MESSAGE LOOP READY (waiting for model)");
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 == 0 {
            break;
        }
        if result.0 < 0 {
            return Err(windows::core::Error::from_thread().into());
        }
        if message.hwnd.is_invalid()
            && message.message == WM_TIMER
            && PRESS_TIMER
                .with(|timer| *timer.borrow() == message.wParam.0 && message.wParam.0 != 0)
        {
            let _ = unsafe { KillTimer(None, message.wParam.0) };
            PRESS_TIMER.with(|timer| *timer.borrow_mut() = 0);
            SESSION.with(|session| {
                if let Some(session) = session.borrow_mut().as_mut() {
                    session.ui_mut().request_repaint();
                    let _ = session.flush_ui();
                }
            });
        } else if message.hwnd.is_invalid() && message.message == WM_REPAINT {
            SESSION.with(|session| {
                if let Some(session) = session.borrow_mut().as_mut() {
                    session.ui_mut().request_repaint();
                    if let Err(error) = session.flush_ui() {
                        startup::event(format_args!("UI repaint failed: {error:?}"));
                    }
                }
            });
        } else if message.hwnd.is_invalid() && message.message == WM_MODEL {
            SESSION.with(|session| {
                let mut session = session.borrow_mut();
                let session = session.as_mut().unwrap();
                match session.try_control_request() {
                    Ok(Some(request)) => {
                        startup::event(format_args!(
                            "UI CONTROL REQUEST id={} action={} backend={}",
                            request.request_id, request.action, request.backend
                        ));
                        let response = session
                            .ui_mut()
                            .backend_mut()
                            .control(request, &config_path);
                        if response.success {
                            session.ui_mut().mark_dirty();
                            CAPTURE_CLICK.with(|click| click.borrow_mut().take());
                        }
                        startup::event(format_args!(
                            "UI CONTROL RESPONSE id={} success={} backend={}",
                            response.request_id, response.success, response.backend
                        ));
                        if let Err(error) = session.send_control_response(response) {
                            startup::event(format_args!("UI CONTROL RESPONSE ERROR {error}"));
                        }
                    }
                    Ok(None) => {}
                    Err(error) => startup::event(format_args!("UI CONTROL REQUEST ERROR {error}")),
                }
                match session.take_config_reload() {
                    Ok(true) => match session.ui_mut().backend_mut().reload_config(&config_path) {
                        Ok(()) => {
                            session.ui_mut().mark_dirty();
                            CAPTURE_CLICK.with(|click| click.borrow_mut().take());
                            startup::event("UI CONFIG RELOADED");
                        }
                        Err(error) => startup::event(format_args!(
                            "UI CONFIG RELOAD REJECTED (previous style retained): {error}"
                        )),
                    },
                    Ok(false) => {}
                    Err(error) => {
                        startup::event(format_args!("UI CONFIG RELOAD LINK ERROR {error}"))
                    }
                }
            });
            let disconnected =
                SESSION.with(
                    |session| match session.borrow_mut().as_mut().unwrap().flush_ui() {
                        Ok(()) => false,
                        Err(UiSessionError::Link(_)) => true,
                        Err(UiSessionError::View(error)) => {
                            eprintln!("candidate rendering: {error}");
                            false
                        }
                    },
                );
            if disconnected {
                break;
            }
        } else if message.hwnd.is_invalid() && message.message == WM_CAPTURE {
            let click = CAPTURE_CLICK.with(|click| click.borrow_mut().take());
            if let Some(click) = click {
                SESSION.with(|session| {
                    if let Ok(mut session) = session.try_borrow_mut()
                        && let Some(session) = session.as_mut()
                        && session.ui().model().revision == click.revision
                        && session.ui().backend().presentation_id() == click.presentation_id
                        && session.ui().backend().window_origin() == click.origin
                    {
                        if let Err(error) = session.ui().backend().capture_to_clipboard(click.rect)
                        {
                            startup::event(format_args!("UI click capture failed: {error}"));
                        }
                        // Capture is additional to selection/paging. Even if the
                        // clipboard is busy, keep the original click behavior.
                        if let Some(action) = click.action {
                            if let Err(error) = session.dispatch_action(action) {
                                startup::event(format_args!(
                                    "UI capture click action failed: {error}"
                                ));
                            }
                        }
                        // Dispatch against the captured revision before reading
                        // another model. A repaint must never retarget the click.
                        session.ui_mut().mark_dirty();
                        if let Err(error) = session.flush_ui() {
                            startup::event(format_args!("UI capture repaint failed: {error:?}"));
                        }
                    }
                });
            }
        } else if message.hwnd.is_invalid() && message.message == WM_POINTER {
            let point = POINTER.with(|point| point.borrow_mut().take());
            SESSION.with(|session| {
                if let Ok(mut session) = session.try_borrow_mut()
                    && let Some(session) = session.as_mut()
                {
                    if let Some((x, y)) = point
                        && let Err(error) = session.handle_pointer(PointerEvent::Move { x, y })
                    {
                        startup::event(format_args!("UI pointer failed: {error}"));
                    }
                    if let Err(error) = session.flush_ui() {
                        startup::event(format_args!("UI pointer repaint failed: {error:?}"));
                    }
                }
            });
        } else if message.hwnd.is_invalid() && message.message == WM_THEME {
            SESSION.with(|session| {
                if let Ok(mut session) = session.try_borrow_mut()
                    && let Some(session) = session.as_mut()
                {
                    let dark = crate::ui::backends::legacy::apps_use_dark_mode();
                    if session.ui_mut().backend_mut().set_dark_mode(dark) {
                        session.ui_mut().mark_dirty();
                        if let Err(error) = session.flush_ui() {
                            startup::event(format_args!("UI theme refresh failed: {error:?}"));
                        }
                    }
                }
            });
        } else {
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code != HC_ACTION as i32 || lparam.0 == 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let mouse = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
    if mouse.flags & LLMHF_INJECTED != 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let consumed = std::panic::catch_unwind(|| {
        let message = wparam.0 as u32;
        if message == WM_MOUSEMOVE {
            // Keep the low-level path as a fallback. Some native candidate
            // windows (notably the composition window) do not consistently
            // receive WM_MOUSEMOVE while remaining no-activate/topmost.
            let post =
                POINTER.with(|point| point.replace(Some((mouse.pt.x, mouse.pt.y))).is_none());
            if post
                && unsafe {
                    PostThreadMessageW(GetCurrentThreadId(), WM_POINTER, WPARAM(0), LPARAM(0))
                }
                .is_err()
            {
                POINTER.with(|point| point.borrow_mut().take());
            }
            return false;
        }
        let releasing = message == WM_LBUTTONUP;
        let owned_release = releasing && BUTTON_DOWN.with(|down| down.replace(false));
        if releasing && !owned_release {
            return false;
        }
        let event = match message {
            WM_LBUTTONDOWN => PointerEvent::LeftPress {
                x: mouse.pt.x,
                y: mouse.pt.y,
            },
            WM_LBUTTONUP => PointerEvent::LeftRelease {
                x: mouse.pt.x,
                y: mouse.pt.y,
            },
            WM_MOUSEWHEEL => PointerEvent::Wheel {
                x: mouse.pt.x,
                y: mouse.pt.y,
                delta: (mouse.mouseData >> 16) as i16,
            },
            _ => return false,
        };
        let accepted = SESSION.with(|session| {
            let Ok(mut session) = session.try_borrow_mut() else {
                return false;
            };
            let Some(session) = session.as_mut() else {
                return false;
            };
            if let PointerEvent::LeftPress { x, y } = event
                && !session.ui().needs_refresh()
                && let Some(rect) = session.ui().backend().capture_target(x, y)
            {
                // One pending capture is enough; never overwrite the click
                // associated with an already queued message.
                if CAPTURE_CLICK.with(|click| click.borrow().is_some()) {
                    return true;
                }
                let click = CaptureClick {
                    revision: session.ui().model().revision,
                    presentation_id: session.ui().backend().presentation_id(),
                    rect,
                    origin: session.ui().backend().window_origin(),
                    action: session.ui_mut().backend_mut().handle_pointer(event),
                };
                CAPTURE_CLICK.with(|pending| *pending.borrow_mut() = Some(click));
                if unsafe {
                    PostThreadMessageW(GetCurrentThreadId(), WM_CAPTURE, WPARAM(0), LPARAM(0))
                }
                .is_err()
                {
                    CAPTURE_CLICK.with(|click| click.borrow_mut().take());
                    return false;
                }
                return true;
            }
            let accepted = session.handle_pointer(event).unwrap_or(false);
            if session.ui().needs_refresh() {
                let _ = unsafe {
                    PostThreadMessageW(GetCurrentThreadId(), WM_POINTER, WPARAM(0), LPARAM(0))
                };
            }
            accepted
        });
        if accepted && message == WM_LBUTTONDOWN {
            BUTTON_DOWN.with(|down| down.replace(true));
            PRESS_TIMER.with(|timer| {
                let old = *timer.borrow();
                if old != 0 {
                    let _ = unsafe { KillTimer(None, old) };
                }
                *timer.borrow_mut() = unsafe { SetTimer(None, 0, 1000, None) };
            });
        } else if owned_release {
            PRESS_TIMER.with(|timer| {
                let id = timer.replace(0);
                if id != 0 {
                    let _ = unsafe { KillTimer(None, id) };
                }
            });
        }
        accepted || owned_release
    })
    .unwrap_or(false);
    if consumed {
        LRESULT(1)
    } else {
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}
