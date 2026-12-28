//! WinRT XAML Island scene renderer. XAML owns its DirectComposition tree.
mod bindings;

use crate::protocol::model::Rect;
use crate::ui::PointerEvent;
use crate::ui::render::*;
use bindings as x;
use std::marker::PhantomData;
use std::rc::Rc;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, Interface, Result, w};

const WINDOW_CORNER_RADIUS: f32 = 8.0;

// Get/SetWindowLongPtrW map to the i32 Get/SetWindowLongW signatures on x86.
#[cfg(target_pointer_width = "64")]
type WindowLongPtr = isize;
#[cfg(target_pointer_width = "32")]
type WindowLongPtr = i32;

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        super::input::unregister_surface(self.0);
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
struct Manager(x::WindowsXamlManager);
thread_local! {
    // Windows 10 cannot reliably recreate the XAML runtime after its last
    // manager closes. Keep one manager for the entire UI thread lifetime.
    static MANAGER: std::cell::RefCell<Option<Rc<Manager>>> = const { std::cell::RefCell::new(None) };
}
pub(crate) fn shutdown_thread() {
    MANAGER.with(|manager| {
        manager.borrow_mut().take();
    });
}
impl Drop for Manager {
    fn drop(&mut self) {
        if let Ok(c) = self.0.cast::<x::IClosable>() {
            let _ = c.Close();
        }
    }
}
struct Source(x::DesktopWindowXamlSource);
impl Drop for Source {
    fn drop(&mut self) {
        // Closing a DesktopWindowXamlSource can detach its CoreWindow from
        // the host HWND. Hide it before detaching, so switching away from
        // eleven cannot leave a visible orphan in the taskbar.
        if let Ok(native) = self.0.cast::<x::IDesktopWindowXamlSourceNative>() {
            if let Ok(child) = unsafe { native.WindowHandle() } {
                let child = HWND(child.cast());
                unsafe {
                    let _ = ShowWindow(child, SW_HIDE);
                    let style = GetWindowLongPtrW(child, GWL_EXSTYLE);
                    SetWindowLongPtrW(
                        child,
                        GWL_EXSTYLE,
                        (style & !(WS_EX_APPWINDOW.0 as WindowLongPtr))
                            | WS_EX_TOOLWINDOW.0 as WindowLongPtr
                            | WS_EX_NOACTIVATE.0 as WindowLongPtr,
                    );
                }
            }
        }
        let _ = self.0.SetContent(None::<&x::UIElement>);
        if let Ok(c) = self.0.cast::<x::IClosable>() {
            let _ = c.Close();
        }
        hide_detached_windows();
    }
}

/// XAML can retain a visible CoreWindow after closing its DesktopWindowXamlSource.
/// It is distinct from Native::WindowHandle (the island bridge). Only touch
/// detached XAML child windows in this process; live islands retain their parent.
pub(crate) fn hide_detached_windows() {
    unsafe extern "system" fn visit(hwnd: HWND, process: LPARAM) -> BOOL {
        unsafe {
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            if owner != process.0 as u32 {
                return BOOL(1);
            }
            let mut class = [0u16; 128];
            let length = GetClassNameW(hwnd, &mut class) as usize;
            if String::from_utf16_lossy(&class[..length]) == "Windows.UI.Core.CoreWindow"
                && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CHILD.0 != 0
                && GetParent(hwnd).map_or(true, |parent| parent == GetDesktopWindow())
            {
                let _ = ShowWindow(hwnd, SW_HIDE);
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                SetWindowLongW(
                    hwnd,
                    GWL_EXSTYLE,
                    ((style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as i32,
                );
            }
        }
        BOOL(1)
    }
    unsafe {
        // EnumThreadWindows excludes WS_CHILD even when it is detached.
        // EnumWindows includes the system's detached CoreWindow instances.
        let _ = EnumWindows(
            Some(visit),
            LPARAM(windows::Win32::System::Threading::GetCurrentProcessId() as isize),
        );
    }
}

// Fields release in dependency order; no XAML object may outlive the HWND or
// migrate from the UI STA even if generated projections implement Send.
pub(crate) struct XamlIslandRenderer {
    events: Vec<windows_core::EventRevoker>,
    panel_background: Option<(Color, Option<BackgroundMaterial>, x::Brush)>,
    root: Option<x::UIElement>,
    source: Source,
    _manager: Rc<Manager>,
    window: Window,
    child: HWND,
    native_rounding: bool,
    origin: (i32, i32),
    last_scene: Option<RenderScene>,
    _sta: PhantomData<Rc<()>>,
}

impl Drop for XamlIslandRenderer {
    fn drop(&mut self) {
        unsafe {
            let _ = ShowWindow(self.child, SW_HIDE);
            let _ = ShowWindow(self.window.0, SW_HIDE);
        }
    }
}

impl XamlIslandRenderer {
    pub(crate) fn new(thread: u32, theme: u32, repaint: u32) -> Result<Self> {
        crate::ui::requirements::check_renderer(crate::ui::requirements::Renderer::XamlIsland)
            .map_err(|e| Error::new(E_FAIL, e))?;
        let window = Window(unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                w!("STATIC"),
                w!("rime.toy eleven candidates"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )?
        });
        unsafe {
            SetWindowSubclass(
                window.0,
                Some(window_proc),
                repaint as usize,
                thread as usize,
            )
            .ok()?;
        }
        crate::ui::theme::watch_settings(window.0, thread, theme)?;
        super::input::register_surface(window.0, SurfaceId::Main);
        crate::ui::environment::watch(window.0, thread, repaint)?;
        // Border.CornerRadius only rounds XAML's background. The host HWND
        // also needs a shape; prefer DWM's antialiased corners on Windows 11.
        let preference = DWMWCP_ROUND;
        let native_rounding = unsafe {
            DwmSetWindowAttribute(
                window.0,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&preference as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
                size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            )
        }
        .is_ok();
        let manager = MANAGER.with(|slot| -> Result<Rc<Manager>> {
            let mut slot = slot.borrow_mut();
            if let Some(manager) = slot.as_ref() {
                return Ok(Rc::clone(manager));
            }
            let manager = Rc::new(Manager(x::WindowsXamlManager::InitializeForCurrentThread()?));
            *slot = Some(Rc::clone(&manager));
            Ok(manager)
        })?;
        let source = Source(x::DesktopWindowXamlSource::new()?);
        let native = source.0.cast::<x::IDesktopWindowXamlSourceNative>()?;
        unsafe {
            native.AttachToWindow(window.0.0.cast()).ok()?;
        }
        let child = HWND(unsafe { native.WindowHandle()? }.cast());
        unsafe {
            let style = GetWindowLongPtrW(child, GWL_EXSTYLE);
            SetWindowLongPtrW(
                child,
                GWL_EXSTYLE,
                style | WS_EX_NOACTIVATE.0 as WindowLongPtr,
            );
            SetWindowSubclass(child, Some(window_proc), repaint as usize, thread as usize).ok()?;
        }
        Ok(Self {
            events: Vec::new(),
            root: None,
            source,
            _manager: manager,
            window,
            child,
            native_rounding,
            origin: (0, 0),
            last_scene: None,
            panel_background: None,
            _sta: PhantomData,
        })
    }

    pub(crate) fn environment(&self, anchor: Rect) -> Result<(f32, RECT)> {
        let rect = RECT {
            left: anchor.x as i32,
            top: anchor.y as i32,
            right: (anchor.x + anchor.width.max(1.0)) as i32,
            bottom: (anchor.y + anchor.height.max(1.0)) as i32,
        };
        unsafe {
            let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut info).ok()?;
            let (mut dx, mut dy) = (96, 96);
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy)?;
            Ok((dx.max(1) as f32 / 96.0, info.rcWork))
        }
    }
    pub(crate) fn window_origin(&self) -> (i32, i32) {
        self.origin
    }

    pub(crate) fn panel_corner_radius(&self) -> f32 {
        if self.native_rounding {
            WINDOW_CORNER_RADIUS
        } else {
            // A rectangular panel avoids Win10's aliased window-region edge
            // without introducing offscreen rendering or bitmap uploads.
            0.0
        }
    }
    fn measure_plain_layout(&self, request: &TextLayoutRequest) -> Result<TextMetrics> {
        let markup = format!(
            "<TextBlock xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" Text=\"{{}}{}\" FontFamily=\"{{}}{}\" FontSize=\"{}\" FontWeight=\"{}\" FontStyle=\"{}\" IsTextScaleFactorEnabled=\"False\"/>",
            escape(&request.text),
            escape(&request.font.family),
            request.font.point_size * 96.0 / 72.0,
            request.font.weight,
            if request.font.italic {
                "Italic"
            } else {
                "Normal"
            }
        );
        let element = x::XamlReader::Load(&markup)?.cast::<x::UIElement>()?;
        element.Measure(x::Size {
            width: request.max_width.unwrap_or(1_000_000.0),
            height: 10000.0,
        })?;
        let size = element.DesiredSize()?;
        Ok(TextMetrics {
            width: size.width,
            height: size.height,
            baseline: 0.0,
        })
    }

    fn set_scene(&mut self, scene: &RenderScene) -> Result<()> {
        scene
            .validate(self.capabilities())
            .map_err(|e| Error::new(E_INVALIDARG, e))?;
        if self.last_scene.as_ref() == Some(scene) {
            return Ok(());
        }
        let markup = scene_markup(scene, self.panel_corner_radius())?;
        let content = x::XamlReader::Load(&markup)?.cast::<x::UIElement>()?;
        let border = content.cast::<x::IBorder>()?;
        match &self.panel_background {
            Some((color, material, brush))
                if *color == scene.background && *material == scene.background_material =>
            {
                if let Err(error) = border.SetBackground(brush) {
                    crate::startup::event(format_args!(
                        "XAML cached panel brush unavailable; using solid background: {error}"
                    ));
                    let solid = apply_panel_background(
                        &border,
                        scene.background,
                        None,
                        |_, _| unreachable!(),
                    )?;
                    self.panel_background =
                        Some((scene.background, scene.background_material, solid));
                }
            }
            _ => {
                let brush = apply_panel_background(
                    &border,
                    scene.background,
                    scene.background_material,
                    acrylic_brush,
                )?;
                // Reuse the system material across candidate/hover updates.
                // A failed acrylic attempt is cached as solid until the palette changes.
                self.panel_background = Some((scene.background, scene.background_material, brush));
            }
        }
        if let Some(root) = &self.root {
            root.cast::<x::IBorder>()?.SetChild(&content)?;
            self.last_scene = Some(scene.clone());
            return Ok(());
        }
        let root = x::XamlReader::Load("<Border xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" Background=\"Transparent\"/>")?.cast::<x::UIElement>()?;
        root.cast::<x::IBorder>()?.SetChild(&content)?;
        let mut events = Vec::new();
        let input = super::input::source(self.window.0).ok_or_else(Error::from_thread)?;
        events
            .push(root.PointerMoved(move |_, _| emit(input, |x, y| PointerEvent::Move { x, y }))?);
        let capture_root = root.clone();
        events.push(root.PointerPressed(move |_, args| {
            if let Some(args) = args.as_ref() {
                if !args
                    .GetCurrentPoint(None::<&x::UIElement>)
                    .and_then(|p| p.Properties())
                    .and_then(|p| p.IsLeftButtonPressed())
                    .unwrap_or(false)
                {
                    return;
                }
                if let Ok(pointer) = args.Pointer() {
                    let _ = capture_root.CapturePointer(&pointer);
                }
                emit(input, |x, y| PointerEvent::LeftPress { x, y });
            }
        })?);
        let release_root = root.clone();
        events.push(root.PointerReleased(move |_, args| {
            if let Some(args) = args.as_ref()
                && args
                    .GetCurrentPoint(None::<&x::UIElement>)
                    .and_then(|p| p.Properties())
                    .and_then(|p| p.IsLeftButtonPressed())
                    .unwrap_or(true)
            {
                return;
            }
            emit(input, |x, y| PointerEvent::LeftRelease { x, y });
            let _ = release_root.ReleasePointerCaptures();
        })?);
        events.push(root.PointerExited(move |_, _| input.push(PointerEvent::Leave))?);
        events.push(root.PointerCanceled(move |_, _| input.push(PointerEvent::Cancel))?);
        events.push(root.PointerCaptureLost(move |_, _| input.push(PointerEvent::Cancel))?);
        events.push(root.PointerWheelChanged(move |_, args| {
            if let Some(args) = args.as_ref() {
                if let Ok(delta) = args
                    .GetCurrentPoint(None::<&x::UIElement>)
                    .and_then(|p| p.Properties())
                    .and_then(|p| p.MouseWheelDelta())
                {
                    emit(input, |x, y| PointerEvent::Wheel {
                        x,
                        y,
                        delta: delta.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    });
                }
            }
        })?);
        self.source.0.SetContent(&root)?;
        self.events = events;
        self.root = Some(root);
        self.last_scene = Some(scene.clone());
        Ok(())
    }
}
fn emit(source: super::input::EventSource, event: impl FnOnce(i32, i32) -> PointerEvent) {
    let mut point = POINT::default();
    if unsafe { GetCursorPos(&mut point) }.is_ok() {
        source.push(event(point.x, point.y));
    }
}
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    thread: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCHITTEST {
            // STATIC defaults to HTTRANSPARENT; the island must receive input.
            return LRESULT(HTCLIENT as isize);
        }
        if msg == WM_MOUSEACTIVATE {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        if msg == WM_DPICHANGED || msg == WM_DISPLAYCHANGE {
            let _ = PostThreadMessageW(thread as u32, id as u32, WPARAM(0), LPARAM(0));
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
impl UiRenderer for XamlIslandRenderer {
    fn surface_capabilities(&self) -> crate::ui::render::SurfaceCapabilities {
        crate::ui::render::SurfaceCapabilities {
            max_surfaces: 1,
            explicit_origin: true,
        }
    }
    type Error = Error;
    fn capabilities(&self) -> RendererCapabilities {
        RendererCapabilities {
            color_fonts: true,
            acrylic_background: true,
            font_fallback: true,
            ..Default::default()
        }
    }
    fn measure_layout(&self, request: &TextLayoutRequest) -> Result<TextMetrics> {
        request
            .validate(self.capabilities())
            .map_err(|message| Error::new(E_INVALIDARG, message))?;
        if request.flow != TextFlowSpec::default() || request.line_spacing.is_some() {
            return Err(Error::new(
                E_INVALIDARG,
                "XAML extended layout is unsupported",
            ));
        }
        self.measure_plain_layout(request)
    }
    fn present(
        &mut self,
        surface: SurfaceId,
        scene: &RenderScene,
        p: RenderPresentation,
    ) -> Result<()> {
        if surface != SurfaceId::Main {
            return Err(Error::new(E_INVALIDARG, "XAML Island supports Main only"));
        }
        #[cfg(feature = "settings-ui")]
        super::preview::attach(self.window.0)?;
        self.set_scene(scene)?;
        let (scale, work) = self.environment(p.input_position)?;
        let scale = p.scale.unwrap_or(scale);
        let width = (p.size.0 * scale).ceil().max(1.0) as i32;
        let height = (p.size.1 * scale).ceil().max(1.0) as i32;
        let origin = p.explicit_origin.unwrap_or_else(|| {
            super::placement::place_position(
                p.panel_position,
                p.input_position,
                (width as f32, height as f32),
                Rect {
                    x: work.left as f32,
                    y: work.top as f32,
                    width: (work.right - work.left) as f32,
                    height: (work.bottom - work.top) as f32,
                },
                p.placement_above,
            )
        });
        unsafe {
            SetWindowPos(
                self.window.0,
                super::placement::insert_after(),
                origin.0,
                origin.1,
                width,
                height,
                SWP_NOACTIVATE,
            )?;
            SetWindowPos(
                self.child,
                None,
                0,
                0,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
            )?;
            let _ = ShowWindow(self.window.0, SW_SHOWNOACTIVATE);
        }
        self.origin = origin;
        Ok(())
    }
    fn hide(&mut self, surface: SurfaceId) -> Result<()> {
        if surface == SurfaceId::Main {
            unsafe {
                let _ = ShowWindow(self.window.0, SW_HIDE);
            }
            if let Some(root) = &self.root {
                let _ = root.ReleasePointerCaptures();
                root.cast::<x::IBorder>()?.SetChild(None::<&x::UIElement>)?;
            }
            self.last_scene = None;
        }
        Ok(())
    }
}
fn winrt_color(color: Color) -> x::Color {
    x::Color {
        a: color.alpha,
        r: color.red,
        g: color.green,
        b: color.blue,
    }
}

fn acrylic_brush(fallback: Color, material: BackgroundMaterial) -> Result<x::Brush> {
    let BackgroundMaterial::Acrylic {
        tint,
        tint_opacity,
        luminosity_opacity,
    } = material;
    let brush = x::AcrylicBrush::new()?;
    brush.SetBackgroundSource(x::AcrylicBackgroundSource::HostBackdrop)?;
    brush
        .cast::<x::IXamlCompositionBrushBase>()?
        .SetFallbackColor(winrt_color(fallback))?;
    brush.SetTintColor(winrt_color(tint))?;
    brush.SetTintOpacity(tint_opacity as f64)?;
    brush
        .cast::<x::IAcrylicBrush2>()?
        .SetTintLuminosityOpacity(Some(luminosity_opacity as f64))?;
    brush.cast()
}

// Keep creation/configuration/attachment inside the fallback boundary. System
// policy (transparency disabled, power/graphics limits) is handled by AcrylicBrush.
fn apply_panel_background(
    panel: &x::IBorder,
    fallback: Color,
    material: Option<BackgroundMaterial>,
    create: impl FnOnce(Color, BackgroundMaterial) -> Result<x::Brush>,
) -> Result<x::Brush> {
    if let Some(material) = material {
        match create(fallback, material).and_then(|brush| {
            panel.SetBackground(&brush)?;
            Ok(brush)
        }) {
            Ok(brush) => return Ok(brush),
            Err(error) => crate::startup::event(format_args!(
                "XAML acrylic unavailable; using solid panel background: {error}"
            )),
        }
    }
    let solid = x::SolidColorBrush::CreateInstanceWithColor(winrt_color(fallback))?;
    panel.SetBackground(&solid)?;
    solid.cast()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
        .replace('{', "&#123;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}
fn color(c: Color) -> String {
    format!("#{:02X}{:02X}{:02X}{:02X}", c.alpha, c.red, c.green, c.blue)
}
fn scene_markup(scene: &RenderScene, panel_corner_radius: f32) -> Result<String> {
    use std::fmt::Write;
    let mut xml = format!(
        "<Border xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" Background=\"{}\" CornerRadius=\"{}\" Width=\"{}\" Height=\"{}\"><Canvas>",
        color(scene.background),
        panel_corner_radius,
        scene.size.width,
        scene.size.height
    );
    for node in &scene.nodes {
        match node {
            SceneNode::FillRect {
                rect: r,
                color: c,
                corner_radius,
            } => {
                let _ = write!(
                    xml,
                    "<Rectangle Canvas.Left=\"{}\" Canvas.Top=\"{}\" Width=\"{}\" Height=\"{}\" RadiusX=\"{}\" RadiusY=\"{}\" Fill=\"{}\"/>",
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    corner_radius,
                    corner_radius,
                    color(*c)
                );
            }
            SceneNode::StrokeRect {
                rect: r,
                color: c,
                width,
                corner_radius,
            } => {
                let _ = write!(
                    xml,
                    "<Rectangle Canvas.Left=\"{}\" Canvas.Top=\"{}\" Width=\"{}\" Height=\"{}\" RadiusX=\"{}\" RadiusY=\"{}\" Stroke=\"{}\" StrokeThickness=\"{}\"/>",
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    corner_radius,
                    corner_radius,
                    color(*c),
                    width
                );
            }
            SceneNode::Text {
                rect: r,
                text,
                font,
                color: c,
                flow,
                line_spacing,
                caret,
            } if *flow == TextFlowSpec::default()
                && line_spacing.is_none()
                && caret.is_none()
                && font.faces.is_empty() =>
            {
                let align = match font.align {
                    TextAlign::Leading => "Left",
                    TextAlign::Center => "Center",
                    TextAlign::Trailing => "Right",
                };
                // Prefix {} disables XAML markup-extension interpretation for
                // user-supplied values beginning with an opening brace.
                let _ = write!(
                    xml,
                    "<Border Canvas.Left=\"{}\" Canvas.Top=\"{}\" Width=\"{}\" Height=\"{}\"><TextBlock Text=\"{{}}{}\" FontFamily=\"{{}}{}\" FontSize=\"{}\" FontWeight=\"{}\" FontStyle=\"{}\" Foreground=\"{}\" TextAlignment=\"{}\" VerticalAlignment=\"Center\" TextWrapping=\"NoWrap\" TextTrimming=\"CharacterEllipsis\" IsTextScaleFactorEnabled=\"False\"/></Border>",
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    escape(text),
                    escape(&font.family),
                    font.point_size * 96.0 / 72.0,
                    font.weight,
                    if font.italic { "Italic" } else { "Normal" },
                    color(*c),
                    align
                );
            }
            _ => {
                return Err(Error::new(
                    E_NOTIMPL,
                    "XAML Island cannot represent this scene node",
                ));
            }
        }
    }
    xml.push_str("</Canvas></Border>");
    Ok(xml)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xaml_native_hidden_scene_replacement_measurement_and_shutdown() {
        if crate::ui::requirements::check("eleven").is_err() {
            println!("XAML native test skipped: Windows 10 1903 or later required");
            return;
        }
        std::thread::spawn(|| -> Result<()> {
            use windows::Win32::System::Com::*;
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            }
            struct Cleanup;
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    shutdown_thread();
                    unsafe {
                        CoUninitialize();
                    }
                }
            }
            let _cleanup = Cleanup;
            let mut msg = MSG::default();
            unsafe {
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            }
            let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
            let mut renderer = XamlIslandRenderer::new(thread, WM_APP + 101, WM_APP + 102)?;
            assert_eq!(
                unsafe { SendMessageW(renderer.window.0, WM_NCHITTEST, None, None) }.0,
                HTCLIENT as isize
            );
            assert_ne!(
                unsafe { GetWindowLongPtrW(renderer.child, GWL_EXSTYLE) } as isize
                    & WS_EX_NOACTIVATE.0 as isize,
                0
            );
            if renderer.native_rounding {
                let mut preference = DWM_WINDOW_CORNER_PREFERENCE::default();
                unsafe {
                    DwmGetWindowAttribute(
                        renderer.window.0,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        (&mut preference as *mut DWM_WINDOW_CORNER_PREFERENCE).cast(),
                        size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
                    )?;
                }
                assert_eq!(preference, DWMWCP_ROUND);
                assert_eq!(renderer.panel_corner_radius(), WINDOW_CORNER_RADIUS);
            }
            // Exercise the Windows 10 rectangular fallback even on Windows 11.
            renderer.native_rounding = false;
            assert_eq!(renderer.panel_corner_radius(), 0.0);
            let request = TextLayoutRequest {
                text: "{候选} <&\" ' 😀\njgy".into(),
                font: FontSpec::default(),
                max_width: None,
                ..Default::default()
            };
            let metrics = renderer.measure_layout(&request)?;
            assert!(metrics.width > 0.0 && metrics.height > 0.0);
            let mut scene = RenderScene {
                size: Size {
                    width: 320.0,
                    height: 80.0,
                },
                background: Color {
                    red: 243,
                    green: 243,
                    blue: 243,
                    alpha: 255,
                },
                nodes: vec![SceneNode::Text {
                    rect: Rect {
                        x: 4.0,
                        y: 4.0,
                        width: 300.0,
                        height: 60.0,
                    },
                    text: request.text.clone(),
                    font: request.font.clone(),
                    color: Color {
                        alpha: 255,
                        ..Default::default()
                    },
                    flow: Default::default(),
                    line_spacing: None,
                    caret: None,
                }],
                ..Default::default()
            };
            let material = BackgroundMaterial::Acrylic {
                tint: scene.background,
                tint_opacity: 0.75,
                luminosity_opacity: 0.92,
            };
            scene.background_material = Some(material);
            assert!(
                scene_markup(&scene, renderer.panel_corner_radius())?
                    .contains("CornerRadius=\"0\"")
            );
            assert!(scene_markup(&scene, WINDOW_CORNER_RADIUS)?.contains("CornerRadius=\"8\""));
            renderer.set_scene(&scene)?;
            let background = renderer.panel_background.as_ref().unwrap().2.clone();
            if let Ok(acrylic) = background.cast::<x::AcrylicBrush>() {
                assert_eq!(
                    acrylic.BackgroundSource()?,
                    x::AcrylicBackgroundSource::HostBackdrop
                );
                assert_eq!(acrylic.TintColor()?, winrt_color(scene.background));
                assert!((acrylic.TintOpacity()? - 0.75).abs() < 0.0001);
                assert!(
                    (acrylic
                        .cast::<x::IAcrylicBrush2>()?
                        .TintLuminosityOpacity()?
                        - 0.92)
                        .abs()
                        < 0.0001
                );
                assert_eq!(
                    acrylic
                        .cast::<x::IXamlCompositionBrushBase>()?
                        .FallbackColor()?,
                    winrt_color(scene.background)
                );
                // Exercise the system brush's built-in fallback control without
                // changing the user's global transparency/power settings.
                acrylic.SetAlwaysUseFallback(true)?;
                assert!(acrylic.AlwaysUseFallback()?);
            } else {
                assert_eq!(
                    background.cast::<x::SolidColorBrush>()?.Color()?,
                    winrt_color(scene.background)
                );
                println!("Native acrylic unavailable; renderer selected solid fallback");
            }
            // Force an API failure independently of this desktop's capabilities.
            let panel = renderer
                .root
                .as_ref()
                .unwrap()
                .cast::<x::IBorder>()?
                .Child()?
                .cast::<x::IBorder>()?;
            let solid =
                apply_panel_background(&panel, scene.background, Some(material), |_, _| {
                    Err(Error::new(E_NOINTERFACE, "test: acrylic API unavailable"))
                })?;
            assert_eq!(
                solid.cast::<x::SolidColorBrush>()?.Color()?,
                winrt_color(scene.background)
            );
            assert_eq!(panel.Background()?, solid);
            // Restore the renderer-owned cached brush for subsequent scene updates.
            panel.SetBackground(&background)?;
            unsafe {
                let region = CreateRectRgn(0, 0, 0, 0);
                assert!(!region.is_invalid());
                let kind = GetWindowRgn(renderer.window.0, region);
                let _ = DeleteObject(HGDIOBJ(region.0));
                assert_eq!(
                    kind,
                    GDI_REGION_TYPE(ERROR),
                    "rectangular fallback must not install a window region"
                );
            }
            let root = renderer.root.clone();
            scene.nodes.push(SceneNode::FillRect {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 3.0,
                    height: 16.0,
                },
                color: Color {
                    red: 255,
                    alpha: 255,
                    ..Default::default()
                },
                corner_radius: 2.0,
            });
            renderer.set_scene(&scene)?;
            assert_eq!(
                renderer.panel_background.as_ref().unwrap().2,
                background,
                "candidate updates must reuse the material brush"
            );
            assert_eq!(
                root, renderer.root,
                "scene replacement must retain the pointer event root"
            );
            renderer.hide(SurfaceId::Main)?;
            renderer.set_scene(&scene)?;
            assert!(!unsafe { IsWindowVisible(renderer.window.0) }.as_bool());
            scene.background = Color {
                red: 28,
                green: 28,
                blue: 28,
                alpha: 255,
            };
            scene.background_material = None;
            renderer.set_scene(&scene)?;
            assert_eq!(
                renderer
                    .panel_background
                    .as_ref()
                    .unwrap()
                    .2
                    .cast::<x::SolidColorBrush>()?
                    .Color()?,
                winrt_color(scene.background),
                "switching to a plain scene must remove acrylic"
            );
            drop(renderer);
            // Reinitialization during backend switching reuses the STA manager.
            drop(XamlIslandRenderer::new(thread, WM_APP + 101, WM_APP + 102)?);
            Ok(())
        })
        .join()
        .expect("XAML STA thread panicked")
        .unwrap();
    }
}
