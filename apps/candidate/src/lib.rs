//! Candidate UI process event loop. No engine or text injection.
mod reload_echo;
use crate::transport::named_pipe::PipeViewPort;
use crate::ui::{PointerEvent, UiAction, UiBackend, UiSession, UiSessionError};
use rime_toy_platform::{dpi, startup};
use rime_toy_protocol as protocol;
use rime_toy_transport as transport;
use rime_toy_ui_core as ui;
use startup::measure;
use std::cell::RefCell;
use ui::shell::backend_host as backend;
use ui::shell::{WM_REPAINT, WM_THEME, WM_WEB};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_MODEL: u32 = WM_APP + 2;
const WM_POINTER: u32 = WM_APP + 4;
const WM_CAPTURE: u32 = WM_APP + 5;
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
    static CAPTURE_CLICK: RefCell<Option<CaptureClick>> = const { RefCell::new(None) };
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    startup::initialize("ui");
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        // Bootstrap COM in the process entry MTA, as in the existing UI.
        // Rendering runs on a dedicated STA so XAML can own its dispatcher
        // without making process-entry STA initialization block startup.
        measure("ui.bootstrap.com", || unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE).ok()
        })?;
        struct BootstrapCom;
        impl Drop for BootstrapCom {
            fn drop(&mut self) {
                unsafe {
                    CoUninitialize();
                }
            }
        }
        let _com = BootstrapCom;
        std::thread::Builder::new()
            .name("candidate-ui".into())
            .spawn(|| run_inner().map_err(|error| error.to_string()))?
            .join()
            .map_err(|_| "candidate UI thread panicked")?
            .map_err(Into::into)
    })();
    if let Err(error) = &result {
        startup::event(format_args!("UI ERROR {error}"));
    }
    startup::event("UI EXIT");
    result
}

fn run_inner() -> Result<(), Box<dyn std::error::Error>> {
    measure("ui.dpi", crate::dpi::initialize)?;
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
    // WinRT XAML Islands require an STA with a running Windows message loop.
    startup::event("UI COM model=STA");
    measure("ui.com", || unsafe {
        let result = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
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
            crate::ui::renderers::shutdown_xaml_thread();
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
    // Candidate windows handle their own mouse messages; no global hook.
    crate::ui::renderers::input::set_wake(unsafe { GetCurrentThreadId() }, WM_POINTER);
    // STA graphics initialization may pump and consume an early thread wake.
    // Drain the IPC mailbox again once SESSION and the main loop are ready.
    unsafe {
        PostThreadMessageW(GetCurrentThreadId(), WM_MODEL, WPARAM(0), LPARAM(0))?;
    }
    startup::event("UI MESSAGE LOOP READY (waiting for model)");
    let mut reload_echo = reload_echo::ReloadEcho::default();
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
                    if message.wParam.0 == 1 {
                        session.ui_mut().mark_dirty();
                    } else {
                        session.ui_mut().request_repaint();
                    }
                    if let Err(error) = session.flush_ui() {
                        startup::event(format_args!("UI repaint failed: {error:?}"));
                    }
                }
            });
        } else if message.hwnd.is_invalid() && message.message == WM_MODEL {
            SESSION.with(|session| {
                let mut session = session.borrow_mut();
                let session = session.as_mut().unwrap();
                loop {
                    match session.try_control_request() {
                        Ok(Some(request)) => {
                            startup::event(format_args!(
                                "UI CONTROL REQUEST id={} action={} backend={}",
                                request.request_id, request.action, request.backend
                            ));
                            let model = session.ui().model().clone();
                            let writes_config = matches!(
                                request.action.as_str(),
                                "set_active_backend" | "apply_settings"
                            );
                            let response = session.ui_mut().backend_mut().control_with_model(
                                request,
                                &config_path,
                                Some(&model),
                            );
                            if response.success {
                                if writes_config && response.backend.starts_with("web:") {
                                    reload_echo.record(
                                        std::fs::read(&config_path).ok(),
                                        std::time::Instant::now(),
                                    );
                                }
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
                        Ok(None) => break,
                        Err(error) => {
                            startup::event(format_args!("UI CONTROL REQUEST ERROR {error}"));
                            break;
                        }
                    }
                }
                let model = session.ui().model().clone();
                match session.take_config_reload() {
                    Ok(true)
                        if reload_echo.consume(
                            std::fs::read(&config_path).ok().as_deref(),
                            std::time::Instant::now(),
                        ) =>
                    {
                        startup::event("UI CONFIG RELOAD coalesced successful control write")
                    }
                    Ok(true) => match session
                        .ui_mut()
                        .backend_mut()
                        .reload_with_model(&config_path, Some(&model))
                    {
                        Ok(()) => {
                            session.ui_mut().mark_dirty();
                            CAPTURE_CLICK.with(|click| click.borrow_mut().take());
                            startup::event("UI CONFIG RELOADED");
                        }
                        Err(error) => {
                            startup::event(format_args!(
                                "UI CONFIG RELOAD REJECTED (previous style retained): {error}"
                            ));
                            let backend = session.ui().backend().name().into();
                            let _ = session.send_control_response(
                                crate::protocol::view::UiControlResponse {
                                    request_id: 0,
                                    success: false,
                                    backend,
                                    error: Some(error.to_string()),
                                    payload: None,
                                },
                            );
                        }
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
        } else if message.hwnd.is_invalid() && message.message == WM_WEB {
            SESSION.with(|session| {
                if let Some(session) = session.borrow_mut().as_mut() {
                    // Apply any newer IPC model first; stale browser revisions
                    // are then rejected rather than retargeted to the new page.
                    if let Err(error) = session.flush_ui() {
                        startup::event(format_args!("UI web refresh failed: {error:?}"));
                    }
                    match session.ui_mut().backend_mut().drain_web_actions() {
                        Ok(actions) => {
                            for action in actions {
                                if let Err(error) = session.dispatch_action(action) {
                                    startup::event(format_args!("UI web action failed: {error}"));
                                }
                            }
                        }
                        Err(error) => {
                            startup::event(format_args!("UI web failed: {error}"));
                        }
                    }
                }
            });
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
            SESSION.with(|session| {
                if let Ok(mut session) = session.try_borrow_mut()
                    && let Some(session) = session.as_mut()
                {
                    while let Some(input) = crate::ui::renderers::input::take_with_surface() {
                        handle_pointer_event(session, input);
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
        SESSION.with(|session| {
            if let Some(session) = session.borrow_mut().as_mut() {
                let model = session.ui().model().clone();
                match session
                    .ui_mut()
                    .backend_mut()
                    .recover_runtime(&config_path, &model)
                {
                    Ok(true) => {
                        CAPTURE_CLICK.with(|click| click.borrow_mut().take());
                        session.ui_mut().mark_dirty();
                        if let Err(error) = session.flush_ui() {
                            startup::event(format_args!("UI fallback refresh failed: {error:?}"));
                        }
                    }
                    Ok(false) => {}
                    Err(error) => startup::event(format_args!("UI fallback failed: {error}")),
                }
            }
        });
    }
    Ok(())
}

/// Applies one native pointer event from the candidate window. Capture-on-click
/// is deferred to its own message so clipboard work never runs in dispatch.
fn handle_pointer_event(
    session: &mut Session,
    input: crate::ui::renderers::input::SurfacePointerEvent,
) {
    let event = input.event;
    if let PointerEvent::LeftPress { x, y } = event
        && !session.ui().needs_refresh()
        && let Some(rect) = session.ui().backend().capture_target(x, y)
    {
        // One pending capture is enough; never overwrite the click
        // associated with an already queued message.
        if CAPTURE_CLICK.with(|click| click.borrow().is_some()) {
            return;
        }
        let click = CaptureClick {
            revision: session.ui().model().revision,
            presentation_id: session.ui().backend().presentation_id(),
            rect,
            origin: session.ui().backend().window_origin(),
            action: session.ui_mut().backend_mut().handle_pointer(event),
        };
        CAPTURE_CLICK.with(|pending| *pending.borrow_mut() = Some(click));
        if unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_CAPTURE, WPARAM(0), LPARAM(0)) }
            .is_err()
        {
            CAPTURE_CLICK.with(|click| click.borrow_mut().take());
        }
        return;
    }
    if let Err(error) = session.handle_surface_pointer(input.surface, event) {
        startup::event(format_args!("UI pointer failed: {error}"));
    }
    match event {
        // Pressed decoration expires after a second; repaint when it does.
        PointerEvent::LeftPress { .. } if session.ui().needs_refresh() => {
            PRESS_TIMER.with(|timer| {
                let old = timer.replace(0);
                if old != 0 {
                    let _ = unsafe { KillTimer(None, old) };
                }
                *timer.borrow_mut() = unsafe { SetTimer(None, 0, 1000, None) };
            })
        }
        PointerEvent::LeftRelease { .. } | PointerEvent::Cancel => PRESS_TIMER.with(|timer| {
            let id = timer.replace(0);
            if id != 0 {
                let _ = unsafe { KillTimer(None, id) };
            }
        }),
        _ => {}
    }
}
