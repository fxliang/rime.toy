//! Windows HWND, DirectComposition and Direct2D host implementation.
mod fonts;

use super::settings::{AntialiasMode, FontFace, FontSlant};
use crate::icon::OwnedIcon;
use crate::protocol::model::{Rect, SchemaIcons};
use crate::startup::{self, measure};
use crate::ui::backends::legacy::{
    Color, CompositionSurfaceConfig, CornerStyle, DirectCompositionHost, DrawCommand, Frame,
    Insets, LineSpacing, StatusIcon, TextFlow, TextMetrics, TextWrap,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HMODULE, HWND, POINT, RECT};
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
    DWRITE_READING_DIRECTION_TOP_TO_BOTTOM, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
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
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetCursorPos, HWND_TOPMOST, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE,
    SWP_NOOWNERZORDER, SetWindowPos, ShowWindow, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{Error, Interface, PCWSTR, w};

type FormatCache = HashMap<(Vec<FontFace>, u32, bool), IDWriteTextFormat>;

/// DirectComposition surface and Direct2D renderer. Candidate hit testing stays
/// in frame-local coordinates and is independent of the graphics backend.
pub struct WindowsCompositionHost {
    hwnd: HWND,
    input_position: Rect,
    d3d: ID3D11Device,
    dxgi_factory: IDXGIFactory2,
    dcomp: IDCompositionDevice,
    target: IDCompositionTarget,
    visual: IDCompositionVisual,
    d2d: ID2D1DeviceContext1,
    dwrite: IDWriteFactory,
    swap_chain: Option<IDXGISwapChain1>,
    surface_size: (u32, u32),
    origin: (f32, f32),
    dpi: f32,
    fonts: fonts::Resources,
    schema_icons: SchemaIcons,
    icons: RefCell<HashMap<StatusIcon, ID2D1Bitmap1>>,
}

impl WindowsCompositionHost {
    pub fn capture_to_clipboard(&self, rect: Rect) -> windows::core::Result<()> {
        super::capture::copy_to_clipboard(self.hwnd, rect, self.origin, self.dpi / 96.0)
    }
    pub fn watch_settings(&self, thread: u32, message: u32) -> windows::core::Result<()> {
        super::theme::watch_settings(self.hwnd, thread, message)
    }

    pub fn new() -> windows::core::Result<Self> {
        let class: Vec<u16> = "STATIC".encode_utf16().chain(Some(0)).collect();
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
        let dwrite: IDWriteFactory = measure("ui.dwrite.factory", || unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
        })?;
        Ok(Self {
            fonts: fonts::Resources::default(),
            hwnd,
            input_position: Rect::default(),
            d3d,
            dxgi_factory,
            dcomp,
            target,
            visual,
            d2d,
            dwrite,
            swap_chain: None,
            surface_size: (0, 0),
            origin: (0.0, 0.0),
            dpi: 96.0,
            schema_icons: SchemaIcons::default(),
            icons: RefCell::default(),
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
            self.target.SetRoot(&self.visual)?;
            self.dcomp.Commit()?;
        }
        self.surface_size = (width.max(1), height.max(1));
        self.swap_chain = Some(swap_chain);
        Ok(())
    }

    fn draw(&self, frame: &Frame<IDWriteTextLayout>) -> windows::core::Result<()> {
        set_text_antialias_mode(&self.d2d, frame.antialias_mode)?;
        unsafe {
            self.d2d.BeginDraw();
        }
        let transparent = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        unsafe {
            self.d2d.Clear(Some(&transparent));
        }
        let result = frame
            .commands
            .iter()
            .try_for_each(|command| self.draw_command(command, frame.corner_style));
        unsafe {
            self.d2d.EndDraw(None, None)?;
        }
        result
    }

    fn recreate_device_resources(&mut self) -> windows::core::Result<()> {
        self.icons.get_mut().clear();
        unsafe {
            self.d2d.SetTarget(None);
        }
        self.swap_chain = None;
        self.surface_size = (0, 0);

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
        self.target = target;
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

    fn draw_command(
        &self,
        command: &DrawCommand<IDWriteTextLayout>,
        corner_style: CornerStyle,
    ) -> windows::core::Result<()> {
        match command {
            DrawCommand::Clear(_) => {}
            DrawCommand::StatusIcon { icon, rect } => {
                let mut cache = self.icons.borrow_mut();
                if let std::collections::hash_map::Entry::Vacant(entry) = cache.entry(*icon) {
                    let pixels = (rect.width * self.dpi / 96.0).round() as u32;
                    let source = icon_source(*icon, &self.schema_icons, pixels)?;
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
                        &cache[icon],
                        Some(&dest),
                        1.0,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                }
            }
            DrawCommand::FillRoundedRect {
                rect,
                radius,
                color,
            } => {
                let brush_color = to_d2d_color(*color);
                let brush = unsafe { self.d2d.CreateSolidColorBrush(&brush_color, None)? };
                unsafe {
                    if corner_style == CornerStyle::Continuous {
                        let path = continuous_corner_path(&self.d2d, *rect, *radius)?;
                        self.d2d.FillGeometry(&path, &brush, None);
                    } else {
                        let rounded = rounded_rect(*rect, *radius);
                        self.d2d.FillRoundedRectangle(&rounded, &brush);
                    }
                }
            }
            DrawCommand::StrokeRoundedRect {
                rect,
                radius,
                width,
                color,
            } => {
                let brush_color = to_d2d_color(*color);
                let brush = unsafe { self.d2d.CreateSolidColorBrush(&brush_color, None)? };
                unsafe {
                    if corner_style == CornerStyle::Continuous {
                        let path = continuous_corner_path(&self.d2d, *rect, *radius)?;
                        self.d2d.DrawGeometry(&path, &brush, *width, None);
                    } else {
                        let rounded = rounded_rect(*rect, *radius);
                        self.d2d
                            .DrawRoundedRectangle(&rounded, &brush, *width, None);
                    }
                }
            }
            DrawCommand::Shadow {
                rect,
                radius,
                blur,
                offset,
                color,
            } => {
                self.draw_shadow(*rect, *radius, *blur, *offset, *color, corner_style)?;
            }
            DrawCommand::Text {
                origin,
                color,
                metrics,
                flow,
                caret,
                ..
            } => {
                let layout = &metrics.layout;
                let bounds = metrics.extent;
                // Color fonts may paint their own glyph colors even with a
                // transparent brush. Keep the independently colored caret.
                if !color.is_transparent() {
                    let brush_color = to_d2d_color(*color);
                    let brush = unsafe { self.d2d.CreateSolidColorBrush(&brush_color, None)? };
                    unsafe {
                        self.d2d.DrawTextLayout(
                            windows_numerics::Vector2 {
                                x: origin.0,
                                y: origin.1,
                            },
                            layout,
                            &brush,
                            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        );
                    }
                }
                if let Some((position, color)) = caret {
                    let mut rect = caret_rect(layout, *position, flow.vertical)?;
                    // Keep an end-of-line caret inside the measured text box.
                    rect.x = rect.x.clamp(0.0, (bounds.0 - rect.width).max(0.0));
                    rect.y = rect.y.clamp(0.0, (bounds.1 - rect.height).max(0.0));
                    rect.x += origin.0;
                    rect.y += origin.1;
                    self.draw_command(
                        &DrawCommand::FillRoundedRect {
                            rect,
                            radius: 0.0,
                            color: *color,
                        },
                        corner_style,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn draw_shadow(
        &self,
        rect: Rect,
        radius: f32,
        blur: f32,
        offset: (f32, f32),
        color: Color,
        corner_style: CornerStyle,
    ) -> windows::core::Result<()> {
        if blur <= 0.0 || color.is_transparent() {
            return Ok(());
        }
        draw_shadow(&self.d2d, rect, radius, blur, offset, color, corner_style)
    }
}

fn draw_shadow(
    context: &ID2D1DeviceContext1,
    rect: Rect,
    radius: f32,
    blur: f32,
    offset: (f32, f32),
    color: Color,
    corner_style: CornerStyle,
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
        let brush_color = to_d2d_color(color);
        let brush = target.CreateSolidColorBrush(&brush_color, None)?;
        let shadow_rect = Rect {
            x: padding,
            y: padding,
            ..rect
        };
        let path = if corner_style == CornerStyle::Continuous {
            Some(continuous_corner_path(context, shadow_rect, radius)?)
        } else {
            None
        };
        target.BeginDraw();
        target.Clear(Some(&to_d2d_color(Color::TRANSPARENT)));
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
fn continuous_corner_path(
    context: &ID2D1DeviceContext1,
    rect: Rect,
    radius: f32,
) -> windows::core::Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
    let radius = radius.min(rect.width / 2.0).min(rect.height / 2.0).max(0.0);
    let l = rect.x;
    let t = rect.y;
    let r = rect.x + rect.width;
    let b = rect.y + rect.height;
    let factory = unsafe { context.GetFactory()? };
    let path = unsafe { factory.CreatePathGeometry()? };
    let sink = unsafe { path.Open()? };
    let p = |x: f32, y: f32| windows_numerics::Vector2 { x, y };
    let q = radius * 0.42;
    unsafe {
        sink.SetFillMode(windows::Win32::Graphics::Direct2D::Common::D2D1_FILL_MODE_WINDING);
        sink.BeginFigure(p(l + radius, t), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(p(r - radius, t));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: p(r - q, t),
            point2: p(r, t + q),
            point3: p(r, t + radius),
        });
        sink.AddLine(p(r, b - radius));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: p(r, b - q),
            point2: p(r - q, b),
            point3: p(r - radius, b),
        });
        sink.AddLine(p(l + radius, b));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: p(l + q, b),
            point2: p(l, b - q),
            point3: p(l, b - radius),
        });
        sink.AddLine(p(l, t + radius));
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: p(l, t + q),
            point2: p(l + q, t),
            point3: p(l + radius, t),
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
    }
    Ok(path)
}

fn icon_source(
    icon: StatusIcon,
    schema: &SchemaIcons,
    pixels: u32,
) -> windows::core::Result<IWICBitmapSource> {
    let (path, fallback): (_, &[u8]) = match icon {
        StatusIcon::Chinese => (
            schema.chinese.as_deref(),
            include_bytes!("../../../../resource/zh.ico"),
        ),
        StatusIcon::Ascii => (
            schema.ascii.as_deref(),
            include_bytes!("../../../../resource/en.ico"),
        ),
        StatusIcon::Full => (
            schema.full.as_deref(),
            include_bytes!("../../../../resource/full.ico"),
        ),
        StatusIcon::Half => (
            schema.half.as_deref(),
            include_bytes!("../../../../resource/half.ico"),
        ),
        StatusIcon::Reload => (None, include_bytes!("../../../../resource/reload.ico")),
    };
    let factory: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let decode = |handle: OwnedIcon| unsafe {
        let bitmap = factory.CreateBitmapFromHICON(handle.0)?;
        WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &bitmap)
    };
    if let Some(handle) = path.and_then(|path| OwnedIcon::from_file(path, pixels))
        && let Ok(source) = decode(handle)
    {
        return Ok(source);
    }
    decode(OwnedIcon::from_ico(fallback, pixels)?)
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

#[cfg(test)]
fn create_text_format(
    dwrite: &IDWriteFactory,
    faces: &[FontFace],
    size: f32,
    vertical: bool,
) -> windows::core::Result<IDWriteTextFormat> {
    create_text_format_with_collection(dwrite, faces, size, vertical, None)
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

fn to_d2d_color(Color(red, green, blue, alpha): Color) -> D2D1_COLOR_F {
    let alpha = alpha as f32 / 255.0;
    D2D1_COLOR_F {
        r: red as f32 / 255.0,
        g: green as f32 / 255.0,
        b: blue as f32 / 255.0,
        a: alpha,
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

fn measure_layout(
    layout: IDWriteTextLayout,
    flow: TextFlow,
) -> windows::core::Result<TextMetrics<IDWriteTextLayout>> {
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
            layout,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_reversed_rows_keep_glyph_layout_and_caret_geometry() {
        use super::super::{CompositionStyle, layout::compose_measured};
        use crate::protocol::model::{Candidate, InputContext, InputStatus, Text};
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        let mut style = CompositionStyle::default();
        style.reversed = true;
        style.vertical_right_to_left = true;
        let input = InputContext {
            preedit: Text {
                value: "code😀".into(),
                cursor: Some(4),
                ..Default::default()
            },
            candidates: ["一", "两行\n候选", "末项"]
                .into_iter()
                .map(|s| Candidate {
                    label: "1".into(),
                    comment: "注".into(),
                    text: s.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let frame = compose_measured(
            &input,
            &InputStatus::default(),
            &style,
            |s, faces, size, flow| {
                let format = create_text_format(&factory, faces, size, flow.vertical)?;
                measure_layout(
                    create_layout(&factory, &format, s, flow, (65536.0, 65536.0))?,
                    flow,
                )
            },
        )
        .unwrap();
        assert!(frame.candidate_hits[0].1.y > frame.candidate_hits[2].1.y);
        for command in &frame.commands {
            if let DrawCommand::Text {
                value,
                origin,
                metrics,
                caret,
                size,
                faces,
                flow,
                ..
            } = command
            {
                if let Some((position, _)) = caret {
                    let r = caret_rect(&metrics.layout, *position, false).unwrap();
                    assert!(origin.1 > frame.candidate_hits[0].1.y);
                    // Native caret height can exceed the automatic line box;
                    // drawing clamps its origin. Moving a block must preserve
                    // the original layout-local geometry, not reshape it.
                    let format = create_text_format(&factory, faces, *size, false).unwrap();
                    let rebuilt =
                        create_layout(&factory, &format, value, *flow, metrics.extent).unwrap();
                    assert_eq!(r, caret_rect(&rebuilt, *position, false).unwrap());
                } else if let Some(index) = input.candidates.iter().position(|c| &c.text == value) {
                    let hit = frame.candidate_hits[index].1;
                    assert!(origin.1 >= hit.y && origin.1 + metrics.extent.1 <= hit.y + hit.height);
                }
            }
        }
    }

    #[test]
    fn native_page_glyphs_reuse_layouts_and_match_click_geometry_in_six_layouts() {
        use super::super::{CompositionLayout, CompositionStyle, layout::compose_measured};
        use crate::protocol::model::{Candidate, InputContext, InputStatus, Text};
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        let input = InputContext {
            preedit: Text::new("code😀"),
            page: 1,
            candidates: vec![
                Candidate {
                    text: "候选".into(),
                    ..Default::default()
                };
                3
            ],
            ..Default::default()
        };
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for ltr in [false, true] {
                let mut style = CompositionStyle {
                    layout,
                    vertical_text_left_to_right: ltr,
                    ..Default::default()
                };
                style.colors.previous_page = Color(1, 2, 3, 255);
                style.colors.next_page = Color(4, 5, 6, 255);
                let frame = compose_measured(
                    &input,
                    &InputStatus::default(),
                    &style,
                    |s, faces, size, flow| {
                        let format = create_text_format(&factory, faces, size, flow.vertical)?;
                        measure_layout(
                            create_layout(&factory, &format, s, flow, (65536.0, 65536.0))?,
                            flow,
                        )
                    },
                )
                .unwrap();
                assert_eq!(frame.page_hits.len(), 2);
                let mut found = 0;
                for command in &frame.commands {
                    if let DrawCommand::Text {
                        value,
                        origin,
                        size,
                        faces,
                        metrics,
                        flow,
                        ..
                    } = command
                        && (value == "<" || value == ">")
                    {
                        found += 1;
                        let rect = Rect {
                            x: origin.0,
                            y: origin.1,
                            width: metrics.extent.0,
                            height: metrics.extent.1,
                        };
                        assert!(frame.page_hits.contains(&(value == ">", rect)));
                        assert_eq!(flow.vertical, layout.is_vertical_text());
                        let format =
                            create_text_format(&factory, faces, *size, flow.vertical).unwrap();
                        let rebuilt = measure_layout(
                            create_layout(&factory, &format, value, *flow, metrics.extent).unwrap(),
                            *flow,
                        )
                        .unwrap();
                        assert_eq!(metrics.extent, rebuilt.extent);
                        let mut native = DWRITE_TEXT_METRICS::default();
                        unsafe { metrics.layout.GetMetrics(&mut native).unwrap() };
                        assert!(native.width > 0.0 && native.height > 0.0);
                    }
                }
                assert_eq!(found, 2);
            }
        }
    }

    #[test]
    fn native_mark_layout_is_measured_once_and_reused_for_drawing() {
        use super::super::{CompositionLayout, CompositionStyle, layout::compose_measured};
        use crate::protocol::model::{Candidate, InputContext, InputStatus};
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        let input = InputContext {
            candidates: vec![
                Candidate {
                    label: "1".into(),
                    text: "候选".into(),
                    ..Default::default()
                };
                2
            ],
            highlighted: 1,
            ..Default::default()
        };
        for layout in [
            CompositionLayout::Vertical,
            CompositionLayout::Horizontal,
            CompositionLayout::VerticalText,
            CompositionLayout::VerticalFullscreen,
            CompositionLayout::HorizontalFullscreen,
            CompositionLayout::VerticalTextFullscreen,
        ] {
            for ltr in [false, true] {
                let mut style = CompositionStyle {
                    layout,
                    mark_text: "◆😀".into(),
                    vertical_text_left_to_right: ltr,
                    ..Default::default()
                };
                style.colors.highlighted_mark = Color(13, 57, 91, 255);
                let frame = compose_measured(
                    &input,
                    &InputStatus::default(),
                    &style,
                    |s, faces, size, flow| {
                        let format = create_text_format(&factory, faces, size, flow.vertical)?;
                        measure_layout(
                            create_layout(&factory, &format, s, flow, (65536.0, 65536.0))?,
                            flow,
                        )
                    },
                )
                .unwrap();
                let mut found = 0;
                for command in &frame.commands {
                    if let DrawCommand::Text {
                        value,
                        origin,
                        size,
                        faces,
                        metrics,
                        flow,
                        color,
                        ..
                    } = command
                        && *color == style.colors.highlighted_mark
                    {
                        found += 1;
                        assert_eq!(value, "◆😀");
                        assert_eq!(flow.vertical, layout.is_vertical_text());
                        let format =
                            create_text_format(&factory, faces, *size, flow.vertical).unwrap();
                        let rebuilt = measure_layout(
                            create_layout(&factory, &format, value, *flow, metrics.extent).unwrap(),
                            *flow,
                        )
                        .unwrap();
                        assert_eq!(metrics.extent, rebuilt.extent);
                        let hit = frame.candidate_hits[1].1;
                        assert!(origin.0 >= hit.x - 0.01 && origin.1 >= hit.y - 0.01);
                        assert!(origin.0 + metrics.extent.0 <= hit.x + hit.width + 0.01);
                        assert!(origin.1 + metrics.extent.1 <= hit.y + hit.height + 0.01);
                        let mut native = DWRITE_TEXT_METRICS::default();
                        unsafe { metrics.layout.GetMetrics(&mut native).unwrap() };
                        assert!(native.width > 0.0 && native.height > 0.0);
                    }
                }
                assert_eq!(found, 1);
            }
        }
    }

    #[test]
    fn native_shadow_blurs_alpha_and_preserves_signed_offset_at_multiple_dpi()
    -> windows::core::Result<()> {
        use windows::Win32::Graphics::Direct2D::{
            Common::D2D_SIZE_U, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_MAP_OPTIONS_READ,
        };
        let device = create_d3d_device(&[D3D_FEATURE_LEVEL_11_0])?;
        let dxgi: IDXGIDevice = device.cast()?;
        unsafe {
            let factory: ID2D1Factory2 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let context = factory
                .CreateDevice(&dxgi)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            for dpi in [96.0, 144.0, 192.0] {
                let scale = dpi / 96.0;
                let size = D2D_SIZE_U {
                    width: (128.0 * scale) as u32,
                    height: (96.0 * scale) as u32,
                };
                let props = |bitmap_options| D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi,
                    dpiY: dpi,
                    bitmapOptions: bitmap_options,
                    colorContext: ManuallyDrop::new(None),
                };
                let target = context.CreateBitmap(
                    size,
                    None,
                    0,
                    &props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
                )?;
                let staging = context.CreateBitmap(
                    size,
                    None,
                    0,
                    &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
                )?;
                context.SetTarget(&target);
                context.SetDpi(dpi, dpi);
                for corner in [CornerStyle::Circular, CornerStyle::Continuous] {
                    for offset in [(-6.0, -4.0), (6.0, 4.0)] {
                        context.BeginDraw();
                        context.Clear(Some(&to_d2d_color(Color::TRANSPARENT)));
                        draw_shadow(
                            &context,
                            Rect {
                                x: 40.0,
                                y: 32.0,
                                width: 32.0,
                                height: 24.0,
                            },
                            8.0,
                            3.0,
                            offset,
                            Color(80, 120, 200, 160),
                            corner,
                        )?;
                        context.EndDraw(None, None)?;
                        staging.CopyFromBitmap(None, &target, None)?;
                        let map = staging.Map(D2D1_MAP_OPTIONS_READ)?;
                        let mut total = 0_u64;
                        let mut weighted_x = 0_u64;
                        let mut outside = false;
                        for y in 0..size.height {
                            let row = std::slice::from_raw_parts(
                                map.bits.add((y * map.pitch) as usize),
                                size.width as usize * 4,
                            );
                            for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
                                let alpha = px[3] as u64;
                                total += alpha;
                                weighted_x += x as u64 * alpha;
                                assert!(px[..3].iter().all(|&v| v <= px[3]));
                                let (x, y) = (x as f32 / scale, y as f32 / scale);
                                outside |= alpha > 0
                                    && (x < 40.0 + offset.0
                                        || x >= 72.0 + offset.0
                                        || y < 32.0 + offset.1
                                        || y >= 56.0 + offset.1);
                            }
                        }
                        staging.Unmap()?;
                        assert!(outside && total > 0, "{corner:?} {dpi}");
                        let center = weighted_x as f32 / total as f32 / scale;
                        assert!((center - (56.0 + offset.0)).abs() < 1.0, "{center} {dpi}");
                    }
                }
                context.SetTarget(None);
            }
        }
        Ok(())
    }

    #[test]
    fn native_font_modifiers_apply_to_the_role_and_preserve_range_fallback()
    -> windows::core::Result<()> {
        use super::super::settings::parse_font_faces;
        use windows::Win32::Graphics::DirectWrite::{
            DWRITE_FONT_STRETCH_CONDENSED, DWRITE_FONT_WEIGHT_LIGHT, DWRITE_FONT_WEIGHT_SEMI_BOLD,
        };
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let styled = parse_font_faces(
            "Segoe UI Emoji:30:39:bold:italic, Arial:semi_bold:condensed, Microsoft YaHei",
        )
        .unwrap();
        let other =
            parse_font_faces("Segoe UI Emoji:30:39:light, Arial:oblique, Microsoft YaHei").unwrap();
        for vertical in [false, true] {
            let format = create_text_format(&factory, &styled, 18.0, vertical)?;
            let alternate = create_text_format(&factory, &other, 18.0, vertical)?;
            unsafe {
                assert_eq!(format.GetFontWeight(), DWRITE_FONT_WEIGHT_SEMI_BOLD);
                assert_eq!(format.GetFontStretch(), DWRITE_FONT_STRETCH_CONDENSED);
                assert_eq!(format.GetFontStyle(), DWRITE_FONT_STYLE_ITALIC);
                assert_eq!(alternate.GetFontWeight(), DWRITE_FONT_WEIGHT_LIGHT);
                assert_eq!(alternate.GetFontStretch(), DWRITE_FONT_STRETCH_NORMAL);
                assert_eq!(alternate.GetFontStyle(), DWRITE_FONT_STYLE_OBLIQUE);
                format.cast::<IDWriteTextFormat1>()?.GetFontFallback()?;
            }
            let flow = TextFlow {
                vertical,
                spacing: LineSpacing::Automatic,
                ..Default::default()
            };
            let m = measure_layout(
                create_layout(&factory, &format, "1ABC中文😀", flow, (65536., 65536.))?,
                flow,
            )?;
            assert_eq!(m.line_count, 1);
            assert!(m.extent.0 > 0.0 && m.extent.1 > 0.0);
            assert!(m.overhang.left.is_finite() && m.overhang.right.is_finite());
        }
        Ok(())
    }

    #[test]
    fn native_restricted_primary_does_not_override_out_of_range_latin() -> windows::core::Result<()>
    {
        use super::super::settings::parse_font_faces;
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let width = |chain: &str, text: &str| -> windows::core::Result<f32> {
            let faces = parse_font_faces(chain).unwrap();
            let format = create_text_format(&factory, &faces, 24.0, false)?;
            let flow = TextFlow::default();
            let layout = create_layout(&factory, &format, text, flow, (65536.0, 65536.0))?;
            Ok(measure_layout(layout, flow)?.extent.0)
        };
        let chain = "Courier New:30:39:bold, Arial";
        assert_eq!(width(chain, "WWWW")?, width("Arial:bold", "WWWW")?);
        assert_eq!(width(chain, "1234")?, width("Courier New:bold", "1234")?);
        Ok(())
    }

    #[test]
    fn native_antialias_modes_render_into_premultiplied_bitmap_without_window()
    -> windows::core::Result<()> {
        use super::super::settings::BackendSettings;
        use windows::Win32::Graphics::Direct2D::{
            Common::D2D_SIZE_U, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_MAP_OPTIONS_READ,
        };
        let device = create_d3d_device(&[D3D_FEATURE_LEVEL_11_0])?;
        let dxgi: IDXGIDevice = device.cast()?;
        let size = D2D_SIZE_U {
            width: 128,
            height: 48,
        };
        let props = |bitmap_options| D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: bitmap_options,
            colorContext: ManuallyDrop::new(None),
        };
        unsafe {
            let factory: ID2D1Factory2 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let context = factory
                .CreateDevice(&dxgi)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let target = context.CreateBitmap(
                size,
                None,
                0,
                &props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
            )?;
            let staging = context.CreateBitmap(
                size,
                None,
                0,
                &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
            )?;
            context.SetTarget(&target);
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = create_text_format(&dwrite, &[FontFace::default()], 24.0, false)?;
            let layout = create_layout(&dwrite, &format, "Ag", TextFlow::default(), (128.0, 48.0))?;
            let brush = context.CreateSolidColorBrush(&to_d2d_color(Color(0, 0, 0, 255)), None)?;
            for (name, expected) in [
                ("aliased", D2D1_TEXT_ANTIALIAS_MODE_ALIASED),
                ("grayscale", D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE),
                ("default", D2D1_TEXT_ANTIALIAS_MODE_DEFAULT),
                ("cleartype", D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE),
            ] {
                let config: BackendSettings =
                    toml::from_str(&format!("[style]\nantialias_mode='{name}'")).unwrap();
                let mode = config.resolve().unwrap().antialias_mode;
                set_text_antialias_mode(&context, mode)?;
                assert_eq!(context.GetTextAntialiasMode(), expected);
                context.BeginDraw();
                context.Clear(Some(&to_d2d_color(Color(255, 255, 255, 255))));
                context.DrawTextLayout(
                    windows_numerics::Vector2 { x: 4.0, y: 4.0 },
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                context.EndDraw(None, None)?;
                staging.CopyFromBitmap(None, &target, None)?;
                let map = staging.Map(D2D1_MAP_OPTIONS_READ)?;
                let mut dark = false;
                let mut intermediate = false;
                for row in 0..size.height {
                    // Read the blue channel, skipping any padding between rows.
                    let bytes = std::slice::from_raw_parts(
                        map.bits.add((row * map.pitch) as usize),
                        size.width as usize * 4,
                    );
                    for &b in bytes.iter().step_by(4) {
                        dark |= b < 64;
                        intermediate |= b != 0 && b != 255;
                    }
                }
                staging.Unmap()?;
                assert!(dark, "{name}");
                if name == "aliased" {
                    assert!(!intermediate);
                }
                if name == "grayscale" {
                    assert!(intermediate);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn status_icons_decode_with_alpha_and_schema_override_without_a_window() {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        }
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        let _apartment = Apartment;
        let pixels = |kind, schema: &SchemaIcons, size| {
            let source = icon_source(kind, schema, size).unwrap();
            let mut data = vec![0u8; (size * size * 4) as usize];
            unsafe {
                source
                    .CopyPixels(std::ptr::null(), size * 4, &mut data)
                    .unwrap()
            };
            let (rgba, _) = data.as_chunks::<4>();
            assert!(rgba.iter().any(|px| px[3] > 128));
            assert!(rgba.iter().all(|px| px[..3].iter().all(|v| *v <= px[3])));
            data
        };
        let defaults = SchemaIcons::default();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let custom = SchemaIcons {
            chinese: Some(root.join("resource/en.ico")),
            ascii: Some(root.join("resource/resource.h")),
            full: Some(root.join("resource/rime.toy.ico")),
            ..Default::default()
        };
        for size in [32, 48, 64] {
            let mut images = std::collections::HashSet::new();
            for kind in [
                StatusIcon::Chinese,
                StatusIcon::Ascii,
                StatusIcon::Full,
                StatusIcon::Half,
                StatusIcon::Reload,
            ] {
                assert!(images.insert(pixels(kind, &defaults, size)));
            }
            let ascii = pixels(StatusIcon::Ascii, &defaults, size);
            assert!(pixels(StatusIcon::Chinese, &custom, size) == ascii);
            assert!(pixels(StatusIcon::Ascii, &custom, size) == ascii);
            // The five legacy status icons are opaque. The main application
            // icon has transparent corners and exercises the alpha path.
            let main = pixels(StatusIcon::Full, &custom, size);
            assert!(main.as_chunks::<4>().0.iter().any(|px| px[3] == 0));
        }
    }

    #[test]
    fn native_caret_geometry_without_window() {
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        for vertical in [false, true] {
            for value in ["a😀你e\u{301}", "abc אבג def"] {
                let format =
                    create_text_format(&factory, &[FontFace::default()], 20.0, vertical).unwrap();
                let text: Vec<u16> = value.encode_utf16().collect();
                let layout = unsafe {
                    factory
                        .CreateTextLayout(&text, &format, 1000.0, 1000.0)
                        .unwrap()
                };
                for position in [0, 1, text.len() as u32] {
                    let rect = caret_rect(&layout, position, vertical).unwrap();
                    assert!(rect.x.is_finite() && rect.y.is_finite());
                    assert!(rect.width > 0.0 && rect.height > 0.0);
                    if vertical {
                        assert_eq!(rect.height, 1.0);
                    } else {
                        assert_eq!(rect.width, 1.0);
                    }
                }
            }
        }
    }
    #[test]
    fn native_auto_spacing_is_stable_across_fallback_and_optional_comments() {
        use super::super::{
            CompositionLayout, CompositionStyle, layout::compose_measured,
            settings::parse_font_faces,
        };
        use crate::protocol::model::{Candidate, InputContext, InputStatus, Text};
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        for chain in [
            "Arial, Microsoft YaHei",
            "Segoe UI, Microsoft YaHei UI",
            "Microsoft YaHei UI, Segoe UI Emoji",
            "Times New Roman, SimSun",
        ] {
            for (layout, ltr) in [
                (CompositionLayout::Horizontal, false),
                (CompositionLayout::Vertical, false),
                (CompositionLayout::VerticalText, false),
                (CompositionLayout::VerticalText, true),
            ] {
                let mut style = CompositionStyle {
                    layout,
                    vertical_text_left_to_right: ltr,
                    font_faces: parse_font_faces(chain).unwrap(),
                    label_font_size: 12.0,
                    comment_font_size: 18.0,
                    ..Default::default()
                };
                style.layout_settings.min_width = 0.0;
                for (i, sample) in [
                    "Ag",
                    "中文",
                    "😀",
                    "Ag中文😀",
                    "𠀀",
                    "e\u{301}",
                    "👨‍👩‍👧‍👦",
                    "「汉字」，。",
                ]
                .into_iter()
                .enumerate()
                {
                    let input = InputContext {
                        preedit: Text::new(sample),
                        candidates: vec![Candidate {
                            label: "1".into(),
                            text: sample.into(),
                            comment: if i % 2 == 0 {
                                "注".into()
                            } else {
                                String::new()
                            },
                        }],
                        ..Default::default()
                    };
                    let frame = compose_measured(
                        &input,
                        &InputStatus::default(),
                        &style,
                        |s, faces, size, flow| {
                            let format = create_text_format(&factory, faces, size, flow.vertical)?;
                            measure_layout(
                                create_layout(&factory, &format, s, flow, (65536.0, 65536.0))?,
                                flow,
                            )
                        },
                    )
                    .unwrap();
                    let hit = frame.candidate_hits[0].1;
                    if layout.is_vertical_text() {
                        // Margins + padding, preedit, spacing, reserved comment
                        // column. Installed fallback fonts can report extra ink
                        // overhang and shift a column by a fractional pixel, so
                        // only the automatic-box minimum is font-independent.
                        let minimum = 16.0 * 2.0 + 21.0 + 6.0 + 24.0;
                        assert!(frame.size.0 >= minimum, "{chain}: {sample}");
                        assert_eq!(hit.width, 32.0);
                    } else {
                        let minimum = 15.0 * 2.0 + 20.0 + 6.0 + 23.0;
                        assert!(frame.size.1 >= minimum, "{chain}: {sample}");
                        assert_eq!(hit.height, 29.0);
                    }
                    for cmd in &frame.commands {
                        if let DrawCommand::Text {
                            origin,
                            metrics,
                            size,
                            ..
                        } = cmd
                        {
                            assert_eq!(metrics.line_count, 1);
                            if layout.is_vertical_text() {
                                assert_eq!(metrics.extent.0, (size * 1.30).ceil());
                                assert_eq!(metrics.baseline, metrics.extent.0 / 2.0);
                                let center = origin.0 + metrics.baseline;
                                if center >= hit.x && center <= hit.x + hit.width {
                                    assert!((center - (hit.x + hit.width / 2.0)).abs() < 0.001);
                                }
                            } else {
                                assert_eq!(metrics.extent.1, (size * 1.25).ceil());
                                assert!((metrics.baseline - size * 0.96).abs() < 0.001);
                                if origin.1 >= hit.y {
                                    let shared = hit.y
                                        + style.layout_settings.hilite_padding_y
                                        + 18.0 * 0.96;
                                    assert!((origin.1 + metrics.baseline - shared).abs() < 0.001);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn native_auto_multiline_is_natural_and_explicit_spacing_is_layout_local() {
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        for (vertical, left_to_right) in [(false, false), (true, false), (true, true)] {
            let format =
                create_text_format(&factory, &[FontFace::default()], 16.0, vertical).unwrap();
            for (text, wrap) in [
                ("Ag\n中文😀", TextWrap::None),
                ("多行混排中文😀Ag", TextWrap::Character(38.0)),
            ] {
                let measure = |spacing| {
                    let flow = TextFlow {
                        spacing,
                        wrap,
                        vertical,
                        left_to_right,
                    };
                    let layout =
                        create_layout(&factory, &format, text, flow, (65536.0, 65536.0)).unwrap();
                    measure_layout(layout, flow).unwrap()
                };
                let baseline = if vertical { 16.0 } else { 22.0 };
                let explicit = measure(LineSpacing::Explicit {
                    height: 32.0,
                    baseline,
                });
                let auto = measure(LineSpacing::Automatic);
                let natural = measure(LineSpacing::Natural);
                assert!(auto.line_count > 1);
                assert_eq!(auto.line_count, natural.line_count);
                assert_eq!(auto.extent, natural.extent);
                assert_eq!(auto.baseline, natural.baseline);
                let cross = if vertical {
                    explicit.extent.0
                } else {
                    explicit.extent.1
                };
                assert_eq!(cross, 32.0 * explicit.line_count as f32);
                assert_eq!(explicit.baseline, baseline);
                if let TextWrap::Character(limit) = wrap {
                    assert_eq!(
                        unsafe {
                            if vertical {
                                auto.layout.GetMaxHeight()
                            } else {
                                auto.layout.GetMaxWidth()
                            }
                        },
                        limit
                    );
                }
            }
        }
    }

    #[test]
    fn native_vertical_text_uses_explicit_half_line_baseline_in_both_directions() {
        use super::super::{CompositionLayout, CompositionStyle, layout::compose_measured};
        use crate::protocol::model::{InputContext, InputStatus, Text};
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        let format = create_text_format(&factory, &[FontFace::default()], 16.0, true).unwrap();
        let input = InputContext {
            preedit: Text::new("天地"),
            ..Default::default()
        };
        for left_to_right in [false, true] {
            let mut style = CompositionStyle {
                layout: CompositionLayout::VerticalText,
                vertical_text_left_to_right: left_to_right,
                ..Default::default()
            };
            style.layout_settings.linespacing = 150;
            style.layout_settings.baseline = 95;
            let frame =
                compose_measured(&input, &InputStatus::default(), &style, |s, _, _, flow| {
                    measure_layout(
                        create_layout(&factory, &format, s, flow, (65536.0, 65536.0))?,
                        flow,
                    )
                })
                .unwrap();
            let metrics = frame
                .commands
                .iter()
                .find_map(|c| match c {
                    DrawCommand::Text { metrics, .. } => Some(metrics),
                    _ => None,
                })
                .unwrap();
            assert_eq!(metrics.extent.0, 24.0);
            assert_eq!(metrics.baseline, 12.0);
        }
    }

    #[test]
    fn native_tall_ink_fits_inside_zero_margin_panel() {
        use super::super::{CompositionLayout, CompositionStyle, layout::compose_measured};
        use crate::protocol::model::{Candidate, InputContext, InputStatus};
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        let mut style = CompositionStyle {
            layout: CompositionLayout::Horizontal,
            ..Default::default()
        };
        let l = &mut style.layout_settings;
        l.margin_y = 0.0;
        l.hilite_padding_y = 0.0;
        let format =
            create_text_format(&factory, &style.font_faces, style.font_size, false).unwrap();
        for sample in [
            "a\u{302}\u{301}\u{306}\u{308}\u{323}\u{330}",
            "བསྒྲིགས",
            "မြန်မာ",
        ] {
            let input = InputContext {
                candidates: vec![Candidate {
                    text: sample.into(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            let frame =
                compose_measured(&input, &InputStatus::default(), &style, |s, _, _, flow| {
                    measure_layout(
                        create_layout(&factory, &format, s, flow, (65536.0, 65536.0))?,
                        flow,
                    )
                })
                .unwrap();
            let (y, metrics) = frame
                .commands
                .iter()
                .find_map(|c| match c {
                    DrawCommand::Text {
                        origin, metrics, ..
                    } => Some((origin.1, metrics)),
                    _ => None,
                })
                .unwrap();
            let ink = unsafe { metrics.layout.GetOverhangMetrics().unwrap() };
            assert!(y >= ink.top && y + metrics.extent.1 + ink.bottom <= frame.size.1 + 0.001);
            assert_eq!(frame.candidate_hits[0].1.height, 20.0);
            assert_eq!(frame.candidate_hits[0].1.y, y);
        }
    }

    #[test]
    fn native_line_breaks_and_caret_use_measured_layout_for_paint() {
        use super::super::{CompositionLayout, CompositionStyle, layout::compose_measured};
        use crate::protocol::model::{Candidate, InputContext, InputStatus, Text};
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        let code = "abcdefghijklmnopqrstuvwxyz0123456789";
        let value = "春夏秋冬山水花鸟天地日月星辰".repeat(2);
        let input = InputContext {
            preedit: Text {
                value: code.into(),
                cursor: Some(code.len()),
                ..Default::default()
            },
            candidates: vec![
                Candidate {
                    label: "1".into(),
                    text: value.clone(),
                    comment: "注".into(),
                },
                Candidate {
                    label: "2".into(),
                    text: "短".into(),
                    comment: "注".into(),
                },
            ],
            ..Default::default()
        };
        for (layout, ltr) in [
            (CompositionLayout::Vertical, false),
            (CompositionLayout::Horizontal, false),
            (CompositionLayout::VerticalText, false),
            (CompositionLayout::VerticalText, true),
        ] {
            let vertical = layout.is_vertical_text();
            let mut style = CompositionStyle {
                layout,
                vertical_text_left_to_right: ltr,
                ..Default::default()
            };
            if vertical {
                style.layout_settings.max_height = 180.0;
            } else {
                style.layout_settings.max_width = 180.0;
            }
            let format =
                create_text_format(&factory, &style.font_faces, style.font_size, vertical).unwrap();
            let frame =
                compose_measured(&input, &InputStatus::default(), &style, |s, _, _, flow| {
                    measure_layout(
                        create_layout(&factory, &format, s, flow, (65536.0, 65536.0))?,
                        flow,
                    )
                })
                .unwrap();
            let [(0, a), (1, b)] = frame.candidate_hits[..] else {
                panic!("missing hit")
            };
            assert!(if vertical {
                a.x + a.width <= b.x || b.x + b.width <= a.x
            } else {
                a.y + a.height <= b.y
            });
            let mut wrapped = 0;
            for command in &frame.commands {
                let DrawCommand::Text {
                    origin,
                    value: text,
                    metrics: measured,
                    flow,
                    caret,
                    ..
                } = command
                else {
                    continue;
                };
                let bounds = &measured.extent;
                assert!(
                    origin.0 >= 0.0 && origin.0 + bounds.0 <= frame.size.0 + 0.01,
                    "{command:?}"
                );
                assert!(
                    origin.1 >= 0.0 && origin.1 + bounds.1 <= frame.size.1 + 0.01,
                    "{command:?}"
                );
                let painted = &measured.layout;
                let rebuilt = create_layout(&factory, &format, text, *flow, *bounds).unwrap();
                assert_eq!(measure_layout(rebuilt, *flow).unwrap().extent, *bounds);
                let mut metrics = DWRITE_TEXT_METRICS::default();
                unsafe { painted.GetMetrics(&mut metrics).unwrap() };
                if text == code {
                    assert!(matches!(flow.wrap, TextWrap::Character(_)));
                    let rect = caret_rect(painted, caret.unwrap().0, vertical).unwrap();
                    assert!(
                        rect.x >= -0.01
                            && rect.x <= bounds.0 + 0.01
                            && rect.y >= -0.01
                            && rect.y <= bounds.1 + 0.01,
                        "{rect:?} {bounds:?}"
                    );
                } else if text == &value {
                    assert!(matches!(flow.wrap, TextWrap::WholeWord(_)));
                    assert!(origin.0 >= a.x && origin.0 + bounds.0 <= a.x + a.width);
                    assert!(origin.1 >= a.y && origin.1 + bounds.1 <= a.y + a.height);
                } else {
                    assert_eq!(flow.wrap, TextWrap::None);
                    assert_eq!(metrics.lineCount, 1);
                    continue;
                }
                assert!(metrics.lineCount > 1, "{metrics:?}");
                if vertical {
                    let direction = unsafe { painted.GetFlowDirection() };
                    assert_eq!(
                        direction,
                        if ltr {
                            DWRITE_FLOW_DIRECTION_LEFT_TO_RIGHT
                        } else {
                            DWRITE_FLOW_DIRECTION_RIGHT_TO_LEFT
                        }
                    );
                }
                wrapped += 1;
            }
            assert_eq!(wrapped, 2);
        }
    }

    #[test]
    fn directwrite_vertical_wrap_uses_measured_label_text_and_comment_height() {
        use super::super::{CompositionLayout, CompositionStyle, layout::compose_measured};
        use crate::protocol::model::{Candidate, InputContext, InputStatus};
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        let measure = |s: &str, faces: &[FontFace], size, flow: TextFlow| {
            let format = create_text_format(&factory, faces, size, flow.vertical)?;
            let layout = create_layout(&factory, &format, s, flow, (65536.0, 65536.0))?;
            measure_layout(layout, flow)
        };
        let mut style = CompositionStyle {
            layout: CompositionLayout::VerticalText,
            vertical_text_with_wrap: true,
            label_font_size: 12.0,
            comment_font_size: 14.0,
            candidate_spacing: 8.0,
            ..Default::default()
        };
        let mut input = InputContext::default();
        let candidate = Candidate {
            label: "1".into(),
            text: "春天😀".into(),
            comment: "chūn".into(),
        };
        input.candidates = vec![candidate.clone(); 2];
        let two = compose_measured(&input, &InputStatus::default(), &style, measure).unwrap();
        style.layout_settings.max_height = two.size.1;
        input.candidates.push(candidate);
        let three = compose_measured(&input, &InputStatus::default(), &style, measure).unwrap();
        assert_eq!(three.size.1, two.size.1);
        let [(0, a), (1, b), (2, c)] = three.candidate_hits[..] else {
            panic!("missing hits")
        };
        assert_eq!(a.x, b.x);
        assert!(c.x + c.width <= a.x && a.y + a.height <= b.y);
        assert_eq!(c.y + c.height, b.y + b.height);
    }

    #[test]
    fn directwrite_font_fallback_and_vertical_metrics_without_window() {
        let factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap() };
        let faces =
            super::super::settings::parse_font_faces("Microsoft YaHei, Segoe UI Emoji:1f300:1faff")
                .unwrap();
        for vertical in [false, true] {
            let format = create_text_format(&factory, &faces, 20.0, vertical).unwrap();
            let extended: IDWriteTextFormat1 = format.cast().unwrap();
            assert!(unsafe { extended.GetFontFallback() }.is_ok());
            let text: Vec<u16> = "你好世界abc😀".encode_utf16().collect();
            let layout = unsafe {
                factory
                    .CreateTextLayout(&text, &format, 65536.0, 65536.0)
                    .unwrap()
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            unsafe {
                layout.GetMetrics(&mut metrics).unwrap();
            }
            assert!(metrics.width > 0.0 && metrics.width < 1000.0, "{metrics:?}");
            assert!(
                metrics.height > 0.0 && metrics.height < 1000.0,
                "{metrics:?}"
            );
            if vertical {
                assert!(metrics.height > metrics.width);
            } else {
                assert!(metrics.width > metrics.height);
            }
        }
    }
}

impl DirectCompositionHost for WindowsCompositionHost {
    type Error = Error;
    type Layout = IDWriteTextLayout;
    fn configure_fonts(&mut self, files: &[std::path::PathBuf]) -> std::io::Result<()> {
        self.fonts.configure(&self.dwrite, files)
    }
    fn set_schema_icons(&mut self, icons: &SchemaIcons) {
        if self.schema_icons != *icons {
            self.icons.get_mut().clear();
            self.schema_icons.clone_from(icons);
        }
    }
    fn pointer_position(&self) -> Option<(f32, f32)> {
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point) }.ok()?;
        Some((point.x as f32, point.y as f32))
    }
    fn measure_text(
        &self,
        text: &str,
        faces: &[FontFace],
        size: f32,
        flow: TextFlow,
    ) -> windows::core::Result<TextMetrics<IDWriteTextLayout>> {
        let layout = self.text_layout(text, faces, size, flow, (65536.0, 65536.0))?;
        measure_layout(layout, flow)
    }

    fn work_area(&self) -> Rect {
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

    fn window_origin(&self) -> (f32, f32) {
        self.origin
    }
    fn scale(&self) -> f32 {
        self.dpi / 96.0
    }
    fn present_frame(
        &mut self,
        frame: &Frame<IDWriteTextLayout>,
        _config: CompositionSurfaceConfig,
    ) -> Result<(), Self::Error> {
        let first_surface = self.swap_chain.is_none();
        let _first_frame = first_surface.then(|| startup::span("ui.first_frame"));
        let scale = self.dpi / 96.0;
        let desired_size = (
            (frame.size.0 * scale).ceil().max(1.0) as u32,
            (frame.size.1 * scale).ceil().max(1.0) as u32,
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
            let (x, y) = if frame.fullscreen {
                let work = self.work_area();
                (work.x as i32, work.y as i32)
            } else if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let work = info.rcWork;
                super::placement::place_position(
                    frame.panel_position,
                    self.input_position,
                    (desired_size.0 as f32, desired_size.1 as f32),
                    Rect {
                        x: work.left as f32,
                        y: work.top as f32,
                        width: (work.right - work.left) as f32,
                        height: (work.bottom - work.top) as f32,
                    },
                    frame.placement_above,
                )
            } else {
                (
                    anchor.left,
                    (self.input_position.y + self.input_position.height.max(0.0)) as i32,
                )
            };
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                desired_size.0 as i32,
                desired_size.1 as i32,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )?;
            self.origin = (x as f32, y as f32);
        }
        let present_result = {
            let _draw = first_surface.then(|| startup::span("ui.first_draw"));
            self.draw(frame)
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
        if first_surface {
            startup::event("UI FIRST FRAME PRESENTED");
        }
        Ok(())
    }
    fn set_input_position(&mut self, rect: Rect) {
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
    fn set_visible(&mut self, visible: bool) -> Result<(), Self::Error> {
        unsafe {
            let _ = ShowWindow(self.hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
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

impl Drop for WindowsCompositionHost {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
