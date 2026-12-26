//! Direct2D HWND renderer for platform-neutral UI scenes.

use crate::protocol::model::Rect;
use crate::startup;
use crate::ui::render::{
    Color as SceneColor, RenderScene, RendererCapabilities, SceneNode, TextMeasure, TextMetrics,
    TextWrapMode, UiRenderer,
};
use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICConvertBitmapSource, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

fn color_scene(color: SceneColor) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: color.red as f32 / 255.0,
        g: color.green as f32 / 255.0,
        b: color.blue as f32 / 255.0,
        a: color.alpha as f32 / 255.0,
    }
}

pub(crate) struct HwndDirect2DRenderer {
    hwnd: HWND,
    factory: ID2D1Factory,
    target: Option<ID2D1HwndRenderTarget>,
    write: IDWriteFactory,
    format: IDWriteTextFormat,
    small: IDWriteTextFormat,
    normal_point: f32,
    small_point: f32,
    images: HashMap<String, ID2D1Bitmap>,
    origin: (i32, i32),
    window_rect: Option<(i32, i32, i32, i32)>,
    pixel_size: (u32, u32),
    dpi: f32,
    #[cfg(test)]
    suppress_show: bool,
}

impl HwndDirect2DRenderer {
    pub(crate) fn new(
        font_face: &str,
        font_point: f32,
        thread: u32,
        theme: u32,
        repaint: u32,
    ) -> windows::core::Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (format, small) = formats(&write, font_face, font_point)?;
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("rime.toy Windows 10 candidates"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )?;
            let target = match factory.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: 1,
                        height: 1,
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                },
            ) {
                Ok(target) => target,
                Err(error) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(error);
                }
            };
            if let Err(error) =
                SetWindowSubclass(hwnd, Some(window_proc), repaint as usize, thread as usize).ok()
            {
                let _ = DestroyWindow(hwnd);
                return Err(error);
            }
            if let Err(error) = crate::ui::theme::watch_settings(hwnd, thread, theme) {
                let _ = DestroyWindow(hwnd);
                return Err(error);
            }
            Ok(Self {
                hwnd,
                factory,
                target: Some(target),
                write,
                format,
                small,
                normal_point: font_point,
                small_point: font_point * 0.75,
                images: HashMap::new(),
                origin: (0, 0),
                window_rect: None,
                pixel_size: (1, 1),
                dpi: 0.0,
                #[cfg(test)]
                suppress_show: false,
            })
        }
    }

    pub(crate) fn configure(
        &mut self,
        font_face: &str,
        font_point: f32,
    ) -> windows::core::Result<()> {
        let (format, small) = formats(&self.write, font_face, font_point)?;
        self.format = format;
        self.small = small;
        self.normal_point = font_point;
        self.small_point = font_point * 0.75;
        Ok(())
    }

    pub(crate) fn hide(&mut self) {
        self.window_rect = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl HwndDirect2DRenderer {
    pub(crate) fn draw_scene(&mut self, scene: &RenderScene) -> windows::core::Result<()> {
        let target = self.target.as_ref().unwrap().clone();
        unsafe {
            let brush = target.CreateSolidColorBrush(&color_scene(scene.background), None)?;
            target.BeginDraw();
            target.Clear(Some(&color_scene(scene.background)));
            let draw_result = scene
                .nodes
                .iter()
                .try_for_each(|node| self.draw_node(&target, &brush, node));
            let end_result = target.EndDraw(None, None);
            draw_result?;
            end_result
        }
    }

    pub(crate) fn environment(&self, anchor: Rect) -> windows::core::Result<(f32, RECT)> {
        let anchor_rect = RECT {
            left: anchor.x as i32,
            top: anchor.y as i32,
            right: (anchor.x + anchor.width.max(1.0)) as i32,
            bottom: (anchor.y + anchor.height.max(1.0)) as i32,
        };
        let monitor = unsafe { MonitorFromRect(&anchor_rect, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            GetMonitorInfoW(monitor, &mut info).ok()?;
        }
        let mut dpi_x = 96;
        let mut dpi_y = 96;
        unsafe {
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)?;
        }
        Ok((dpi_x.max(1) as f32 / 96.0, info.rcWork))
    }

    fn present(
        &mut self,
        scene: &RenderScene,
        presentation: crate::ui::render::RenderPresentation,
    ) -> windows::core::Result<()> {
        let (scale, work) = self.environment(presentation.input_position)?;
        let width = (presentation.size.0 * scale).ceil().max(1.0) as i32;
        let height = (presentation.size.1 * scale)
            .ceil()
            .max(1.0)
            .min((work.bottom - work.top) as f32) as i32;
        let (x, y) = place(
            presentation.panel_position,
            presentation.input_position,
            width,
            height,
            work,
        );
        let rect = (x, y, width, height);
        if self.window_rect != Some(rect) {
            startup::event(format_args!(
                "UI WINDOW POS backend=win10 old={:?} new={rect:?}",
                self.window_rect
            ));
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOREDRAW,
                )?;
            }
            self.window_rect = Some(rect);
            self.origin = (x, y);
        }
        let size = D2D_SIZE_U {
            width: width as u32,
            height: height as u32,
        };
        let dpi = scale * 96.0;
        if let Some(target) = &self.target {
            if (self.dpi - dpi).abs() > f32::EPSILON {
                unsafe {
                    target.SetDpi(dpi, dpi);
                }
                self.dpi = dpi;
            }
            if self.pixel_size != (size.width, size.height) {
                if let Err(error) = unsafe { target.Resize(&size) } {
                    self.target = None;
                    self.images.clear();
                    self.pixel_size = (1, 1);
                    self.dpi = 0.0;
                    return Err(error);
                }
                self.pixel_size = (size.width, size.height);
            }
        } else {
            self.images.clear();
            self.target = Some(unsafe {
                self.factory.CreateHwndRenderTarget(
                    &D2D1_RENDER_TARGET_PROPERTIES {
                        dpiX: dpi,
                        dpiY: dpi,
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            alphaMode: D2D1_ALPHA_MODE_IGNORE,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                        hwnd: self.hwnd,
                        pixelSize: size,
                        presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                    },
                )?
            });
            self.pixel_size = (size.width, size.height);
            self.dpi = dpi;
        }
        if let Err(error) = self.draw_scene(scene) {
            self.target = None;
            self.images.clear();
            self.pixel_size = (1, 1);
            self.dpi = 0.0;
            if error.code() == D2DERR_RECREATE_TARGET {
                unsafe {
                    self.target = Some(self.factory.CreateHwndRenderTarget(
                        &D2D1_RENDER_TARGET_PROPERTIES {
                            dpiX: dpi,
                            dpiY: dpi,
                            ..Default::default()
                        },
                        &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                            hwnd: self.hwnd,
                            pixelSize: size,
                            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                        },
                    )?);
                }
                self.pixel_size = (size.width, size.height);
                self.dpi = dpi;
                self.draw_scene(scene)?;
            } else {
                return Err(error);
            }
        }
        #[cfg(test)]
        let show = !self.suppress_show;
        #[cfg(not(test))]
        let show = true;
        if show {
            unsafe {
                if !IsWindowVisible(self.hwnd).as_bool() {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
            }
        }
        Ok(())
    }

    #[allow(unsafe_op_in_unsafe_fn)]
    unsafe fn draw_node(
        &mut self,
        target: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        node: &SceneNode,
    ) -> windows::core::Result<()> {
        match node {
            SceneNode::FillRect {
                rect: bounds,
                color: fill,
                corner_radius,
            } => {
                brush.SetColor(&color_scene(*fill));
                if *corner_radius > 0.0 {
                    target.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(*bounds),
                            radiusX: *corner_radius,
                            radiusY: *corner_radius,
                        },
                        brush,
                    );
                } else {
                    target.FillRectangle(&rect(*bounds), brush);
                }
            }
            SceneNode::StrokeLine {
                start,
                end,
                color: stroke,
                width,
            } => {
                brush.SetColor(&color_scene(*stroke));
                target.DrawLine(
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
            SceneNode::StrokeRect {
                rect: bounds,
                color: stroke,
                width,
                corner_radius,
            } => {
                brush.SetColor(&color_scene(*stroke));
                if *corner_radius > 0.0 {
                    target.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(*bounds),
                            radiusX: *corner_radius,
                            radiusY: *corner_radius,
                        },
                        brush,
                        *width,
                        None,
                    );
                } else {
                    target.DrawRectangle(&rect(*bounds), brush, *width, None);
                }
            }
            SceneNode::Text {
                rect: bounds,
                text,
                font,
                color: foreground,
                flow,
                line_spacing: _,
                caret: _,
            } => {
                brush.SetColor(&color_scene(*foreground));
                let value: Vec<u16> = text.encode_utf16().collect();
                let format = if (font.point_size - self.small_point).abs()
                    < (font.point_size - self.normal_point).abs()
                {
                    &self.small
                } else {
                    &self.format
                };
                let layout = self.write.CreateTextLayout(
                    &value,
                    format,
                    bounds.width.max(1.0),
                    bounds.height.max(1.0),
                )?;
                match flow.wrap {
                    TextWrapMode::None => layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?,
                    TextWrapMode::Character(_) => {
                        layout.SetWordWrapping(DWRITE_WORD_WRAPPING_CHARACTER)?
                    }
                    TextWrapMode::WholeWord(_) => {
                        layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WHOLE_WORD)?
                    }
                }
                if let TextWrapMode::Character(limit) | TextWrapMode::WholeWord(limit) = flow.wrap {
                    layout.SetMaxWidth(limit.max(1.0))?;
                }
                target.DrawTextLayout(
                    windows_numerics::Vector2 {
                        x: bounds.x,
                        y: bounds.y,
                    },
                    &layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
            }
            SceneNode::Image {
                rect: bounds,
                resource,
                opacity,
            } => {
                let bitmap = self.image_bitmap(target, resource)?;
                target.DrawBitmap(
                    &bitmap,
                    Some(&rect(*bounds)),
                    *opacity,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            SceneNode::Shadow {
                rect: bounds,
                color,
                blur,
                offset,
                corner_radius,
            } => {
                draw_shadow(
                    target,
                    brush,
                    *bounds,
                    *color,
                    *blur,
                    *offset,
                    *corner_radius,
                );
            }
            SceneNode::Clip {
                rect: bounds,
                children,
            } => {
                target.PushAxisAlignedClip(&rect(*bounds), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                let draw_result = children
                    .iter()
                    .try_for_each(|child| self.draw_node(target, brush, child));
                target.PopAxisAlignedClip();
                draw_result?;
            }
        }
        Ok(())
    }

    #[allow(unsafe_op_in_unsafe_fn)]
    unsafe fn image_bitmap(
        &mut self,
        target: &ID2D1HwndRenderTarget,
        resource: &str,
    ) -> windows::core::Result<ID2D1Bitmap> {
        if let Some(bitmap) = self.images.get(resource) {
            return Ok(bitmap.clone());
        }
        let path = Path::new(resource);
        let resolved_path = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|parent| parent.join(path)))
                .unwrap_or_else(|| path.to_owned())
        };
        let wide: Vec<u16> = resolved_path
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromFilename(
            PCWSTR(wide.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnLoad,
        )?;
        let frame = decoder.GetFrame(0)?;
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame)?;
        let bitmap = target.CreateBitmapFromWicBitmap(&source, None)?;
        self.images.insert(resource.to_owned(), bitmap.clone());
        Ok(bitmap)
    }
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn draw_shadow(
    target: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    bounds: Rect,
    color: SceneColor,
    blur: f32,
    offset: (f32, f32),
    corner_radius: f32,
) {
    if blur <= 0.0 || color.alpha == 0 {
        return;
    }
    // The HWND render target has no effect graph. Approximate a Gaussian
    // shadow with sampled, translucent rounded silhouettes (3σ support).
    const STEPS: usize = 18;
    let spread = blur * 3.0;
    let step = spread / STEPS as f32;
    for index in 0..STEPS {
        let outset = spread - (index as f32 + 0.5) * step;
        let density = (-0.5 * (outset / blur).powi(2)).exp();
        let weight = step / (blur * (2.0 * std::f32::consts::PI).sqrt()) * density;
        let mut layer_color = color_scene(color);
        layer_color.a *= weight;
        brush.SetColor(&layer_color);
        let layer = Rect {
            x: bounds.x + offset.0 - outset,
            y: bounds.y + offset.1 - outset,
            width: bounds.width + outset * 2.0,
            height: bounds.height + outset * 2.0,
        };
        target.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: rect(layer),
                radiusX: corner_radius + outset,
                radiusY: corner_radius + outset,
            },
            brush,
        );
    }
}

impl UiRenderer for HwndDirect2DRenderer {
    type Error = windows::core::Error;

    fn capabilities(&self) -> RendererCapabilities {
        RendererCapabilities {
            text_wrapping: true,
            color_fonts: true,
            font_fallback: true,
            shadows: true,
            images: true,
            clipping: true,
            ..Default::default()
        }
    }

    fn measure_text(&self, request: &TextMeasure) -> Result<TextMetrics, Self::Error> {
        unsafe {
            let value: Vec<u16> = request.text.encode_utf16().collect();
            let format = if (request.font.point_size - self.small_point).abs()
                < (request.font.point_size - self.normal_point).abs()
            {
                &self.small
            } else {
                &self.format
            };
            let layout = self.write.CreateTextLayout(
                &value,
                format,
                request.max_width.unwrap_or(1_000_000.0),
                1000.0,
            )?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(TextMetrics {
                width: metrics.widthIncludingTrailingWhitespace,
                height: metrics.height,
                baseline: 0.0,
            })
        }
    }

    fn present(
        &mut self,
        scene: &RenderScene,
        presentation: crate::ui::render::RenderPresentation,
    ) -> Result<(), Self::Error> {
        HwndDirect2DRenderer::present(self, scene, presentation)
    }

    fn repaint(
        &mut self,
        scene: &RenderScene,
        _presentation: crate::ui::render::RenderPresentation,
    ) -> Result<(), Self::Error> {
        self.draw_scene(scene)
    }
}

impl HwndDirect2DRenderer {
    pub(crate) fn measure_text(&self, request: &TextMeasure) -> windows::core::Result<TextMetrics> {
        UiRenderer::measure_text(self, request)
    }

    pub(crate) fn window_origin(&self) -> (i32, i32) {
        self.origin
    }
}

#[cfg(test)]
impl HwndDirect2DRenderer {
    pub(crate) fn set_suppress_show(&mut self, value: bool) {
        self.suppress_show = value;
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn has_target(&self) -> bool {
        self.target.is_some()
    }

    pub(crate) fn clear_target(&mut self) {
        self.target = None;
    }

    pub(crate) fn has_image(&self, key: &str) -> bool {
        self.images.contains_key(key)
    }
}

impl Drop for HwndDirect2DRenderer {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn formats(
    write: &IDWriteFactory,
    font_face: &str,
    font_point: f32,
) -> windows::core::Result<(IDWriteTextFormat, IDWriteTextFormat)> {
    let family: Vec<u16> = font_face.encode_utf16().chain(Some(0)).collect();
    let make = |factor| -> windows::core::Result<IDWriteTextFormat> {
        unsafe {
            let format = write.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_point * 96.0 / 72.0 * factor,
                w!("zh-CN"),
            )?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(format)
        }
    };
    Ok((make(1.0)?, make(0.75)?))
}

fn rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.width,
        bottom: r.y + r.height,
    }
}

fn place(
    position: crate::protocol::model::PanelPosition,
    anchor: Rect,
    width: i32,
    height: i32,
    work: RECT,
) -> (i32, i32) {
    use crate::protocol::model::PanelPosition::*;
    let right = (work.right - width).max(work.left);
    let bottom = (work.bottom - height).max(work.top);
    if position == Follow {
        let below = anchor.y as i32
            + if anchor.height > 0.0 {
                anchor.height.ceil() as i32
            } else {
                20
            };
        let y = if below + height > work.bottom {
            anchor.y as i32 - height
        } else {
            below
        };
        return (
            (anchor.x as i32).clamp(work.left, right),
            y.clamp(work.top, bottom),
        );
    }
    let x = match position {
        TopLeft | BottomLeft => work.left,
        TopRight | BottomRight => right,
        _ => work.left + (right - work.left) / 2,
    };
    let y = match position {
        TopLeft | TopCenter | TopRight => work.top,
        BottomLeft | BottomCenter | BottomRight => bottom,
        _ => work.top + (bottom - work.top) / 2,
    };
    (x, y)
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    wake: usize,
    thread: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
                let _ = PostThreadMessageW(thread as u32, wake as u32, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let mut point = POINT {
                    x: (lp.0 as u32 as u16 as i16) as i32,
                    y: ((lp.0 as u32 >> 16) as u16 as i16) as i32,
                };
                let _ = ClientToScreen(hwnd, &mut point);
                crate::candidate::queue_pointer(point.x, point.y);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                let _ = PostThreadMessageW(thread as u32, wake as u32, WPARAM(0), LPARAM(0));
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(window_proc), wake);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::model::PanelPosition::*;

    #[test]
    fn placement_respects_negative_work_area_and_fixed_positions() {
        let work = RECT {
            left: -1600,
            top: -200,
            right: -400,
            bottom: 700,
        };
        let anchor = Rect {
            x: -410.0,
            y: 680.0,
            width: 1.0,
            height: 20.0,
        };
        assert_eq!(place(Follow, anchor, 200, 100, work), (-600, 580));
        assert_eq!(place(Center, anchor, 200, 100, work), (-1100, 200));
        assert_eq!(place(BottomRight, anchor, 200, 100, work), (-600, 600));
    }
}
