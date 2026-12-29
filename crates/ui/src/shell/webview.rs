//! Transparent, non-activating WebView2 Composition host. Browser bindings are
//! isolated here because their windows crate version differs from the workspace.
use std::{
    cell::RefCell,
    collections::VecDeque,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};
use webview_windows::core::Error;
use webview_windows::{
    Win32::{
        Foundation::*,
        Graphics::{DirectComposition::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WM_MOUSELEAVE: u32 = 0x02a3;

pub fn check_available() -> Result<()> {
    unsafe {
        let mut version = PWSTR::null();
        GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version)?;
        let _version = CoTaskMemPWSTR::from(version);
    }
    Ok(())
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
struct Controller(ICoreWebView2Controller);
impl Drop for Controller {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Close();
        }
    }
}

// Native callbacks only enqueue data. Never re-enter the candidate UiSession.
#[derive(Default)]
struct Inbox {
    messages: VecDeque<String>,
    failed: bool,
}

pub struct WebPresenter {
    controller: Controller,
    web: ICoreWebView2,
    composition: ICoreWebView2CompositionController,
    device: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    window: Window,
    inbox: Rc<RefCell<Inbox>>,
    size: (f64, f64),
    origin: (f32, f32),
    recovery: bool,
    first_visible: bool,
    preview: bool,
    #[cfg(feature = "settings-ui")]
    preview_bounds: Option<(i32, i32, i32, i32)>,
    #[cfg(test)]
    suppress_show: bool,
}

thread_local! {
    static INPUT: RefCell<std::collections::HashMap<isize, ICoreWebView2CompositionController>> = RefCell::new(Default::default());
}

impl Drop for WebPresenter {
    fn drop(&mut self) {
        INPUT.with(|input| input.borrow_mut().remove(&(self.window.0.0 as isize)));
        unsafe {
            let _ = self.composition.SetRootVisualTarget(None::<&IUnknown>);
            let _ = self.device.Commit();
        }
    }
}

impl WebPresenter {
    pub fn new(module: &Path) -> Result<Self> {
        let started = Instant::now();
        diagnostic(format!("BEGIN module={}", module.display()));
        let profile = std::env::var_os("LOCALAPPDATA").map(|root| {
            std::path::PathBuf::from(root)
                .join("rime.toy")
                .join(if preview_enabled() {
                    "WebView2-preview"
                } else {
                    "WebView2"
                })
        });
        let result = match profile {
            Some(profile) => Self::create(module, &profile),
            None => Err("LOCALAPPDATA unavailable".into()),
        };
        diagnostic(format!(
            "END elapsed_ms={} result={}",
            started.elapsed().as_millis(),
            match &result {
                Ok(_) => "ready".to_owned(),
                Err(error) => format!("FAILED {error}"),
            }
        ));
        result
    }

    fn create(module: &Path, profile: &Path) -> Result<Self> {
        let mut future = std::pin::pin!(Self::create_inner(module, profile, false));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        match std::future::Future::poll(future.as_mut(), &mut context) {
            std::task::Poll::Ready(result) => result,
            std::task::Poll::Pending => unreachable!("synchronous initialization cannot suspend"),
        }
    }

    /// Polled by the settings frame on its STA; never run a nested message loop.
    #[cfg(feature = "settings-ui")]
    pub async fn new_preview(module: &Path) -> Result<Self> {
        let profile = std::path::PathBuf::from(
            std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA unavailable")?,
        )
        .join("rime.toy")
        .join("WebView2-preview");
        Self::create_inner(module, &profile, true).await
    }

    async fn create_inner(module: &Path, profile: &Path, asynchronous: bool) -> Result<Self> {
        let preview = preview_enabled();
        check_available()?;
        let root = module.parent().ok_or("missing web package directory")?;
        let file = module
            .file_name()
            .ok_or("missing HTML entry")?
            .to_str()
            .ok_or("invalid HTML filename")?;
        let encoded: String = file
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        // WebView2 documents navigation delays for .local virtual hosts. Use a
        // .localhost name, which Chromium resolves locally. Other reserved
        // suffixes (.example/.invalid) can still incur network DNS timeouts.
        let host = "rime-toy.localhost";
        let uri = format!("https://{host}/{encoded}");
        let thread = unsafe { GetCurrentThreadId() };
        let inbox = Rc::new(RefCell::new(Inbox::default()));
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let class = w!("RimeToyWebComposition");
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            });
            let window = Window(CreateWindowExW(
                WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOREDIRECTIONBITMAP
                    | if preview {
                        WINDOW_EX_STYLE(0)
                    } else {
                        WS_EX_TOPMOST
                    },
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?);
            #[cfg(feature = "settings-ui")]
            if preview {
                // Attach before creating the controller: no top-level preview
                // window is ever shown, and native clipping/input isolation apply.
                crate::renderers::preview::attach(windows::Win32::Foundation::HWND(window.0.0))?;
            }

            let result = Rc::new(RefCell::new(None));
            let weak = Rc::downgrade(&result);
            std::fs::create_dir_all(profile)?;
            let profile = HSTRING::from(profile.as_os_str());
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &profile,
                None::<&ICoreWebView2EnvironmentOptions>,
                &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                    move |status, environment| {
                        if let Some(result) = weak.upgrade() {
                            *result.borrow_mut() =
                                Some(status.and_then(|_| {
                                    environment.ok_or_else(|| Error::from(E_POINTER))
                                }));
                        }
                        Ok(())
                    },
                )),
            )?;
            let stage = Instant::now();
            let environment = initialize(result, asynchronous)
                .await
                .map_err(|error| format!("WebView2 environment: {error}"))?;
            diagnostic(format!(
                "environment ready wait_ms={}",
                stage.elapsed().as_millis()
            ));
            let environment: ICoreWebView2Environment3 = environment.cast()?;
            let result = Rc::new(RefCell::new(None));
            let weak = Rc::downgrade(&result);
            environment.CreateCoreWebView2CompositionController(
                window.0,
                &CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(
                    move |status, controller| {
                        if let Some(result) = weak.upgrade() {
                            *result.borrow_mut() = Some(status.and_then(|_| {
                                let composition =
                                    controller.ok_or_else(|| Error::from(E_POINTER))?;
                                let controller =
                                    Controller(composition.cast::<ICoreWebView2Controller>()?);
                                Ok((composition, controller))
                            }));
                        } else if let Some(controller) = controller {
                            let base: ICoreWebView2Controller = controller.cast()?;
                            let _ = base.Close();
                        }
                        Ok(())
                    },
                )),
            )?;
            let stage = Instant::now();
            let (composition, controller) = initialize(result, asynchronous)
                .await
                .map_err(|error| format!("WebView2 composition controller: {error}"))?;
            diagnostic(format!(
                "controller ready wait_ms={}",
                stage.elapsed().as_millis()
            ));
            controller.0.SetIsVisible(false)?;
            controller.0.SetBounds(RECT {
                right: 1,
                bottom: 1,
                ..Default::default()
            })?;
            controller
                .0
                .cast::<ICoreWebView2Controller2>()?
                .SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 0,
                    R: 0,
                    G: 0,
                    B: 0,
                })?;
            let device: IDCompositionDevice = DCompositionCreateDevice(
                None::<&webview_windows::Win32::Graphics::Dxgi::IDXGIDevice>,
            )?;
            let target = device.CreateTargetForHwnd(window.0, true)?;
            let visual = device.CreateVisual()?;
            target.SetRoot(&visual)?;
            composition.SetRootVisualTarget(&visual)?;
            device.Commit()?;
            let web = controller.0.CoreWebView2()?;
            let settings = web.Settings()?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetIsZoomControlEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            // No native host objects or filesystem bridge are exposed to JavaScript.
            // WebView2 virtual-host mappings do not accept Rust's verbatim
            // canonical-path prefix (\\?\). Preserve UNC semantics when removing it.
            let root = root.to_str().ok_or("invalid Web package directory")?;
            let root = if let Some(unc) = root.strip_prefix(r"\\?\UNC\") {
                format!(r"\\{unc}")
            } else {
                root.strip_prefix(r"\\?\").unwrap_or(root).to_owned()
            };
            let root = HSTRING::from(root);
            web.cast::<ICoreWebView2_3>()?
                .SetVirtualHostNameToFolderMapping(
                    &HSTRING::from(host),
                    &root,
                    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
                )?;
            let expected = uri.clone();
            let queue = Rc::downgrade(&inbox);
            let mut token = 0;
            web.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                    if let (Some(queue), Some(args)) = (queue.upgrade(), args) {
                        let mut source = PWSTR::null();
                        args.Source(&mut source)?;
                        if CoTaskMemPWSTR::from(source).to_string() != expected {
                            return Ok(());
                        }
                        let mut json = PWSTR::null();
                        args.WebMessageAsJson(&mut json)?;
                        let text = CoTaskMemPWSTR::from(json).to_string();
                        let mut queue = queue.borrow_mut();
                        if text.len() <= 4096 && queue.messages.len() < 64 {
                            queue.messages.push_back(text);
                            let _ = PostThreadMessageW(thread, super::WM_WEB, WPARAM(0), LPARAM(0));
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let expected = uri.clone();
            let navigation_started = Instant::now();
            web.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    diagnostic(format!(
                        "navigation starting elapsed_ms={}",
                        navigation_started.elapsed().as_millis()
                    ));
                    if let Some(args) = args {
                        let mut uri = PWSTR::null();
                        args.Uri(&mut uri)?;
                        if CoTaskMemPWSTR::from(uri).to_string() != expected {
                            args.SetCancel(true)?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetHandled(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let queue = Rc::downgrade(&inbox);
            web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                        if args.ProcessFailedKind(&mut kind).is_ok() {
                            diagnostic(format!("browser process failed kind={}", kind.0));
                        }
                    }
                    if let Some(queue) = queue.upgrade() {
                        queue.borrow_mut().failed = true;
                        let _ = PostThreadMessageW(thread, super::WM_WEB, WPARAM(0), LPARAM(0));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let result = Rc::new(RefCell::new(None));
            let weak = Rc::downgrade(&result);
            web.add_ContentLoading(
                &ContentLoadingEventHandler::create(Box::new(move |_, _| {
                    diagnostic(format!(
                        "content loading elapsed_ms={}",
                        navigation_started.elapsed().as_millis()
                    ));
                    Ok(())
                })),
                &mut token,
            )?;
            // Deferred scripts have executed by DOMContentLoaded. Images and
            // other subresources must not delay the model/JS bridge.
            web.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
                    diagnostic(format!(
                        "DOM loaded elapsed_ms={}",
                        navigation_started.elapsed().as_millis()
                    ));
                    if let Some(result) = weak.upgrade() {
                        *result.borrow_mut() = Some(Ok(()));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let weak = Rc::downgrade(&result);
            web.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    if let Some(result) = weak.upgrade() {
                        let mut success = BOOL(0);
                        let status = match args {
                            Some(args) => {
                                let status = args.IsSuccess(&mut success);
                                if !success.as_bool() {
                                    let mut code = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                                    if args.WebErrorStatus(&mut code).is_ok() {
                                        diagnostic(format!(
                                            "navigation failed web_error_status={}",
                                            code.0
                                        ));
                                    }
                                }
                                status
                            }
                            None => Err(Error::from(E_POINTER)),
                        };
                        *result.borrow_mut() = Some(status.and_then(|_| {
                            if success.as_bool() {
                                Ok(())
                            } else {
                                Err(Error::from(E_FAIL))
                            }
                        }));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.Navigate(&HSTRING::from(&uri))?;
            let stage = Instant::now();
            initialize(result, asynchronous)
                .await
                .map_err(|error| format!("WebView2 page navigation: {error}"))?;
            diagnostic(format!(
                "page ready wait_ms={}",
                stage.elapsed().as_millis()
            ));
            if !preview {
                INPUT.with(|input| {
                    input
                        .borrow_mut()
                        .insert(window.0.0 as isize, composition.clone())
                });
            }
            Ok(Self {
                controller,
                web,
                composition,
                device,
                _target: target,
                _visual: visual,
                window,
                inbox,
                size: (320.0, 100.0),
                origin: (0.0, 0.0),
                recovery: false,
                first_visible: true,
                preview,
                #[cfg(feature = "settings-ui")]
                preview_bounds: None,
                #[cfg(test)]
                suppress_show: false,
            })
        }
    }

    pub fn origin(&self) -> (f32, f32) {
        self.origin
    }
    pub fn take_recovery_request(&mut self) -> bool {
        std::mem::take(&mut self.recovery)
    }
    pub fn update(&mut self, view: &crate::backends::web::WebBackend) -> Result<()> {
        if self.first_visible && view.visible() {
            diagnostic(format!(
                "first nonempty model revision={}",
                view.model.revision
            ));
        }
        let result = (|| -> Result<()> {
            let mut snapshot = view.snapshot();
            snapshot["environment"] = serde_json::to_value(trace(
                "query environment",
                crate::environment::query(view.model.input_position),
            )?)?;
            unsafe {
                trace(
                    "PostWebMessageAsJson",
                    self.web
                        .PostWebMessageAsJson(&HSTRING::from(snapshot.to_string())),
                )?;
            }
            self.position(view)
        })();
        if let Err(error) = &result {
            self.presentation_error(error.as_ref());
        } else if self.first_visible && view.visible() {
            self.first_visible = false;
            diagnostic(
                "first visible window requested (not a browser paint acknowledgement)".into(),
            );
        }
        result
    }
    fn failed(&mut self) {
        diagnostic("runtime presentation failed; requesting legacy recovery".into());
        self.recovery = true;
        unsafe {
            let _ = self.controller.0.SetIsVisible(false);
            let _ = ShowWindow(self.window.0, SW_HIDE);
        }
    }
    fn presentation_error(&mut self, error: &(dyn std::error::Error + 'static)) {
        // Desktop access may be temporarily denied during lock/unlock, just as
        // for the native renderers. Do not permanently replace the web backend.
        let denied = error
            .downcast_ref::<Error>()
            .is_some_and(|e| e.code() == E_ACCESSDENIED)
            || error
                .downcast_ref::<windows::core::Error>()
                .is_some_and(|e| e.code().0 == E_ACCESSDENIED.0);
        diagnostic(format!(
            "presentation error retryable={denied} error={error}"
        ));
        if denied {
            unsafe {
                let _ = ShowWindow(self.window.0, SW_HIDE);
            }
        } else {
            self.failed();
        }
    }
    fn position(&mut self, view: &crate::backends::web::WebBackend) -> Result<()> {
        let visible = view.visible();
        #[cfg(test)]
        let visible = visible && !self.suppress_show;
        let environment = trace(
            "position environment",
            crate::environment::query(view.model.input_position),
        )?;
        let scale = environment.scale;
        let work = environment.work_area;
        let width = (self.size.0 as f32 * scale).ceil().min(work.width).max(1.0) as i32;
        let height = (self.size.1 as f32 * scale)
            .ceil()
            .min(work.height)
            .max(1.0) as i32;
        #[cfg(feature = "settings-ui")]
        if self.preview {
            return self.position_preview(width, height, visible);
        }
        let anchor = view.model.input_position.unwrap_or(environment.anchor);
        let origin = crate::renderers::placement::place_position(
            view.model.panel_position,
            anchor,
            (width as f32, height as f32),
            work,
            None,
        );
        self.origin = (origin.0 as f32, origin.1 as f32);
        unsafe {
            trace(
                "SetBounds",
                self.controller.0.SetBounds(RECT {
                    right: width,
                    bottom: height,
                    ..Default::default()
                }),
            )?;
            trace(
                "SetWindowPos",
                SetWindowPos(
                    self.window.0,
                    Some(HWND_TOPMOST),
                    origin.0,
                    origin.1,
                    width,
                    height,
                    SWP_NOACTIVATE,
                ),
            )?;
            trace(
                "NotifyParentWindowPositionChanged",
                self.controller.0.NotifyParentWindowPositionChanged(),
            )?;
            trace("SetIsVisible", self.controller.0.SetIsVisible(visible))?;
            let _ = ShowWindow(
                self.window.0,
                if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
            trace("Commit", self.device.Commit())?;
        }
        Ok(())
    }

    #[cfg(feature = "settings-ui")]
    fn position_preview(&mut self, width: i32, height: i32, visible: bool) -> Result<()> {
        let target = crate::renderers::preview::target().ok_or("preview target unavailable")?;
        let (x, y, fitted_width, fitted_height, factor) =
            preview_geometry((width, height), target.size);
        let bounds = (x, y, fitted_width, fitted_height);
        if self.preview_bounds != Some(bounds) {
            crate::renderers::preview::request_repaint();
            self.preview_bounds = Some(bounds);
        }
        unsafe {
            // Scale the composed pixels, not browser zoom: CSS keeps its natural
            // viewport and resize reports do not feed back into layout scaling.
            let transform = self.device.CreateScaleTransform()?;
            transform.SetScaleX2(factor)?;
            transform.SetScaleY2(factor)?;
            self._visual.SetTransform(&transform)?;
            self.controller.0.SetBounds(RECT {
                right: width,
                bottom: height,
                ..Default::default()
            })?;
            SetWindowPos(
                self.window.0,
                None,
                x,
                y,
                fitted_width,
                fitted_height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            self.controller.0.NotifyParentWindowPositionChanged()?;
            self.controller.0.SetIsVisible(visible)?;
            let _ = ShowWindow(
                self.window.0,
                if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
            self.device.Commit()?;
            let mut origin = POINT::default();
            let _ = ClientToScreen(self.window.0, &mut origin);
            self.origin = (origin.x as f32, origin.y as f32);
        }
        Ok(())
    }
    pub fn drain(
        &mut self,
        view: &crate::backends::web::WebBackend,
    ) -> Result<Vec<crate::UiAction>> {
        let (messages, failed) = {
            let mut inbox = self.inbox.borrow_mut();
            (std::mem::take(&mut inbox.messages), inbox.failed)
        };
        if failed {
            self.failed();
            return Err("WebView2 process failed".into());
        }
        let mut actions = Vec::new();
        for message in messages {
            match view.message(&message) {
                Some(crate::backends::web::Event::Resize(width, height)) => {
                    self.size = (width, height);
                    if let Err(error) = self.position(view) {
                        self.presentation_error(error.as_ref());
                        return Err(error);
                    }
                }
                Some(crate::backends::web::Event::Action(action)) if !self.preview => {
                    actions.push(action)
                }
                Some(crate::backends::web::Event::Action(_)) => {}
                None => {}
            }
        }
        Ok(actions)
    }
}

fn preview_enabled() -> bool {
    #[cfg(feature = "settings-ui")]
    {
        crate::renderers::preview::embedded()
    }
    #[cfg(not(feature = "settings-ui"))]
    {
        false
    }
}

#[cfg(feature = "settings-ui")]
fn preview_geometry(size: (i32, i32), viewport: (i32, i32)) -> (i32, i32, i32, i32, f32) {
    let available = (viewport.0.max(1), viewport.1.max(1));
    let factor = (available.0 as f32 / size.0.max(1) as f32)
        .min(available.1 as f32 / size.1.max(1) as f32)
        .min(1.0);
    let width = ((size.0 as f32 * factor).ceil() as i32).clamp(1, available.0);
    let height = ((size.1 as f32 * factor).ceil() as i32).clamp(1, available.1);
    (
        (available.0 - width) / 2,
        (available.1 - height) / 2,
        width,
        height,
        factor,
    )
}

fn trace<T, E: std::fmt::Display>(
    operation: &str,
    result: std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    if let Err(error) = &result {
        diagnostic(format!("API {operation}: {error}"));
    }
    result
}

/// Small persistent startup trace: available even without DebugView attached.
/// Diagnostic failure must never prevent candidate UI startup.
fn diagnostic(message: String) {
    crate::startup::event(format_args!("WEB {message}"));
    let Some(root) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let _ = (|| -> std::io::Result<()> {
        use std::io::Write;
        let root = std::path::PathBuf::from(root).join("rime.toy");
        std::fs::create_dir_all(&root)?;
        let path = root.join("webview-startup.log");
        let rotate = std::fs::metadata(&path).is_ok_and(|m| m.len() > 65536);
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(!rotate)
            .truncate(rotate)
            .open(path)?;
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        writeln!(file, "{time} pid={} {message}", std::process::id())
    })();
}

async fn initialize<T>(
    result: Rc<RefCell<Option<webview_windows::core::Result<T>>>>,
    asynchronous: bool,
) -> Result<T> {
    if !asynchronous {
        return wait(result);
    }
    let start = Instant::now();
    // The settings periodic frame drives polling. COM callbacks only fill the
    // weak slot; dropping this future cancels it and releases partial resources.
    std::future::poll_fn(|_| {
        if let Some(result) = result.borrow_mut().take() {
            std::task::Poll::Ready(result.map_err(Into::into))
        } else if start.elapsed() > Duration::from_secs(15) {
            std::task::Poll::Ready(Err("WebView2 initialization timed out".into()))
        } else {
            std::task::Poll::Pending
        }
    })
    .await
}

// Bounded STA initialization. Preserve thread messages for the outer UI loop;
// callbacks own weak result slots so a late completion cannot revive a window.
fn wait<T>(result: Rc<RefCell<Option<webview_windows::core::Result<T>>>>) -> Result<T> {
    struct Deferred(Vec<MSG>);
    impl Drop for Deferred {
        fn drop(&mut self) {
            unsafe {
                for msg in &self.0 {
                    let _ = PostThreadMessageW(
                        GetCurrentThreadId(),
                        msg.message,
                        msg.wParam,
                        msg.lParam,
                    );
                }
            }
        }
    }
    let mut deferred = Deferred(Vec::new());
    let start = Instant::now();
    loop {
        if let Some(result) = result.borrow_mut().take() {
            return result.map_err(Into::into);
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err("WebView2 initialization timed out".into());
        }
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if start.elapsed() > Duration::from_secs(15) {
                    return Err("WebView2 initialization timed out".into());
                }
                if msg.hwnd.is_invalid() {
                    let quit = msg.message == WM_QUIT;
                    deferred.0.push(msg);
                    if quit {
                        return Err("UI shutdown during WebView2 initialization".into());
                    }
                } else {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                // COM callbacks may have completed the stage. Do not drain an
                // unrelated busy queue or sleep another 20ms before noticing.
                if result.borrow().is_some() {
                    break;
                }
            }
            if result.borrow().is_some() {
                continue;
            }
            MsgWaitForMultipleObjectsEx(None, 20, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::web::WebBackend;
    use webview_windows::Win32::System::Com::*;

    #[cfg(feature = "settings-ui")]
    #[test]
    fn preview_fits_without_upscaling_at_fractional_dpi() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let natural = ((720.0 * scale) as i32, (240.0 * scale) as i32);
            for viewport in [(1, 1), (283, 127), (1200, 600)] {
                let (x, y, width, height, factor) = preview_geometry(natural, viewport);
                assert!(factor > 0.0 && factor <= 1.0);
                assert!(x >= 0 && y >= 0 && x + width <= viewport.0 && y + height <= viewport.1);
                assert!((width as f32 - natural.0 as f32 * factor).abs() <= 1.0);
                assert!((height as f32 - natural.1 as f32 * factor).abs() <= 1.0);
            }
        }
    }

    #[cfg(feature = "settings-ui")]
    fn embedded_preview(path: &Path, profile: &Path, view: &mut WebBackend) -> Result<()> {
        let parent = Window(unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("RimeToyWebComposition"),
                w!(""),
                WS_POPUP,
                0,
                0,
                600,
                300,
                None,
                None,
                None,
                None,
            )?
        });
        struct Target;
        impl Drop for Target {
            fn drop(&mut self) {
                crate::renderers::preview::set_target(None);
            }
        }
        let _target = Target;
        let set_size = |size| {
            crate::renderers::preview::set_target(Some(crate::renderers::preview::Target {
                parent: windows::Win32::Foundation::HWND(parent.0.0),
                size,
            }))
        };
        set_size((600, 300));
        // Starting and cancelling a preview must return control without
        // consuming the settings loop's messages or leaving a child HWND.
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        for _ in 0..3 {
            let mut loading = Box::pin(WebPresenter::create_inner(path, profile, true));
            unsafe {
                PostThreadMessageW(GetCurrentThreadId(), WM_APP + 42, WPARAM(0), LPARAM(0))?;
            }
            assert!(std::future::Future::poll(loading.as_mut(), &mut context).is_pending());
            let child = unsafe { GetWindow(parent.0, GW_CHILD)? };
            assert!(!child.is_invalid());
            let mut message = MSG::default();
            assert!(
                unsafe { PeekMessageW(&mut message, None, WM_APP + 42, WM_APP + 42, PM_REMOVE) }
                    .as_bool()
            );
            drop(loading);
            assert!(!unsafe { IsWindow(Some(child)) }.as_bool());
        }
        let mut loading = Box::pin(WebPresenter::create_inner(path, profile, true));
        let mut presenter = loop {
            if let std::task::Poll::Ready(result) =
                std::future::Future::poll(loading.as_mut(), &mut context)
            {
                break result?;
            }
            // Simulate the outer settings event loop between periodic frames.
            unsafe {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                MsgWaitForMultipleObjectsEx(None, 20, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        };
        assert!(presenter.preview);
        unsafe {
            assert_eq!(GetParent(presenter.window.0)?, parent.0);
            let style = GetWindowLongW(presenter.window.0, GWL_STYLE) as u32;
            assert_ne!(style & WS_CHILD.0, 0);
            assert_ne!(style & WS_DISABLED.0, 0);
            assert_eq!(style & WS_POPUP.0, 0);
            assert_eq!(
                GetWindowLongW(presenter.window.0, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0,
                0
            );
        }
        for size in [(600, 300), (180, 80), (500, 240)] {
            set_size(size);
            view.model.revision += 1;
            view.dark = !view.dark;
            view.settings["font_size"] = if view.dark { 24 } else { 16 }.into();
            presenter.update(view)?;
            evaluate(&presenter.web, "document.readyState")?;
            evaluate(
                &presenter.web,
                &format!(
                    "chrome.webview.postMessage({{type:'select',revision:'{}',index:0}}); true",
                    view.model.revision
                ),
            )?;
            assert!(presenter.drain(view)?.is_empty());
            let (x, y, width, height) = presenter.preview_bounds.unwrap();
            assert!(x >= 0 && y >= 0 && x + width <= size.0 && y + height <= size.1);
            assert_eq!(
                evaluate(
                    &presenter.web,
                    "document.documentElement.classList.contains('dark')"
                )?,
                view.dark.to_string()
            );
            assert_eq!(
                evaluate(&presenter.web, "getComputedStyle(document.body).fontSize")?,
                if view.dark { "\"24px\"" } else { "\"16px\"" }
            );
        }
        let hwnd = presenter.window.0;
        view.model.context = Default::default();
        presenter.update(view)?;
        let mut visible = BOOL(1);
        unsafe {
            presenter.controller.0.IsVisible(&mut visible)?;
        }
        assert!(!visible.as_bool());
        drop(presenter);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
        Ok(())
    }

    fn evaluate(web: &ICoreWebView2, script: &str) -> Result<String> {
        let result = Rc::new(RefCell::new(None));
        let weak = Rc::downgrade(&result);
        unsafe {
            web.ExecuteScript(
                &HSTRING::from(script),
                &ExecuteScriptCompletedHandler::create(Box::new(move |status, json| {
                    if let Some(result) = weak.upgrade() {
                        *result.borrow_mut() = Some(status.map(|_| json));
                    }
                    Ok(())
                })),
            )?;
        }
        wait(result)
    }

    #[test]
    #[ignore = "requires installed WebView2 Runtime and an interactive Windows STA"]
    fn real_webview_transparent_background_and_revision_bound_bridge() -> Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe {
                    CoUninitialize();
                }
            }
        }
        let _com = Com;
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/web-backends/example.web/index.html")
            .canonicalize()?;
        let fixture = crate::config::registry::Fixture::new();
        let profile = fixture.0.join("browser-profile");
        let started = Instant::now();
        let mut presenter = WebPresenter::create(&path, &profile)?;
        eprintln!("isolated browser initial startup: {:?}", started.elapsed());
        presenter.suppress_show = true;
        let foreground = unsafe { GetForegroundWindow() };
        let mut color = COREWEBVIEW2_COLOR::default();
        unsafe {
            presenter
                .controller
                .0
                .cast::<ICoreWebView2Controller2>()?
                .DefaultBackgroundColor(&mut color)?;
        }
        assert_eq!(color.A, 0);
        assert_eq!(
            evaluate(
                &presenter.web,
                "getComputedStyle(document.body).backgroundColor"
            )?,
            "\"rgba(0, 0, 0, 0)\""
        );
        assert_eq!(
            evaluate(&presenter.web, "typeof window.rimeToy.onUpdate")?,
            "\"function\""
        );
        evaluate(
            &presenter.web,
            "rimeToy.onUpdate(u => { u.resize(260, 110); u.select(0); }); true",
        )?;
        let mut view = WebBackend::new(
            "web:test".into(),
            serde_json::json!({"font_size":16,"accent":"#6750a4"}),
        );
        view.model.revision = u64::MAX;
        // A deterministic anchor avoids querying the cursor on the secure
        // desktop when Windows locks while this hidden-window test is running.
        view.model.input_position = Some(crate::Rect {
            x: 100.0,
            y: 100.0,
            width: 1.0,
            height: 20.0,
        });
        view.model.context.candidates.push(crate::Candidate {
            text: "测试 <script>".into(),
            ..Default::default()
        });
        presenter.update(&view)?;
        let deadline = Instant::now() + Duration::from_secs(10);
        // ExecuteScript completion pumps real browser messages; no mocked bridge.
        while presenter.inbox.borrow().messages.len() < 2 {
            if Instant::now() > deadline {
                return Err("browser bridge did not answer".into());
            }
            evaluate(&presenter.web, "document.readyState")?;
        }
        // The example's ResizeObserver can report its actual CSS dimensions
        // after our synthetic resize. Verify delivery without assuming order.
        assert!(presenter.inbox.borrow().messages.iter().any(|message| {
            matches!(
                view.message(message),
                Some(crate::backends::web::Event::Resize(260.0, 110.0))
            )
        }));
        assert_eq!(
            presenter.drain(&view)?,
            vec![crate::UiAction::SelectCandidate(0)]
        );
        assert!(presenter.size.0 > 0.0 && presenter.size.1 > 0.0);
        assert_eq!(
            serde_json::from_str::<String>(&evaluate(
                &presenter.web,
                "document.querySelector('.text').textContent"
            )?)?,
            "测试 <script>"
        );
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
        assert!(!unsafe { IsWindowVisible(presenter.window.0) }.as_bool());
        // Switching models invalidates even messages already queued by JS.
        evaluate(
            &presenter.web,
            "chrome.webview.postMessage({type:'select',revision:'18446744073709551615',index:0}); true",
        )?;
        view.model.revision = 0;
        assert!(presenter.drain(&view)?.is_empty());
        let hwnd = presenter.window.0;
        presenter.presentation_error(&Error::from(E_ACCESSDENIED));
        assert!(!presenter.take_recovery_request());
        presenter.update(&view)?;
        drop(presenter);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
        // Exercise immediate close/recreate against the same browser profile.
        // This covers controller lifecycle, not cross-process host restart.
        for _ in 0..3 {
            let started = Instant::now();
            let mut replacement = WebPresenter::create(&path, &profile)?;
            eprintln!("isolated browser recreate: {:?}", started.elapsed());
            replacement.suppress_show = true;
            replacement.update(&view)?;
            assert_eq!(
                evaluate(&replacement.web, "typeof window.rimeToy.onUpdate")?,
                "\"function\""
            );
            let hwnd = replacement.window.0;
            drop(replacement);
            assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
        }
        #[cfg(feature = "settings-ui")]
        embedded_preview(&path, &profile, &mut view)?;
        Ok(())
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                let _ = PostThreadMessageW(
                    GetCurrentThreadId(),
                    super::WM_REPAINT,
                    WPARAM(1),
                    LPARAM(0),
                );
            }
            WM_SETTINGCHANGE => {
                let _ =
                    PostThreadMessageW(GetCurrentThreadId(), super::WM_THEME, WPARAM(0), LPARAM(0));
                let _ = PostThreadMessageW(
                    GetCurrentThreadId(),
                    super::WM_REPAINT,
                    WPARAM(1),
                    LPARAM(0),
                );
            }
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
                return LRESULT(0);
            }
            _ => {}
        }
        let composition = INPUT.with(|input| input.borrow().get(&(hwnd.0 as isize)).cloned());
        if let Some(composition) = composition {
            let kind = match message {
                WM_MOUSEMOVE => Some(COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE),
                WM_LBUTTONDOWN => {
                    SetCapture(hwnd);
                    Some(COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN)
                }
                WM_LBUTTONUP => {
                    let _ = ReleaseCapture();
                    Some(COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP)
                }
                WM_MOUSEWHEEL => Some(COREWEBVIEW2_MOUSE_EVENT_KIND_WHEEL),
                WM_MOUSELEAVE | WM_CANCELMODE => Some(COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE),
                _ => None,
            };
            if let Some(kind) = kind {
                let mut point = POINT {
                    x: l.0 as i16 as i32,
                    y: (l.0 >> 16) as i16 as i32,
                };
                if message == WM_MOUSEWHEEL {
                    let _ = ScreenToClient(hwnd, &mut point);
                }
                if message == WM_MOUSEMOVE {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        ..Default::default()
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
                let data = if message == WM_MOUSEWHEEL {
                    (w.0 >> 16) as i16 as i32 as u32
                } else {
                    0
                };
                let _ = composition.SendMouseInput(
                    kind,
                    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS((w.0 & 0xffff) as i32),
                    data,
                    point,
                );
                return LRESULT(0);
            }
            if message == WM_SETCURSOR {
                let mut cursor = HCURSOR::default();
                if composition.Cursor(&mut cursor).is_ok() {
                    SetCursor(Some(cursor));
                    return LRESULT(1);
                }
            }
        }
        DefWindowProcW(hwnd, message, w, l)
    }
}
