//! Settings-only preview. All HWNDs stay on the settings UI STA, including XAML.
//! It never connects to the host or sends input actions.
use crate::ui::shell::backend_host::Backend;
use crate::{
    Candidate, InputContext, InputStatus, Rect, Text, UiBackend, UiModel, ui::config::UiConfig,
};
use std::{cell::Cell, path::PathBuf, sync::mpsc};
use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll, Waker},
};

type Loading = Pin<Box<dyn Future<Output = Result<Backend, Box<dyn std::error::Error>>>>>;
use windows::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        BeginPaint, ClientToScreen, CreateSolidBrush, DeleteObject, EndPaint, FillRect,
        PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RDW_NOCHILDREN,
        RDW_NOERASE, RedrawWindow, ScreenToClient,
    },
    System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
    UI::WindowsAndMessaging::*,
};

pub(crate) struct Request {
    pub config: UiConfig,
    pub path: PathBuf,
    pub key: String,
    pub owner: isize,
    pub offset: (i32, i32),
    pub size: (i32, i32),
    pub enabled: bool,
    pub dark_mode: bool,
    pub background: u32,
}

pub(crate) struct Preview {
    sender: mpsc::Sender<Result<(), String>>,
    pub results: mpsc::Receiver<Result<(), String>>,
    backend: Option<Backend>,
    request: Option<Request>,
    key: String,
    last_model: Option<UiModel>,
    revision: u64,
    pane: Option<Pane>,
    pending: Option<Request>,
    loading: Option<Loading>,
}

impl Preview {
    pub fn start() -> std::io::Result<Self> {
        let (results, feedback) = mpsc::channel();
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(std::io::Error::other)?;
        Ok(Self {
            sender: results,
            results: feedback,
            backend: None,
            request: None,
            key: String::new(),
            last_model: None,
            revision: 0,
            pane: None,
            pending: None,
            loading: None,
        })
    }

    pub fn send(&mut self, request: Request) -> bool {
        // Apply after the frontend finishes laying out the preview region.
        self.pending = Some(request);
        true
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    pub fn suspend(&mut self) {
        self.pending = None;
        self.loading = None;
        self.backend = None;
        self.last_model = None;
        self.request = None;
        self.key.clear();
        if let Some(pane) = &self.pane {
            unsafe {
                let _ = ShowWindow(pane.0, SW_HIDE);
            }
        }
    }

    fn apply(&mut self, request: Request) -> Result<(), Box<dyn std::error::Error>> {
        if self.pane.is_none() {
            self.pane = Some(Pane::new(HWND(request.owner as *mut _))?);
        }
        self.pane.as_ref().unwrap().place(&request)?;
        if !request.enabled || self.key != request.key {
            self.loading = None;
            self.backend = None;
            self.last_model = None;
            self.key.clear();
            if request.enabled {
                let config = request.config.resolve_backend(&request.path)?;
                self.loading = Some(Box::pin(Backend::create_preview(config)));
                self.key = request.key.clone();
            }
        }
        self.request = Some(request);
        self.refresh_inner(true)?;
        Ok(())
    }

    /// Called by the frontend's periodic tick so focus, placement and theme update
    /// without a second native input queue or a cross-thread HWND parent.
    pub fn refresh(&mut self) {
        crate::ui::renderers::hide_detached_xaml_windows();
        let result = if let Some(request) = self.pending.take() {
            self.apply(request)
        } else {
            self.refresh_inner(false).map_err(Into::into)
        };
        if let Err(error) = result {
            self.backend = None;
            self.last_model = None;
            if let Some(pane) = &self.pane {
                pane.paint_background();
            }
            let _ = self.sender.send(Err(error.to_string()));
        }
    }

    fn refresh_inner(&mut self, mut repaint: bool) -> windows::core::Result<()> {
        if let Some(loading) = &mut self.loading {
            match loading
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
            {
                Poll::Pending => return Ok(()),
                Poll::Ready(result) => {
                    self.loading = None;
                    match result {
                        Ok(backend) => {
                            self.backend = Some(backend);
                            repaint = true;
                        }
                        Err(error) => {
                            let _ = self.sender.send(Err(error.to_string()));
                            return Ok(());
                        }
                    }
                }
            }
        }
        let invalidated = crate::ui::renderers::preview::take_repaint();
        let (Some(view), Some(request)) = (&mut self.backend, &self.request) else {
            return Ok(());
        };
        let owner = HWND(request.owner as *mut _);
        let visible = request.enabled
            && unsafe {
                IsWindowVisible(owner).as_bool()
                    && !IsIconic(owner).as_bool()
                    && GetForegroundWindow() == owner
            };
        let mut point = POINT {
            x: request.offset.0,
            y: request.offset.1,
        };
        let _ = unsafe { ClientToScreen(owner, &mut point) };
        let mut model = sample_model(point.x, point.y);
        if !visible {
            model.context = InputContext::default();
            model.status.composing = false;
        }
        repaint |= view.set_dark_mode(request.dark_mode);
        if self.last_model.as_ref() != Some(&model) || repaint {
            if let Some(pane) = &self.pane {
                pane.paint_background();
            }
            self.revision += 1;
            let original = model.clone();
            model.revision = self.revision;
            view.update(&model)?;
            self.last_model = Some(original);
            let _ = self.sender.send(Ok(()));
        } else if invalidated {
            // Re-present the cached surfaces on exposure/first show without
            // requiring a model change or running Lua/WASM again.
            if let Some(pane) = &self.pane {
                pane.paint_background();
            }
            view.repaint()?;
        }
        while crate::ui::renderers::input::take_with_surface().is_some() {}
        // The frontend owns the loop and does not consume the candidate WM_WEB thread
        // message. Poll browser size/failure notifications each preview frame;
        // preview actions are deliberately never sent to an input engine.
        let _ = view.drain_web_actions()?;
        Ok(())
    }
}

/// A real child window clips the complete preview group. Disabled preview
/// children route pointer input back to settings rather than capturing it.
struct Pane(HWND);
thread_local! {
    static BACKGROUND: Cell<u32> = const { Cell::new(0x00ffffff) };
    static PAINTING_BACKGROUND: Cell<bool> = const { Cell::new(false) };
}
impl Pane {
    fn new(owner: HWND) -> windows::core::Result<Self> {
        use windows::core::w;
        unsafe {
            let class = w!("rime.toy.settings.preview");
            let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
            let descriptor = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(pane_proc),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassExW(&descriptor) == 0
                && windows::Win32::Foundation::GetLastError()
                    != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS
            {
                return Err(windows::core::Error::from_thread());
            }
            let hwnd = CreateWindowExW(
                WS_EX_NOPARENTNOTIFY | WS_EX_NOACTIVATE,
                class,
                w!(""),
                WS_CHILD | WS_DISABLED | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                Some(owner),
                None,
                Some(instance.into()),
                None,
            )?;
            Ok(Self(hwnd))
        }
    }
    fn place(&self, request: &Request) -> windows::core::Result<()> {
        BACKGROUND.set(request.background);
        crate::ui::renderers::preview::set_target(Some(crate::ui::renderers::preview::Target {
            parent: self.0,
            size: request.size,
        }));
        unsafe {
            let owner = HWND(request.owner as *mut _);
            let mut before = RECT::default();
            let _ = GetWindowRect(self.0, &mut before);
            let was_visible = IsWindowVisible(self.0).as_bool();
            let mut origin = POINT {
                x: request.offset.0,
                y: request.offset.1,
            };
            let _ = ClientToScreen(owner, &mut origin);
            let after = RECT {
                left: origin.x,
                top: origin.y,
                right: origin.x + request.size.0.max(1),
                bottom: origin.y + request.size.1.max(1),
            };
            if before != after {
                SetWindowPos(
                    self.0,
                    None,
                    request.offset.0,
                    request.offset.1,
                    request.size.0.max(1),
                    request.size.1.max(1),
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOREDRAW,
                )?;
            }
            if was_visible != request.enabled {
                let _ = ShowWindow(self.0, if request.enabled { SW_SHOWNA } else { SW_HIDE });
            }
            if before != after || was_visible != request.enabled {
                // The old footprint can now belong to enlarged form/sidebar
                // GroupBoxes. Invalidate those children too; repainting only the
                // WS_CLIPCHILDREN owner leaves the exposed gutters untouched.
                let mut old_origin = POINT {
                    x: before.left,
                    y: before.top,
                };
                let _ = ScreenToClient(owner, &mut old_origin);
                let exposed = RECT {
                    left: old_origin.x,
                    top: old_origin.y,
                    right: old_origin.x + before.right - before.left,
                    bottom: old_origin.y + before.bottom - before.top,
                };
                let _ = RedrawWindow(
                    Some(owner),
                    Some(&exposed),
                    None,
                    RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
                );
            }
        }
        Ok(())
    }

    fn paint_background(&self) {
        PAINTING_BACKGROUND.set(true);
        unsafe {
            let _ = RedrawWindow(
                Some(self.0),
                None,
                None,
                RDW_INVALIDATE
                    | RDW_NOERASE
                    | RDW_NOCHILDREN
                    | windows::Win32::Graphics::Gdi::RDW_UPDATENOW,
            );
        }
        PAINTING_BACKGROUND.set(false);
    }
}
impl Drop for Pane {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

unsafe extern "system" fn pane_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == WM_ERASEBKGND {
            return LRESULT(1);
        }
        if message == WM_PAINT {
            // Transparent composition HWNDs blend against this whole buffer,
            // including the pixels beneath them. Clipping out child bounds
            // leaves old content behind their translucent panels.
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            let brush = CreateSolidBrush(COLORREF(BACKGROUND.get()));
            if !brush.is_invalid() {
                FillRect(dc, &paint.rcPaint, brush);
                let _ = DeleteObject(brush.into());
            }
            let _ = EndPaint(hwnd, &paint);
            if !PAINTING_BACKGROUND.get() {
                // Opaque HWND renderers must present after an external
                // viewport paint, which can cover their previous pixels.
                crate::ui::renderers::preview::request_repaint();
            }
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.loading = None;
        self.backend = None;
        crate::ui::renderers::preview::set_target(None);
        self.pane = None;
        crate::ui::renderers::shutdown_xaml_thread();
        unsafe {
            CoUninitialize();
        }
    }
}

fn sample_model(x: i32, y: i32) -> UiModel {
    UiModel {
        context: InputContext {
            preedit: Text::new("ni hao"),
            candidates: [
                ("你好", "问候"),
                ("拟好", "示例注释"),
                ("你好世界", "Hello, world"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (text, comment))| Candidate {
                label: (i + 1).to_string(),
                text: text.into(),
                comment: comment.into(),
            })
            .collect(),
            highlighted: 0,
            page: 0,
            total_pages: 2,
            ..Default::default()
        },
        status: InputStatus {
            schema_id: "settings-preview".into(),
            schema_name: "设置预览".into(),
            composing: true,
            ..Default::default()
        },
        input_position: Some(Rect {
            x: x as f32,
            y: y as f32,
            width: 1.0,
            height: 18.0,
        }),
        ..Default::default()
    }
}
