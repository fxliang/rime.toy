//! DirectComposition + Direct2D renderer for platform-neutral UI scenes.
mod fonts;

use crate::icon::OwnedIcon;
use crate::protocol::model::Rect;
use crate::startup::{self, measure};
use crate::ui::render::{
    AntialiasMode, Color as SceneColor, CornerStyle, FontSpec as SceneFontSpec, IconResource,
    RenderPresentation, RenderScene, RendererCapabilities as SceneRendererCapabilities, SceneNode,
    SurfaceId, TextAlign, TextMetrics as SceneTextMetrics, UiRenderer,
};
use crate::ui::renderers::text::{
    FontFace, FontSlant, Insets, LineSpacing, TextFlow, TextMetrics, TextWrap,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use windows::Win32::Foundation::{
    D2DERR_RECREATE_TARGET, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F,
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_DRAWING_STATE_DESCRIPTION,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_PROPERTY_TYPE_FLOAT, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_ALIASED, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
    D2D1_TEXT_ANTIALIAS_MODE_DEFAULT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
    ID2D1Bitmap1, ID2D1DeviceContext1, ID2D1Factory2,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FLOW_DIRECTION_LEFT_TO_RIGHT,
    DWRITE_FLOW_DIRECTION_RIGHT_TO_LEFT, DWRITE_FONT_STRETCH, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STYLE_OBLIQUE,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_HIT_TEST_METRICS, DWRITE_LINE_METRICS,
    DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_READING_DIRECTION_TOP_TO_BOTTOM, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_UNICODE_RANGE, DWRITE_WORD_WRAPPING_CHARACTER, DWRITE_WORD_WRAPPING_WHOLE_WORD,
    DWriteCreateFactory, IDWriteFactory, IDWriteFactory2, IDWriteFontCollection, IDWriteTextFormat,
    IDWriteTextFormat1, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_ERROR_DEVICE_HUNG,
    DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICConvertBitmapSource,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, IsWindowVisible, RegisterClassExW, SW_HIDE,
    SW_SHOWNA, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOREDRAW, SetWindowPos, ShowWindow,
    WM_ERASEBKGND, WM_NCDESTROY, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{Error, Interface, PCWSTR, w};

type FormatCache = HashMap<(Vec<FontFace>, u32, bool), IDWriteTextFormat>;

enum SurfaceContent<'a> {
    Scene(&'a RenderScene),
}

/// DirectComposition surface and Direct2D renderer. Candidate hit testing stays
/// in scene-local coordinates and is independent of the graphics backend.
pub(crate) struct DirectCompositionRenderer {
    environment_wake: Option<(u32, u32)>,
    hwnd: HWND,
    input_position: Rect,
    d3d: ID3D11Device,
    dxgi_factory: IDXGIFactory2,
    dcomp: IDCompositionDevice,
    target: Option<IDCompositionTarget>,
    visual: IDCompositionVisual,
    d2d: ID2D1DeviceContext1,
    dwrite: IDWriteFactory,
    swap_chain: Option<IDXGISwapChain1>,
    surface_size: (u32, u32),
    origin: (f32, f32),
    window_rect: Option<(i32, i32, u32, u32)>,
    dpi: f32,
    fonts: fonts::Resources,
    icon_resources: HashMap<String, IconResource>,
    icons: RefCell<HashMap<String, ID2D1Bitmap1>>,
    surfaces: HashMap<SurfaceId, Box<DirectCompositionRenderer>>,
    #[cfg(test)]
    suppress_show: bool,
}

fn legacy_font_faces(font: &SceneFontSpec) -> Vec<FontFace> {
    if font.faces.is_empty() {
        vec![FontFace {
            family: font.family.clone(),
            weight: (font.weight != 400).then_some(font.weight),
            slant: font.italic.then_some(FontSlant::Italic),
            ..Default::default()
        }]
    } else {
        let mut faces: Vec<_> = font
            .faces
            .iter()
            .map(|face| FontFace {
                family: face.family.clone(),
                first: face.first,
                last: face.last,
                weight: Some(face.weight.unwrap_or(font.weight)),
                slant: if face.oblique {
                    Some(FontSlant::Oblique)
                } else if face.italic {
                    Some(FontSlant::Italic)
                } else if font.italic {
                    Some(FontSlant::Italic)
                } else {
                    None
                },
                stretch: face.stretch,
            })
            .collect();
        faces.push(FontFace {
            family: font.family.clone(),
            weight: Some(font.weight),
            slant: font.italic.then_some(FontSlant::Italic),
            ..Default::default()
        });
        faces
    }
}

impl DirectCompositionRenderer {
    pub fn capture_to_clipboard(&self, rect: Rect) -> windows::core::Result<()> {
        super::capture::copy_to_clipboard(self.hwnd, rect, self.origin, self.dpi / 96.0)
    }
    pub fn watch_settings(&self, thread: u32, message: u32) -> windows::core::Result<()> {
        crate::ui::theme::watch_settings(self.hwnd, thread, message)
    }
    pub fn watch_environment(&mut self, thread: u32, wake: u32) -> windows::core::Result<()> {
        crate::ui::environment::watch(self.hwnd, thread, wake)?;
        self.environment_wake = Some((thread, wake));
        Ok(())
    }

    pub fn new() -> windows::core::Result<Self> {
        crate::ui::requirements::check_renderer(
            crate::ui::requirements::Renderer::DirectComposition,
        )
        .map_err(|error| windows::core::Error::new(windows::Win32::Foundation::E_FAIL, error))?;
        let class = transparent_window_class()?;
        let title: Vec<u16> = "rime.toy candidate panel"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let hwnd = measure("ui.window.create", || unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        })?;
        let levels = [D3D_FEATURE_LEVEL_11_0];
        let d3d = measure("ui.d3d.create_device", || create_d3d_device(&levels))?;
        let dxgi_device: IDXGIDevice = d3d.cast()?;
        let dxgi_factory: IDXGIFactory2 = measure("ui.dxgi.factory", || unsafe {
            CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))
        })?;
        let d2d_factory: ID2D1Factory2 = measure("ui.d2d.factory", || unsafe {
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
        })?;
        let d2d_device = measure("ui.d2d.device", || unsafe {
            d2d_factory.CreateDevice(&dxgi_device)
        })?;
        let d2d = measure("ui.d2d.context", || unsafe {
            d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
        })?;
        unsafe {
            d2d.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let dcomp: IDCompositionDevice = measure("ui.dcomp.device", || unsafe {
            DCompositionCreateDevice(&dxgi_device)
        })?;
        let target = measure("ui.dcomp.target", || unsafe {
            dcomp.CreateTargetForHwnd(hwnd, true)
        })?;
        let visual = measure("ui.dcomp.visual", || unsafe { dcomp.CreateVisual() })?;
        unsafe {
            target.SetRoot(&visual)?;
            measure("ui.dcomp.commit", || dcomp.Commit())?;
        }
        unsafe { SetWindowSubclass(hwnd, Some(window_proc), 6, 6) }.ok()?;
        super::input::register_surface(hwnd, SurfaceId::Main);
        let dwrite: IDWriteFactory = measure("ui.dwrite.factory", || unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
        })?;
        Ok(Self {
            environment_wake: None,
            fonts: fonts::Resources::default(),
            hwnd,
            input_position: Rect::default(),
            d3d,
            dxgi_factory,
            dcomp,
            target: Some(target),
            visual,
            d2d,
            dwrite,
            swap_chain: None,
            surface_size: (0, 0),
            origin: (0.0, 0.0),
            window_rect: None,
            dpi: 96.0,
            icon_resources: HashMap::new(),
            icons: RefCell::default(),
            surfaces: HashMap::new(),
            #[cfg(test)]
            suppress_show: false,
        })
    }

    fn create_surface(&mut self, width: u32, height: u32) -> windows::core::Result<()> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width.max(1),
            Height: height.max(1),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let dxgi_device: IDXGIDevice = self.d3d.cast()?;
        let swap_chain = if let Some(swap_chain) = self.swap_chain.take() {
            // Release the D2D back-buffer bitmap before resizing; DXGI refuses
            // ResizeBuffers while any back-buffer reference is alive.
            unsafe {
                self.d2d.SetTarget(None);
            }
            unsafe {
                swap_chain.ResizeBuffers(
                    2,
                    width.max(1),
                    height.max(1),
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    Default::default(),
                )?;
            }
            swap_chain
        } else {
            unsafe {
                self.dxgi_factory
                    .CreateSwapChainForComposition(&dxgi_device, &desc, None)?
            }
        };
        let surface: IDXGISurface = unsafe { swap_chain.GetBuffer(0)? };
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: self.dpi,
            dpiY: self.dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: ManuallyDrop::new(None),
        };
        let bitmap = unsafe {
            self.d2d
                .CreateBitmapFromDxgiSurface(&surface, Some(&properties))?
        };
        unsafe {
            self.d2d.SetTarget(&bitmap);
        }
        unsafe {
            self.visual.SetContent(&swap_chain)?;
            self.target
                .as_ref()
                .ok_or_else(Error::from_thread)?
                .SetRoot(&self.visual)?;
            self.dcomp.Commit()?;
        }
        self.surface_size = (width.max(1), height.max(1));
        self.swap_chain = Some(swap_chain);
        Ok(())
    }

    fn draw_scene(
        &self,
        scene: &RenderScene,
        antialias_mode: AntialiasMode,
        corner_style: CornerStyle,
    ) -> windows::core::Result<()> {
        set_text_antialias_mode(&self.d2d, antialias_mode)?;
        let background = to_d2d_scene_color(scene.background);
        let brush = unsafe { self.d2d.CreateSolidColorBrush(&background, None)? };
        unsafe {
            self.d2d.BeginDraw();
            if scene.background.alpha == 0 {
                // Clear(None) is an explicit transparent clear for a
                // premultiplied composition surface. The Lua/WASM scene may
                // then draw any shaped panel through its own nodes.
                self.d2d.Clear(None);
            } else {
                self.d2d.Clear(Some(&background));
            }
        }
        let draw_result = scene
            .nodes
            .iter()
            .try_for_each(|node| self.draw_scene_node(node, &brush, corner_style));
        let end_result = unsafe { self.d2d.EndDraw(None, None) };
        draw_result?;
        end_result
    }

    fn present_surface(
        &mut self,
        presentation: RenderPresentation,
        content: SurfaceContent<'_>,
    ) -> Result<(), Error> {
        #[cfg(feature = "settings-ui")]
        super::preview::attach(self.hwnd)?;
        self.set_input_position(presentation.input_position);
        if let Some(scale) = presentation.scale {
            self.dpi = scale * 96.0;
            unsafe {
                self.d2d.SetDpi(self.dpi, self.dpi);
            }
        }
        let first_surface = self.swap_chain.is_none();
        let _first_frame = first_surface.then(|| startup::span("ui.first_frame"));
        let scale = self.dpi / 96.0;
        let desired_size = (
            (presentation.size.0 * scale).ceil().max(1.0) as u32,
            (presentation.size.1 * scale).ceil().max(1.0) as u32,
        );
        if (self.swap_chain.is_none() || self.surface_size != desired_size)
            && let Err(error) = {
                let _surface = first_surface.then(|| startup::span("ui.first_surface"));
                self.create_surface(desired_size.0, desired_size.1)
            }
        {
            if is_device_lost(error.code()) {
                self.recreate_device_resources()?;
            }
            return Err(error);
        }
        unsafe {
            let anchor = RECT {
                left: self.input_position.x as i32,
                top: self.input_position.y as i32,
                right: (self.input_position.x + self.input_position.width.max(1.0)) as i32,
                bottom: (self.input_position.y + self.input_position.height.max(1.0)) as i32,
            };
            let monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (x, y) = if let Some(origin) = presentation.explicit_origin {
                origin
            } else if presentation.fullscreen {
                let work = self.work_area();
                (work.x as i32, work.y as i32)
            } else if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let work = info.rcWork;
                super::placement::place_position(
                    presentation.panel_position,
                    self.input_position,
                    (desired_size.0 as f32, desired_size.1 as f32),
                    Rect {
                        x: work.left as f32,
                        y: work.top as f32,
                        width: (work.right - work.left) as f32,
                        height: (work.bottom - work.top) as f32,
                    },
                    presentation.placement_above,
                )
            } else {
                (
                    anchor.left,
                    (self.input_position.y + self.input_position.height.max(0.0)) as i32,
                )
            };
            let rect = (x, y, desired_size.0, desired_size.1);
            if self.window_rect != Some(rect) {
                startup::event(format_args!(
                    "UI WINDOW POS renderer=direct_composition old={:?} new={rect:?}",
                    self.window_rect
                ));
                SetWindowPos(
                    self.hwnd,
                    super::placement::insert_after(),
                    x,
                    y,
                    desired_size.0 as i32,
                    desired_size.1 as i32,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOREDRAW,
                )?;
                self.window_rect = Some(rect);
                self.origin = (x as f32, y as f32);
            }
        }
        let present_result = {
            let _draw = first_surface.then(|| startup::span("ui.first_draw"));
            match content {
                SurfaceContent::Scene(scene) => self.draw_scene(
                    scene,
                    presentation.antialias_mode,
                    presentation.corner_style,
                ),
            }
        }
        .and_then(|()| unsafe {
            let _present = first_surface.then(|| startup::span("ui.first_present"));
            self.swap_chain
                .as_ref()
                .ok_or_else(Error::from_thread)?
                .Present(1, DXGI_PRESENT(0))
                .ok()
        });
        if let Err(error) = present_result {
            if is_device_lost(error.code()) {
                // Rebuild graphics once; this frame is skipped and the next
                // input update redraws without retrying inside the hook.
                self.recreate_device_resources()?;
                return Err(error);
            }
            return Err(error);
        }
        // A re-shown panel must never flash its previous position or content.
        unsafe {
            #[cfg(test)]
            let show = !self.suppress_show;
            #[cfg(not(test))]
            let show = true;
            if show && !IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
            }
        }
        if first_surface {
            startup::event("UI FIRST FRAME PRESENTED");
        }
        Ok(())
    }

    fn draw_scene_fill(
        &self,
        rect: Rect,
        radius: f32,
        color: SceneColor,
        corner_style: CornerStyle,
    ) -> windows::core::Result<()> {
        let brush = unsafe {
            self.d2d
                .CreateSolidColorBrush(&to_d2d_scene_color(color), None)?
        };
        unsafe {
            if corner_style != CornerStyle::Circular {
                let path = rounded_corner_path(&self.d2d, rect, radius, [true; 4], corner_style)?;
                self.d2d.FillGeometry(&path, &brush, None);
            } else {
                self.d2d
                    .FillRoundedRectangle(&rounded_rect(rect, radius), &brush);
            }
        }
        Ok(())
    }

    fn draw_scene_stroke(
        &self,
        rect: Rect,
        radius: f32,
        width: f32,
        color: SceneColor,
        corner_style: CornerStyle,
    ) -> windows::core::Result<()> {
        let brush = unsafe {
            self.d2d
                .CreateSolidColorBrush(&to_d2d_scene_color(color), None)?
        };
        unsafe {
            if corner_style != CornerStyle::Circular {
                let path = rounded_corner_path(&self.d2d, rect, radius, [true; 4], corner_style)?;
                self.d2d.DrawGeometry(&path, &brush, width, None);
            } else {
                self.d2d
                    .DrawRoundedRectangle(&rounded_rect(rect, radius), &brush, width, None);
            }
        }
        Ok(())
    }

    fn draw_scene_shadow(
        &self,
        rect: Rect,
        radius: f32,
        blur: f32,
        offset: (f32, f32),
        color: SceneColor,
        corner_style: CornerStyle,
    ) -> windows::core::Result<()> {
        if blur <= 0.0 || color.alpha == 0 {
            return Ok(());
        }
        draw_shadow(
            &self.d2d,
            rect,
            radius,
            blur,
            offset,
            color,
            corner_style,
            [true; 4],
        )
    }

    fn draw_icon_resource(
        &self,
        resource: &str,
        rect: Rect,
        opacity: f32,
    ) -> windows::core::Result<()> {
        let mut cache = self.icons.borrow_mut();
        if let std::collections::hash_map::Entry::Vacant(entry) = cache.entry(resource.into()) {
            let pixels = (rect.width * self.dpi / 96.0).round() as u32;
            let resource = self.icon_resources.get(resource).ok_or_else(|| {
                Error::new(
                    windows::core::HRESULT(0x80004001u32 as i32),
                    "unregistered icon resource",
                )
            })?;
            let source = icon_source(resource, pixels)?;
            entry.insert(unsafe { self.d2d.CreateBitmapFromWicBitmap(&source, None)? });
        }
        let dest = D2D_RECT_F {
            left: rect.x,
            top: rect.y,
            right: rect.x + rect.width,
            bottom: rect.y + rect.height,
        };
        unsafe {
            self.d2d.DrawBitmap(
                &cache[resource],
                Some(&dest),
                opacity,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        }
        Ok(())
    }

    fn draw_scene_node(
        &self,
        node: &SceneNode,
        brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
        corner_style: CornerStyle,
    ) -> windows::core::Result<()> {
        match node {
            SceneNode::RoundedCorners { corners, child } => {
                let (rect, radius, color, stroke) = match child.as_ref() {
                    SceneNode::FillRect {
                        rect,
                        corner_radius,
                        color,
                    } => (*rect, *corner_radius, *color, None),
                    SceneNode::StrokeRect {
                        rect,
                        corner_radius,
                        color,
                        width,
                    } => (*rect, *corner_radius, *color, Some(*width)),
                    SceneNode::Shadow {
                        rect,
                        corner_radius,
                        color,
                        blur,
                        offset,
                    } => {
                        return draw_shadow(
                            &self.d2d,
                            *rect,
                            *corner_radius,
                            *blur,
                            *offset,
                            *color,
                            corner_style,
                            *corners,
                        );
                    }
                    _ => {
                        return Err(Error::new(
                            windows::Win32::Foundation::E_INVALIDARG,
                            "invalid per-corner primitive",
                        ));
                    }
                };
                let path = rounded_corner_path(&self.d2d, rect, radius, *corners, corner_style)?;
                unsafe {
                    brush.SetColor(&to_d2d_scene_color(color));
                    if let Some(width) = stroke {
                        self.d2d.DrawGeometry(&path, brush, width, None);
                    } else {
                        self.d2d.FillGeometry(&path, brush, None);
                    }
                }
                Ok(())
            }
            SceneNode::FillRect {
                rect,
                color,
                corner_radius,
            } => self.draw_scene_fill(*rect, *corner_radius, *color, corner_style),
            SceneNode::StrokeLine {
                start,
                end,
                color,
                width,
            } => {
                unsafe {
                    brush.SetColor(&to_d2d_scene_color(*color));
                    self.d2d.DrawLine(
                        windows_numerics::Vector2 {
                            x: start.0,
                            y: start.1,
                        },
                        windows_numerics::Vector2 { x: end.0, y: end.1 },
                        brush,
                        *width,
                        None,
                    );
                }
                Ok(())
            }
            SceneNode::StrokeRect {
                rect,
                color,
                width,
                corner_radius,
            } => self.draw_scene_stroke(*rect, *corner_radius, *width, *color, corner_style),
            SceneNode::Shadow {
                rect,
                color,
                blur,
                offset,
                corner_radius,
            } => {
                self.draw_scene_shadow(*rect, *corner_radius, *blur, *offset, *color, corner_style)
            }
            SceneNode::Text {
                rect: bounds,
                text,
                font,
                color,
                flow: text_flow,
                line_spacing,
                caret,
            } => {
                let faces = legacy_font_faces(font);
                let flow = TextFlow {
                    vertical: text_flow.vertical,
                    left_to_right: text_flow.left_to_right,
                    wrap: match text_flow.wrap {
                        crate::ui::render::TextWrapMode::None => TextWrap::None,
                        crate::ui::render::TextWrapMode::Character(limit) => {
                            TextWrap::Character(limit)
                        }
                        crate::ui::render::TextWrapMode::WholeWord(limit) => {
                            TextWrap::WholeWord(limit)
                        }
                    },
                    spacing: line_spacing.map_or(LineSpacing::Natural, |spacing| {
                        LineSpacing::Explicit {
                            height: spacing.height,
                            baseline: spacing.baseline,
                        }
                    }),
                    ..Default::default()
                };
                let layout = self.text_layout(
                    text,
                    &faces,
                    font.point_size * 96.0 / 72.0,
                    flow,
                    (bounds.width, bounds.height),
                )?;
                super::hwnd_direct2d::apply_font_faces(&layout, text, font)?;
                unsafe {
                    layout.SetTextAlignment(match font.align {
                        TextAlign::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
                        TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                        TextAlign::Trailing => DWRITE_TEXT_ALIGNMENT_TRAILING,
                    })?;
                }
                if color.alpha != 0 {
                    unsafe {
                        brush.SetColor(&to_d2d_scene_color(*color));
                        self.d2d.DrawTextLayout(
                            windows_numerics::Vector2 {
                                x: bounds.x,
                                y: bounds.y,
                            },
                            &layout,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        );
                    }
                }
                if let Some(caret) = caret {
                    let mut caret_bounds = caret_rect(&layout, caret.position, text_flow.vertical)?;
                    caret_bounds.x = caret_bounds
                        .x
                        .clamp(0.0, (bounds.width - caret_bounds.width).max(0.0));
                    caret_bounds.y = caret_bounds
                        .y
                        .clamp(0.0, (bounds.height - caret_bounds.height).max(0.0));
                    caret_bounds.x += bounds.x;
                    caret_bounds.y += bounds.y;
                    self.draw_scene_fill(caret_bounds, 0.0, caret.color, corner_style)?;
                }
                Ok(())
            }
            SceneNode::Clip {
                rect: bounds,
                children,
            } => {
                unsafe {
                    self.d2d.PushAxisAlignedClip(
                        &to_d2d_rect(*bounds),
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                }
                let result = children
                    .iter()
                    .try_for_each(|child| self.draw_scene_node(child, brush, corner_style));
                unsafe {
                    self.d2d.PopAxisAlignedClip();
                }
                result
            }
            SceneNode::Image {
                rect: bounds,
                resource,
                opacity,
            } => self.draw_icon_resource(resource, *bounds, *opacity),
        }
    }

    fn recreate_device_resources(&mut self) -> windows::core::Result<()> {
        self.icons.get_mut().clear();
        unsafe {
            self.d2d.SetTarget(None);
        }
        self.swap_chain = None;
        self.surface_size = (0, 0);
        // A DComp target owns the HWND composition binding. Release that
        // binding before asking a new device for a target on the same HWND;
        // keeping the old COM field alive makes CreateTargetForHwnd fail with
        // DCOMPOSITION_ERROR_WINDOW_ALREADY_COMPOSED.
        if let Some(target) = self.target.take() {
            unsafe {
                target.SetRoot(None)?;
            }
            drop(target);
        }

        let d3d = create_d3d_device(&[D3D_FEATURE_LEVEL_11_0])?;
        let dxgi_device: IDXGIDevice = d3d.cast()?;
        let d2d_factory: ID2D1Factory2 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_device)? };
        let d2d = unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)? };
        unsafe {
            d2d.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let dcomp: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device)? };
        let target = unsafe { dcomp.CreateTargetForHwnd(self.hwnd, true)? };
        let visual = unsafe { dcomp.CreateVisual()? };
        unsafe {
            target.SetRoot(&visual)?;
            dcomp.Commit()?;
        }
        self.d3d = d3d;
        self.dcomp = dcomp;
        self.target = Some(target);
        self.visual = visual;
        self.d2d = d2d;
        Ok(())
    }

    fn text_layout(
        &self,
        value: &str,
        faces: &[FontFace],
        size: f32,
        flow: TextFlow,
        bounds: (f32, f32),
    ) -> windows::core::Result<IDWriteTextLayout> {
        let key = (faces.to_vec(), size.to_bits(), flow.vertical);
        let cached = self.fonts.formats.borrow().get(&key).cloned();
        let format = if let Some(format) = cached {
            format
        } else {
            let format = create_text_format_with_collection(
                &self.dwrite,
                faces,
                size,
                flow.vertical,
                self.fonts.collection.as_ref(),
            )?;
            let mut formats = self.fonts.formats.borrow_mut();
            // Fullscreen probes multiple point sizes on each update.
            if formats.len() >= 128 {
                formats.clear();
            }
            formats.insert(key, format.clone());
            format
        };
        create_layout(&self.dwrite, &format, value, flow, bounds)
    }
}

fn transparent_window_class() -> windows::core::Result<PCWSTR> {
    let module = unsafe { GetModuleHandleW(None)? };
    let instance = HINSTANCE(module.0);
    let class_name = w!("rime.toy.direct-composition.transparent");
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        hInstance: instance,
        lpfnWndProc: Some(transparent_window_proc),
        lpszClassName: class_name,
        // No class brush: the HWND has no background of its own. All visible
        // pixels come from the DirectComposition visual.
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&class);
    }
    Ok(class_name)
}

unsafe extern "system" fn transparent_window_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

fn draw_shadow(
    context: &ID2D1DeviceContext1,
    rect: Rect,
    radius: f32,
    blur: f32,
    offset: (f32, f32),
    color: SceneColor,
    corner_style: CornerStyle,
    corners: [bool; 4],
) -> windows::core::Result<()> {
    unsafe {
        let padding = (3.0 * blur).ceil();
        let size = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
            width: rect.width.max(1.0) + padding * 2.0,
            height: rect.height.max(1.0) + padding * 2.0,
        };
        let target = context.CreateCompatibleRenderTarget(
            Some(&size),
            None,
            None,
            windows::Win32::Graphics::Direct2D::D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS(0),
        )?;
        let brush_color = to_d2d_scene_color(color);
        let brush = target.CreateSolidColorBrush(&brush_color, None)?;
        let shadow_rect = Rect {
            x: padding,
            y: padding,
            ..rect
        };
        let path = if corner_style != CornerStyle::Circular || corners != [true; 4] {
            Some(rounded_corner_path(
                context,
                shadow_rect,
                radius,
                corners,
                corner_style,
            )?)
        } else {
            None
        };
        target.BeginDraw();
        target.Clear(Some(&to_d2d_scene_color(SceneColor::TRANSPARENT)));
        if let Some(path) = path {
            target.FillGeometry(&path, &brush, None);
        } else {
            target.FillRoundedRectangle(&rounded_rect(shadow_rect, radius), &brush);
        }
        target.EndDraw(None, None)?;
        let bitmap = target.GetBitmap()?;
        let effect = context.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        effect.SetInput(0, &bitmap, true);
        let value = blur.to_ne_bytes();
        effect.SetValue(
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
            D2D1_PROPERTY_TYPE_FLOAT,
            &value,
        )?;
        let image = effect.GetOutput()?;
        let origin = windows_numerics::Vector2 {
            x: rect.x + offset.0 - padding,
            y: rect.y + offset.1 - padding,
        };
        context.DrawImage(
            &image,
            Some(&origin),
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            windows::Win32::Graphics::Direct2D::Common::D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
    }
    Ok(())
}

fn rounded_rect(rect: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: rect.x,
            top: rect.y,
            right: rect.x + rect.width,
            bottom: rect.y + rect.height,
        },
        radiusX: radius.min(rect.width / 2.0).max(0.0),
        radiusY: radius.min(rect.height / 2.0).max(0.0),
    }
}

/// A continuous-corner approximation using a cubic whose curvature eases in
/// from the straight edge. It has the same bounding box as the legacy arc but
/// avoids the visible tangent jump at the edge/corner join.
fn rounded_corner_path(
    context: &ID2D1DeviceContext1,
    rect: Rect,
    radius: f32,
    corners: [bool; 4],
    style: CornerStyle,
) -> windows::core::Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
    use windows::Win32::Graphics::Direct2D::{
        Common::D2D_SIZE_F, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    };
    let radius = radius.min(rect.width / 2.0).min(rect.height / 2.0).max(0.0);
    let radii = corners.map(|rounded| if rounded { radius } else { 0.0 });
    let [tl, tr, br, bl] = radii;
    let q = if style == CornerStyle::Legacy {
        0.382
    } else {
        0.42
    };
    let (l, t, r, b) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    let p = |x, y| windows_numerics::Vector2 { x, y };
    let factory = unsafe { context.GetFactory()? };
    let path = unsafe { factory.CreatePathGeometry()? };
    let sink = unsafe { path.Open()? };
    unsafe {
        sink.BeginFigure(p(l + tl, t), D2D1_FIGURE_BEGIN_FILLED);
        for (radius, start, end, control1, control2) in [
            (
                tr,
                p(r - tr, t),
                p(r, t + tr),
                p(r - tr * q, t),
                p(r, t + tr * q),
            ),
            (
                br,
                p(r, b - br),
                p(r - br, b),
                p(r, b - br * q),
                p(r - br * q, b),
            ),
            (
                bl,
                p(l + bl, b),
                p(l, b - bl),
                p(l + bl * q, b),
                p(l, b - bl * q),
            ),
            (
                tl,
                p(l, t + tl),
                p(l + tl, t),
                p(l, t + tl * q),
                p(l + tl * q, t),
            ),
        ] {
            sink.AddLine(start);
            if radius == 0.0 {
                sink.AddLine(end);
            } else if style != CornerStyle::Circular {
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: control1,
                    point2: control2,
                    point3: end,
                });
            } else {
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: end,
                    size: D2D_SIZE_F {
                        width: radius,
                        height: radius,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
            }
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
    }
    Ok(path)
}

pub(super) fn icon_source(
    resource: &IconResource,
    pixels: u32,
) -> windows::core::Result<IWICBitmapSource> {
    let factory: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    if let Some(path) = &resource.path {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let decoded = (|| unsafe {
            use windows::Win32::{
                Foundation::GENERIC_READ, Graphics::Imaging::WICDecodeMetadataCacheOnLoad,
            };
            let decoder = factory.CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )?;
            let frame = decoder.GetFrame(0)?;
            let mut width = 0;
            let mut height = 0;
            frame.GetSize(&mut width, &mut height)?;
            if width > 4096 || height > 4096 {
                return Err(Error::new(
                    windows::Win32::Foundation::E_INVALIDARG,
                    "image exceeds pixel limit",
                ));
            }
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame)
        })();
        if let Ok(source) = decoded {
            return Ok(source);
        }
        if resource.fallback.is_empty() {
            return decoded;
        }
    }
    let decode = |handle: OwnedIcon| unsafe {
        let bitmap = factory.CreateBitmapFromHICON(handle.0)?;
        WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &bitmap)
    };
    if let Some(handle) = resource
        .path
        .as_deref()
        .and_then(|path| OwnedIcon::from_file(path, pixels))
        && let Ok(source) = decode(handle)
    {
        return Ok(source);
    }
    decode(OwnedIcon::from_ico(resource.fallback, pixels)?)
}

fn caret_rect(
    layout: &IDWriteTextLayout,
    position: u32,
    vertical: bool,
) -> windows::core::Result<Rect> {
    let (mut x, mut y) = (0.0, 0.0);
    let mut metrics = DWRITE_HIT_TEST_METRICS::default();
    unsafe {
        layout.HitTestTextPosition(position, false, &mut x, &mut y, &mut metrics)?;
    }
    Ok(Rect {
        x,
        y,
        width: if vertical {
            metrics.width.max(1.0)
        } else {
            1.0
        },
        height: if vertical {
            1.0
        } else {
            metrics.height.max(1.0)
        },
    })
}

fn set_text_antialias_mode(
    context: &ID2D1DeviceContext1,
    mode: AntialiasMode,
) -> windows::core::Result<()> {
    // Set after binding the target, including the first frame after device loss.
    let mode = match mode {
        AntialiasMode::Default => D2D1_TEXT_ANTIALIAS_MODE_DEFAULT,
        AntialiasMode::ClearType => D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
        AntialiasMode::Grayscale => D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
        AntialiasMode::Aliased => D2D1_TEXT_ANTIALIAS_MODE_ALIASED,
    };
    unsafe {
        if context.GetTextAntialiasMode() == mode {
            return Ok(());
        }
        context.SetTextAntialiasMode(mode);
        // Some contexts retain DEFAULT despite the setter, or carry custom
        // rendering parameters (e.g. OUTLINE is incompatible with ClearType).
        // Restore the requested mode with D2D-selected rendering parameters.
        if context.GetTextAntialiasMode() != mode
            || (mode != D2D1_TEXT_ANTIALIAS_MODE_DEFAULT
                && context.GetTextRenderingParams().is_ok())
        {
            let state = context.GetFactory()?.CreateDrawingStateBlock(None, None)?;
            context.SaveDrawingState(&state);
            let mut desc = D2D1_DRAWING_STATE_DESCRIPTION::default();
            state.GetDescription(&mut desc);
            desc.textAntialiasMode = mode;
            state.SetDescription(&desc);
            state.SetTextRenderingParams(None);
            context.RestoreDrawingState(&state);
        }
    }
    Ok(())
}

fn create_text_format_with_collection(
    dwrite: &IDWriteFactory,
    faces: &[FontFace],
    size: f32,
    vertical: bool,
    collection: Option<&IDWriteFontCollection>,
) -> windows::core::Result<IDWriteTextFormat> {
    let family: Vec<u16> = faces
        .first()
        .map(|f| {
            // A real base family would also supply glyphs outside a restricted
            // first mapping. Let DirectWrite consult the ordered fallback list.
            if f.first != 0 || f.last != 0x10ffff {
                "_InvalidFontName_"
            } else {
                f.family.as_str()
            }
        })
        .unwrap_or("Segoe UI")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let weight = faces
        .iter()
        .rev()
        .find_map(|f| f.weight)
        .map_or(DWRITE_FONT_WEIGHT_NORMAL, |n| DWRITE_FONT_WEIGHT(n.into()));
    let stretch = faces
        .iter()
        .rev()
        .find_map(|f| f.stretch)
        .map_or(DWRITE_FONT_STRETCH_NORMAL, |n| {
            DWRITE_FONT_STRETCH(n.into())
        });
    let slant = match faces.iter().rev().find_map(|f| f.slant) {
        Some(FontSlant::Italic) => DWRITE_FONT_STYLE_ITALIC,
        Some(FontSlant::Oblique) => DWRITE_FONT_STYLE_OBLIQUE,
        _ => DWRITE_FONT_STYLE_NORMAL,
    };
    unsafe {
        let base_collection = if fonts::contains(collection, PCWSTR(family.as_ptr()))? {
            collection
        } else {
            None
        };
        let format = dwrite.CreateTextFormat(
            PCWSTR(family.as_ptr()),
            base_collection,
            weight,
            slant,
            stretch,
            size,
            w!(""),
        )?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        format
            .SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_NO_WRAP)?;
        if vertical {
            format.SetReadingDirection(DWRITE_READING_DIRECTION_TOP_TO_BOTTOM)?;
            format.SetFlowDirection(DWRITE_FLOW_DIRECTION_RIGHT_TO_LEFT)?;
        }
        let factory: IDWriteFactory2 = dwrite.cast()?;
        let builder = factory.CreateFontFallbackBuilder()?;
        for face in faces {
            let name: Vec<u16> = face.family.encode_utf16().chain(Some(0)).collect();
            if fonts::contains(collection, PCWSTR(name.as_ptr()))? {
                builder.AddMapping(
                    &[DWRITE_UNICODE_RANGE {
                        first: face.first,
                        last: face.last,
                    }],
                    &[name.as_ptr()],
                    collection,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    1.0,
                )?;
            }
            builder.AddMapping(
                &[DWRITE_UNICODE_RANGE {
                    first: face.first,
                    last: face.last,
                }],
                &[name.as_ptr()],
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                1.0,
            )?;
        }
        builder.AddMappings(&factory.GetSystemFontFallback()?)?;
        let extended: IDWriteTextFormat1 = format.cast()?;
        extended.SetFontFallback(&builder.CreateFontFallback()?)?;
        Ok(format)
    }
}

fn to_d2d_rect(rect: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.width,
        bottom: rect.y + rect.height,
    }
}

fn to_d2d_scene_color(color: SceneColor) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: color.red as f32 / 255.0,
        g: color.green as f32 / 255.0,
        b: color.blue as f32 / 255.0,
        a: color.alpha as f32 / 255.0,
    }
}

fn create_layout(
    factory: &IDWriteFactory,
    format: &IDWriteTextFormat,
    value: &str,
    flow: TextFlow,
    (mut width, mut height): (f32, f32),
) -> windows::core::Result<IDWriteTextLayout> {
    let wrapping = match flow.wrap {
        TextWrap::None => None,
        TextWrap::Character(limit) => Some((limit, DWRITE_WORD_WRAPPING_CHARACTER)),
        TextWrap::WholeWord(limit) => Some((limit, DWRITE_WORD_WRAPPING_WHOLE_WORD)),
    };
    if let Some((limit, _)) = wrapping {
        if flow.vertical {
            height = limit;
        } else {
            width = limit;
        }
    }
    let text: Vec<_> = value.encode_utf16().collect();
    unsafe {
        let layout = factory.CreateTextLayout(&text, format, width.max(1.0), height.max(1.0))?;
        // Keep the cached format immutable: adjacent runs can have different
        // wrapping policies even when their font family and size match.
        if let Some((_, policy)) = wrapping {
            layout.SetWordWrapping(policy)?;
        }
        if flow.vertical && flow.left_to_right {
            layout.SetFlowDirection(DWRITE_FLOW_DIRECTION_LEFT_TO_RIGHT)?;
        }
        // Use the actual line count so both wrapped and explicitly broken
        // text keep DirectWrite's natural spacing in automatic mode.
        let lines = if flow.spacing == LineSpacing::Automatic {
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            metrics.lineCount
        } else {
            1
        };
        if let Some((height, baseline)) = flow.uniform(format.GetFontSize(), lines) {
            layout.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, height, baseline)?;
        }
        Ok(layout)
    }
}

fn measure_layout(layout: IDWriteTextLayout, flow: TextFlow) -> windows::core::Result<TextMetrics> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics)? };
    let extent = (
        metrics.widthIncludingTrailingWhitespace.ceil().max(1.0),
        metrics.height.ceil().max(1.0),
    );
    // The measuring box initially spans 65536 DIPs. Tighten its cross axis
    // before reading ink extents (also anchors RTL columns at the right edge).
    // Keep the wrapping axis untouched to preserve the chosen line breaks.
    unsafe {
        if flow.vertical || flow.wrap == TextWrap::None {
            layout.SetMaxWidth(extent.0)?;
        }
        if !flow.vertical || flow.wrap == TextWrap::None {
            layout.SetMaxHeight(extent.1)?;
        }
        let mut single = [DWRITE_LINE_METRICS::default()];
        let mut multiple;
        let lines: &mut [_] = if metrics.lineCount <= 1 {
            &mut single
        } else {
            multiple = vec![DWRITE_LINE_METRICS::default(); metrics.lineCount as usize];
            &mut multiple
        };
        let mut count = 0;
        layout.GetLineMetrics(Some(lines), &mut count)?;
        let baseline = lines[0].baseline;
        let ink = layout.GetOverhangMetrics()?;
        let overhang = Insets {
            left: ink.left.max(0.0),
            top: ink.top.max(0.0),
            right: (ink.right + layout.GetMaxWidth() - extent.0).max(0.0),
            bottom: (ink.bottom + layout.GetMaxHeight() - extent.1).max(0.0),
        };
        Ok(TextMetrics {
            extent,
            baseline,
            line_count: count,
            overhang,
        })
    }
}

impl UiRenderer for DirectCompositionRenderer {
    type Error = Error;

    fn surface_capabilities(&self) -> crate::ui::render::SurfaceCapabilities {
        crate::ui::render::SurfaceCapabilities {
            max_surfaces: 8,
            explicit_origin: true,
        }
    }
    fn surface_ids(&self) -> Vec<SurfaceId> {
        std::iter::once(SurfaceId::Main)
            .chain(self.surfaces.keys().copied())
            .collect()
    }
    fn retain_surfaces(&mut self, visible: &[SurfaceId]) -> Result<(), Self::Error> {
        if !visible.contains(&SurfaceId::Main) {
            self.set_visible(false)?;
        }
        self.surfaces.retain(|id, _| visible.contains(id));
        Ok(())
    }
    fn capabilities(&self) -> SceneRendererCapabilities {
        SceneRendererCapabilities {
            per_corner_rounding: true,
            acrylic_background: false,
            vertical_text: true,
            text_wrapping: true,
            color_fonts: true,
            font_fallback: true,
            shadows: true,
            images: true,
            clipping: true,
            transparent_surfaces: true,
            explicit_line_spacing: true,
            custom_font_fallback: true,
        }
    }

    fn measure_layout(
        &self,
        request: &crate::ui::render::TextLayoutRequest,
    ) -> Result<SceneTextMetrics, Self::Error> {
        request
            .validate(self.capabilities())
            .map_err(|message| Error::new(windows::Win32::Foundation::E_INVALIDARG, message))?;
        let faces = legacy_font_faces(&request.font);
        let flow = TextFlow {
            vertical: request.flow.vertical,
            left_to_right: request.flow.left_to_right,
            wrap: match request.flow.wrap {
                crate::ui::render::TextWrapMode::Character(limit) => TextWrap::Character(limit),
                crate::ui::render::TextWrapMode::WholeWord(limit) => TextWrap::WholeWord(limit),
                crate::ui::render::TextWrapMode::None => request
                    .max_width
                    .map(TextWrap::WholeWord)
                    .unwrap_or(TextWrap::None),
            },
            spacing: request
                .line_spacing
                .map(|spacing| LineSpacing::Explicit {
                    height: spacing.height,
                    baseline: spacing.baseline,
                })
                .unwrap_or_default(),
            ..Default::default()
        };
        let width = match flow.wrap {
            TextWrap::Character(v) | TextWrap::WholeWord(v) => v,
            _ => request.max_width.unwrap_or(65536.0),
        };
        let bounds = (width, 65536.0);
        let layout = self.text_layout(
            &request.text,
            &faces,
            request.font.point_size * 96.0 / 72.0,
            flow,
            bounds,
        )?;
        super::hwnd_direct2d::apply_font_faces(&layout, &request.text, &request.font)?;
        let metrics = measure_layout(layout, flow)?;
        Ok(SceneTextMetrics {
            width: metrics.extent.0,
            height: metrics.extent.1,
            baseline: metrics.baseline,
        })
    }

    fn present(
        &mut self,
        surface: SurfaceId,
        scene: &RenderScene,
        presentation: crate::ui::render::RenderPresentation,
    ) -> Result<(), Self::Error> {
        scene
            .validate(self.capabilities())
            .map_err(|message| Error::new(windows::Win32::Foundation::E_INVALIDARG, message))?;
        if surface != SurfaceId::Main {
            if !self.surfaces.contains_key(&surface) {
                if self.surfaces.len() >= 8 {
                    return Err(Error::new(
                        windows::Win32::Foundation::E_INVALIDARG,
                        "renderer surface count exceeded",
                    ));
                }
                let mut child = Box::new(Self::new()?);
                if let Some((thread, wake)) = self.environment_wake {
                    child.watch_environment(thread, wake)?;
                }
                child.configure_icon_resources(self.icon_resources.clone());
                #[cfg(test)]
                let child = {
                    let mut child = child;
                    child.suppress_show = self.suppress_show;
                    child
                };
                super::input::register_surface(child.hwnd, surface);
                self.surfaces.insert(surface, child);
            }
            return self
                .surfaces
                .get_mut(&surface)
                .unwrap()
                .present_surface(presentation, SurfaceContent::Scene(scene));
        }
        self.present_surface(presentation, SurfaceContent::Scene(scene))
    }

    fn repaint(
        &mut self,
        surface: SurfaceId,
        scene: &RenderScene,
        presentation: crate::ui::render::RenderPresentation,
    ) -> Result<(), Self::Error> {
        // A local repaint may change the frame size (hover/press decoration),
        // so it shares the resize/placement path; unchanged rects skip SetWindowPos.
        self.present(surface, scene, presentation)
    }

    fn hide(&mut self, surface: SurfaceId) -> Result<(), Self::Error> {
        if surface == SurfaceId::Main {
            self.set_visible(false)?;
        } else if let Some(child) = self.surfaces.get_mut(&surface) {
            child.set_visible(false)?;
        }
        Ok(())
    }
}

fn create_d3d_device(
    levels: &[windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL],
) -> windows::core::Result<ID3D11Device> {
    let mut last_error = Error::from_thread();
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device = None;
        let result = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        };
        match result {
            Ok(()) => return device.ok_or_else(Error::from_thread),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

fn is_device_lost(code: windows::core::HRESULT) -> bool {
    code == D2DERR_RECREATE_TARGET
        || code == DXGI_ERROR_DEVICE_REMOVED
        || code == DXGI_ERROR_DEVICE_RESET
        || code == DXGI_ERROR_DEVICE_HUNG
}

impl DirectCompositionRenderer {
    #[cfg(test)]
    pub(crate) fn set_suppress_show(&mut self, suppress: bool) {
        self.suppress_show = suppress;
    }
    #[cfg(test)]
    pub(crate) fn surface_hwnd(&self, surface: SurfaceId) -> Option<HWND> {
        if surface == SurfaceId::Main {
            Some(self.hwnd)
        } else {
            self.surfaces.get(&surface).map(|child| child.hwnd)
        }
    }
    pub(crate) fn surface_origin(&self, surface: SurfaceId) -> Option<(i32, i32)> {
        let renderer = if surface == SurfaceId::Main {
            self
        } else {
            self.surfaces.get(&surface)?
        };
        renderer
            .window_rect
            .map(|_| (renderer.origin.0 as i32, renderer.origin.1 as i32))
    }
    pub(crate) fn surface_scale(&self, surface: SurfaceId) -> Option<f32> {
        if surface == SurfaceId::Main {
            Some(self.scale())
        } else {
            self.surfaces.get(&surface).map(|child| child.scale())
        }
    }
    pub(crate) fn configure_fonts(&mut self, files: &[std::path::PathBuf]) -> std::io::Result<()> {
        self.fonts.configure(&self.dwrite, files)
    }
    pub(crate) fn configure_icon_resources(&mut self, resources: HashMap<String, IconResource>) {
        if self.icon_resources != resources {
            self.icons.get_mut().clear();
            for child in self.surfaces.values_mut() {
                child.configure_icon_resources(resources.clone());
            }
            self.icon_resources = resources;
        }
    }
    pub(crate) fn measure_text(
        &self,
        text: &str,
        faces: &[FontFace],
        size: f32,
        flow: TextFlow,
    ) -> windows::core::Result<TextMetrics> {
        let layout = self.text_layout(text, faces, size, flow, (65536.0, 65536.0))?;
        measure_layout(layout, flow)
    }

    pub(crate) fn work_area(&self) -> Rect {
        let anchor = RECT {
            left: self.input_position.x as i32,
            top: self.input_position.y as i32,
            right: (self.input_position.x + self.input_position.width.max(1.0)) as i32,
            bottom: (self.input_position.y + self.input_position.height.max(1.0)) as i32,
        };
        let monitor = unsafe { MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            let r = info.rcWork;
            let scale = self.dpi / 96.0;
            Rect {
                x: r.left as f32,
                y: r.top as f32,
                width: (r.right - r.left) as f32 / scale,
                height: (r.bottom - r.top) as f32 / scale,
            }
        } else {
            Rect {
                x: 0.0,
                y: 0.0,
                width: 900.0,
                height: 600.0,
            }
        }
    }

    pub(crate) fn window_origin(&self) -> (f32, f32) {
        self.origin
    }
    pub(crate) fn scale(&self) -> f32 {
        self.dpi / 96.0
    }
    pub(crate) fn set_input_position(&mut self, rect: Rect) {
        self.input_position = rect;
        let anchor = RECT {
            left: rect.x as i32,
            top: rect.y as i32,
            right: (rect.x + rect.width.max(1.0)) as i32,
            bottom: (rect.y + rect.height.max(1.0)) as i32,
        };
        let monitor = unsafe { MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST) };
        let (mut x, mut y) = (96, 96);
        if unsafe {
            windows::Win32::UI::HiDpi::GetDpiForMonitor(
                monitor,
                windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI,
                &mut x,
                &mut y,
            )
        }
        .is_ok()
        {
            let dpi = (y as f32).max(96.0);
            if self.dpi != dpi {
                self.surface_size = (0, 0);
                self.icons.get_mut().clear();
            }
            self.dpi = dpi;
            unsafe {
                self.d2d.SetDpi(dpi, dpi);
            }
        }
    }
    pub(crate) fn set_visible(&mut self, visible: bool) -> windows::core::Result<()> {
        // Showing is deferred to `present_surface`: the window appears only
        // after it was moved and its new frame presented.
        if !visible {
            self.window_rect = None;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        Ok(())
    }
}

impl Drop for DirectCompositionRenderer {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: windows::Win32::Foundation::WPARAM,
    lp: windows::Win32::Foundation::LPARAM,
    wake: usize,
    _thread: usize,
) -> windows::Win32::Foundation::LRESULT {
    unsafe {
        if msg == WM_ERASEBKGND {
            // The HWND has no paint background. DirectComposition owns every
            // visible pixel; letting the STATIC class erase first can expose a
            // black rectangle on systems that repaint between commits.
            return windows::Win32::Foundation::LRESULT(1);
        }
        if let Some(result) = super::input::handle_message(hwnd, msg, wp, lp) {
            return result;
        }
        if msg == WM_NCDESTROY {
            super::input::unregister_surface(hwnd);
            let _ = windows::Win32::UI::Shell::RemoveWindowSubclass(hwnd, Some(window_proc), wake);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::render::Size;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    #[test]
    fn per_corner_paths_and_shadow_scenes_render_at_fractional_dpi() -> windows::core::Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        let _apartment = Apartment;
        let mut renderer = DirectCompositionRenderer::new()?;
        renderer.set_suppress_show(true);
        let rect = Rect {
            x: 12.0,
            y: 12.0,
            width: 60.0,
            height: 40.0,
        };
        let color = SceneColor {
            red: 40,
            green: 80,
            blue: 120,
            alpha: 160,
        };
        for style in [
            CornerStyle::Legacy,
            CornerStyle::Circular,
            CornerStyle::Continuous,
        ] {
            for mask in 0..16 {
                let corners = std::array::from_fn(|i| mask & (1 << i) != 0);
                let path = rounded_corner_path(&renderer.d2d, rect, 10.0, corners, style)?;
                for (i, (x, y)) in [
                    (12.25, 12.25),
                    (71.75, 12.25),
                    (71.75, 51.75),
                    (12.25, 51.75),
                ]
                .into_iter()
                .enumerate()
                {
                    let inside = unsafe {
                        path.FillContainsPoint(windows_numerics::Vector2 { x, y }, None, 0.01)?
                    };
                    assert_eq!(
                        inside.as_bool(),
                        !corners[i],
                        "{style:?} mask={mask} corner={i}"
                    );
                }
                let scene = RenderScene {
                    size: Size {
                        width: 100.0,
                        height: 80.0,
                    },
                    nodes: [
                        SceneNode::Shadow {
                            rect,
                            color,
                            blur: 3.0,
                            offset: (-2.0, 3.0),
                            corner_radius: 10.0,
                        },
                        SceneNode::FillRect {
                            rect,
                            color,
                            corner_radius: 10.0,
                        },
                        SceneNode::StrokeRect {
                            rect,
                            color,
                            width: 1.0,
                            corner_radius: 10.0,
                        },
                    ]
                    .into_iter()
                    .map(|child| SceneNode::RoundedCorners {
                        corners,
                        child: Box::new(child),
                    })
                    .collect(),
                    ..Default::default()
                };
                for scale in [1.0, 1.25, 1.5] {
                    renderer.present(
                        SurfaceId::Main,
                        &scene,
                        RenderPresentation {
                            size: (100.0, 80.0),
                            scale: Some(scale),
                            corner_style: style,
                            explicit_origin: Some((0, 0)),
                            ..Default::default()
                        },
                    )?;
                }
            }
        }
        Ok(())
    }

    #[test]
    fn registered_icon_keys_are_opaque_and_propagate_to_surfaces() -> windows::core::Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe {
                    CoUninitialize();
                }
            }
        }
        let _apartment = Apartment;
        let mut renderer = DirectCompositionRenderer::new()?;
        renderer.set_suppress_show(true);
        renderer.configure_icon_resources(HashMap::from([(
            "toolbar/tool".into(),
            IconResource {
                path: Some("nonexistent-test-icon.ico".into()),
                fallback: include_bytes!("../../../resource/en.ico"),
                revision: 0,
            },
        )]));
        let scene = RenderScene {
            size: Size {
                width: 24.0,
                height: 24.0,
            },
            nodes: vec![SceneNode::Image {
                rect: Rect {
                    x: 4.0,
                    y: 4.0,
                    width: 16.0,
                    height: 16.0,
                },
                resource: "toolbar/tool".into(),
                opacity: 1.0,
            }],
            ..Default::default()
        };
        let presentation = RenderPresentation {
            size: (24.0, 24.0),
            explicit_origin: Some((100, 100)),
            ..Default::default()
        };
        let id = SurfaceId::Custom(17);
        renderer.present(id, &scene, presentation)?;
        assert!(
            renderer.surfaces[&id]
                .icons
                .borrow()
                .contains_key("toolbar/tool")
        );
        let mut updated = renderer.icon_resources.clone();
        updated.get_mut("toolbar/tool").unwrap().revision = 1;
        renderer.configure_icon_resources(updated);
        assert!(renderer.surfaces[&id].icons.borrow().is_empty());
        renderer.present(id, &scene, presentation)?;
        assert!(!renderer.surfaces[&id].icons.borrow().is_empty());
        renderer.configure_icon_resources(HashMap::new());
        assert!(renderer.surfaces[&id].icons.borrow().is_empty());
        assert!(renderer.present(id, &scene, presentation).is_err());
        renderer.retain_surfaces(&[])?;
        assert!(!renderer.surfaces.contains_key(&id));
        Ok(())
    }
}
