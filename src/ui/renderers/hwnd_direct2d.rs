//! Direct2D HWND renderer for platform-neutral UI scenes.

use crate::protocol::model::Rect;
use crate::startup;
use crate::ui::render::{
    AntialiasMode, Color as SceneColor, FontSpec, RenderScene, RendererCapabilities, SceneNode,
    SurfaceId, TextAlign, TextLayoutRequest, TextMetrics, TextWrapMode, UiRenderer,
};
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, *,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, w};

fn color_scene(color: SceneColor) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: color.red as f32 / 255.0,
        g: color.green as f32 / 255.0,
        b: color.blue as f32 / 255.0,
        a: color.alpha as f32 / 255.0,
    }
}

struct Surface {
    hwnd: HWND,
    target: Option<ID2D1HwndRenderTarget>,
    origin: (i32, i32),
    window_rect: Option<(i32, i32, i32, i32)>,
    pixel_size: (u32, u32),
    dpi: f32,
}

pub(crate) struct HwndDirect2DRenderer {
    surfaces: HashMap<SurfaceId, Surface>,
    factory: ID2D1Factory,
    write: IDWriteFactory,
    format: IDWriteTextFormat,
    small: IDWriteTextFormat,
    normal_point: f32,
    small_point: f32,
    font_face: String,
    images: HashMap<(usize, String), ID2D1Bitmap>,
    image_resources: HashMap<String, crate::ui::render::IconResource>,
    thread: u32,
    theme: u32,
    repaint: u32,
    #[cfg(test)]
    suppress_show: bool,
    #[cfg(test)]
    next_present_error: Option<windows::core::HRESULT>,
}

impl HwndDirect2DRenderer {
    fn create_surface(
        factory: &ID2D1Factory,
        thread: u32,
        theme: u32,
        repaint: u32,
        title: PCWSTR,
    ) -> windows::core::Result<Surface> {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                title,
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
            Ok(Surface {
                hwnd,
                target: Some(target),
                origin: (0, 0),
                window_rect: None,
                pixel_size: (1, 1),
                dpi: 0.0,
            })
        }
    }

    pub(crate) fn new(
        font_face: &str,
        font_point: f32,
        thread: u32,
        theme: u32,
        repaint: u32,
    ) -> windows::core::Result<Self> {
        crate::ui::requirements::check_renderer(crate::ui::requirements::Renderer::HwndDirect2D)
            .map_err(|error| windows::core::Error::new(E_FAIL, error))?;
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (format, small) = formats(&write, font_face, font_point)?;
            let main = Self::create_surface(
                &factory,
                thread,
                theme,
                repaint,
                w!("rime.toy Windows 10 candidates"),
            )?;
            super::input::register_surface(main.hwnd, SurfaceId::Main);
            let mut surfaces = HashMap::new();
            surfaces.insert(SurfaceId::Main, main);
            Ok(Self {
                surfaces,
                factory,
                write,
                format,
                small,
                normal_point: font_point,
                small_point: font_point * 0.75,
                font_face: font_face.into(),
                images: HashMap::new(),
                image_resources: HashMap::new(),
                thread,
                theme,
                repaint,
                #[cfg(test)]
                suppress_show: false,
                #[cfg(test)]
                next_present_error: None,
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
        self.font_face = font_face.into();
        Ok(())
    }

    fn text_format(&self, font: &FontSpec) -> windows::core::Result<IDWriteTextFormat> {
        if font.family == self.font_face && font.weight == 400 && !font.italic {
            if font.point_size == self.normal_point {
                return Ok(self.format.clone());
            }
            if font.point_size == self.small_point {
                return Ok(self.small.clone());
            }
        }
        scene_text_format(&self.write, font)
    }

    fn ensure_surface(&mut self, surface: SurfaceId) -> windows::core::Result<()> {
        if self.surfaces.contains_key(&surface) {
            return Ok(());
        }
        let title = w!("rime.toy surface");
        let created =
            Self::create_surface(&self.factory, self.thread, self.theme, self.repaint, title)?;
        super::input::register_surface(created.hwnd, surface);
        self.surfaces.insert(surface, created);
        Ok(())
    }

    pub(crate) fn hide_surface(&mut self, surface: SurfaceId) {
        if let Some(window) = self.surfaces.get_mut(&surface) {
            window.window_rect = None;
            unsafe {
                let _ = ShowWindow(window.hwnd, SW_HIDE);
            }
        }
    }
}

impl HwndDirect2DRenderer {
    pub(crate) fn draw_scene_with(
        &mut self,
        target: &ID2D1HwndRenderTarget,
        scene: &RenderScene,
        antialias: AntialiasMode,
    ) -> windows::core::Result<()> {
        unsafe {
            let brush = target.CreateSolidColorBrush(&color_scene(scene.background), None)?;
            target.SetTextAntialiasMode(match antialias {
                AntialiasMode::Default => D2D1_TEXT_ANTIALIAS_MODE_DEFAULT,
                AntialiasMode::ClearType => D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
                AntialiasMode::Grayscale => D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                AntialiasMode::Aliased => D2D1_TEXT_ANTIALIAS_MODE_ALIASED,
            });
            target.SetAntialiasMode(if antialias == AntialiasMode::Aliased {
                D2D1_ANTIALIAS_MODE_ALIASED
            } else {
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE
            });
            target.BeginDraw();
            target.Clear(Some(&color_scene(scene.background)));
            let draw_result = scene
                .nodes
                .iter()
                .try_for_each(|node| self.draw_node(target, &brush, node));
            let end_result = target.EndDraw(None, None);
            draw_result?;
            end_result
        }
    }

    pub(crate) fn environment(&self, anchor: Rect) -> windows::core::Result<(f32, RECT)> {
        let env = crate::ui::environment::query(Some(anchor))?;
        Ok((
            env.scale,
            RECT {
                left: env.work_area.x as i32,
                top: env.work_area.y as i32,
                right: (env.work_area.x + env.work_area.width) as i32,
                bottom: (env.work_area.y + env.work_area.height) as i32,
            },
        ))
    }

    fn present_surface(
        &mut self,
        surface_id: SurfaceId,
        scene: &RenderScene,
        presentation: crate::ui::render::RenderPresentation,
    ) -> windows::core::Result<()> {
        #[cfg(test)]
        if let Some(code) = self.next_present_error.take() {
            return Err(windows::core::Error::from_hresult(code));
        }
        self.ensure_surface(surface_id)?;
        let (anchor_scale, work) = self.environment(presentation.input_position)?;
        let scale = presentation.scale.unwrap_or(anchor_scale);
        let width = (presentation.size.0 * scale).ceil().max(1.0) as i32;
        let height = (presentation.size.1 * scale)
            .ceil()
            .max(1.0)
            .min((work.bottom - work.top) as f32) as i32;
        let (x, y) = match presentation.explicit_origin {
            Some(origin) => origin,
            None => place(
                presentation.panel_position,
                presentation.input_position,
                width,
                height,
                work,
            ),
        };
        let rect = (x, y, width, height);
        let size = D2D_SIZE_U {
            width: width as u32,
            height: height as u32,
        };
        let dpi = scale * 96.0;
        let factory = self.factory.clone();
        let mut clear_images = false;
        let mut resize_error = None;
        {
            let surface = self.surfaces.get_mut(&surface_id).unwrap();
            #[cfg(feature = "settings-ui")]
            super::preview::attach(surface.hwnd)?;
            if surface.window_rect != Some(rect) {
                startup::event(format_args!(
                    "UI WINDOW POS surface={surface_id:?} old={:?} new={rect:?}",
                    surface.window_rect
                ));
                unsafe {
                    SetWindowPos(
                        surface.hwnd,
                        super::placement::insert_after(),
                        x,
                        y,
                        width,
                        height,
                        SWP_NOACTIVATE | SWP_NOREDRAW,
                    )?;
                }
                surface.window_rect = Some(rect);
                surface.origin = (x, y);
            }
            if surface.target.is_none() {
                clear_images = true;
                surface.target =
                    Some(unsafe { create_hwnd_target(&factory, surface.hwnd, size, dpi)? });
                surface.pixel_size = (size.width, size.height);
                surface.dpi = dpi;
            } else {
                let target = surface.target.as_ref().unwrap();
                if (surface.dpi - dpi).abs() > f32::EPSILON {
                    unsafe {
                        target.SetDpi(dpi, dpi);
                    }
                    surface.dpi = dpi;
                }
                if surface.pixel_size != (size.width, size.height) {
                    if let Err(error) = unsafe { target.Resize(&size) } {
                        surface.target = None;
                        surface.pixel_size = (1, 1);
                        surface.dpi = 0.0;
                        clear_images = true;
                        resize_error = Some(error);
                    } else {
                        surface.pixel_size = (size.width, size.height);
                    }
                }
            }
        }
        if clear_images {
            self.images.clear();
        }
        if let Some(error) = resize_error {
            return Err(error);
        }
        let mut target = self
            .surfaces
            .get(&surface_id)
            .unwrap()
            .target
            .clone()
            .unwrap();
        if let Err(error) = self.draw_scene_with(&target, scene, presentation.antialias_mode) {
            if let Some(surface) = self.surfaces.get_mut(&surface_id) {
                surface.target = None;
                surface.pixel_size = (1, 1);
                surface.dpi = 0.0;
            }
            self.images.clear();
            if error.code() == D2DERR_RECREATE_TARGET {
                let hwnd = self.surfaces.get(&surface_id).unwrap().hwnd;
                target = unsafe { create_hwnd_target(&factory, hwnd, size, dpi)? };
                if let Some(surface) = self.surfaces.get_mut(&surface_id) {
                    surface.target = Some(target.clone());
                    surface.pixel_size = (size.width, size.height);
                    surface.dpi = dpi;
                }
                self.draw_scene_with(&target, scene, presentation.antialias_mode)?;
            } else {
                return Err(error);
            }
        }
        let hwnd = self.surfaces.get(&surface_id).unwrap().hwnd;
        #[cfg(test)]
        let show = !self.suppress_show;
        #[cfg(not(test))]
        let show = true;
        if show {
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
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
                line_spacing,
                caret,
            } => {
                brush.SetColor(&color_scene(*foreground));
                let value: Vec<u16> = text.encode_utf16().collect();
                let format = self.text_format(font)?;
                let layout = self.write.CreateTextLayout(
                    &value,
                    &format,
                    bounds.width.max(1.0),
                    bounds.height.max(1.0),
                )?;
                apply_font_faces(&layout, text, font)?;
                if let Some(spacing) = line_spacing {
                    layout.SetLineSpacing(
                        DWRITE_LINE_SPACING_METHOD_UNIFORM,
                        spacing.height,
                        spacing.baseline,
                    )?;
                }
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
                layout.SetTextAlignment(match font.align {
                    TextAlign::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
                    TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                    TextAlign::Trailing => DWRITE_TEXT_ALIGNMENT_TRAILING,
                })?;
                target.DrawTextLayout(
                    windows_numerics::Vector2 {
                        x: bounds.x,
                        y: bounds.y,
                    },
                    &layout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                if let Some(caret) = caret {
                    let mut x = 0.0;
                    let mut y = 0.0;
                    let mut metrics = DWRITE_HIT_TEST_METRICS::default();
                    layout.HitTestTextPosition(
                        caret.position,
                        false,
                        &mut x,
                        &mut y,
                        &mut metrics,
                    )?;
                    brush.SetColor(&color_scene(caret.color));
                    target.FillRectangle(
                        &rect(Rect {
                            x: bounds.x + x,
                            y: bounds.y + y,
                            width: 2.0,
                            height: metrics.height.max(1.0),
                        }),
                        brush,
                    );
                }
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
            SceneNode::RoundedCorners { .. } => {
                return Err(windows::core::Error::new(
                    E_INVALIDARG,
                    "HWND renderer does not support per-corner rectangles",
                ));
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
        let key = (target.as_raw() as usize, resource.to_owned());
        if let Some(bitmap) = self.images.get(&key) {
            return Ok(bitmap.clone());
        }
        let resource = self.image_resources.get(resource).ok_or_else(|| {
            windows::core::Error::new(E_INVALIDARG, "unregistered image resource")
        })?;
        let source = super::direct_composition::icon_source(resource, 32)?;
        let bitmap = target.CreateBitmapFromWicBitmap(&source, None)?;
        self.images.insert(key, bitmap.clone());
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

    fn surface_capabilities(&self) -> crate::ui::render::SurfaceCapabilities {
        crate::ui::render::SurfaceCapabilities {
            max_surfaces: 8,
            explicit_origin: true,
        }
    }
    fn surface_ids(&self) -> Vec<SurfaceId> {
        self.surfaces.keys().copied().collect()
    }
    fn retain_surfaces(&mut self, visible: &[SurfaceId]) -> windows::core::Result<()> {
        for id in self.surface_ids() {
            if visible.contains(&id) {
                continue;
            }
            self.hide_surface(id);
            if matches!(id, SurfaceId::Custom(_))
                && let Some(surface) = self.surfaces.remove(&id)
            {
                unsafe {
                    DestroyWindow(surface.hwnd)?;
                }
            }
        }
        Ok(())
    }
    fn capabilities(&self) -> RendererCapabilities {
        RendererCapabilities {
            text_wrapping: true,
            color_fonts: true,
            font_fallback: true,
            shadows: true,
            images: true,
            clipping: true,
            explicit_line_spacing: true,
            custom_font_fallback: true,
            ..Default::default()
        }
    }

    fn measure_layout(&self, request: &TextLayoutRequest) -> Result<TextMetrics, Self::Error> {
        request
            .validate(self.capabilities())
            .map_err(|message| windows::core::Error::new(E_INVALIDARG, message))?;
        unsafe {
            let value: Vec<u16> = request.text.encode_utf16().collect();
            let format = self.text_format(&request.font)?;
            let layout = self.write.CreateTextLayout(
                &value,
                &format,
                request.max_width.unwrap_or(1_000_000.0),
                65536.0,
            )?;
            apply_font_faces(&layout, &request.text, &request.font)?;
            match request.flow.wrap {
                TextWrapMode::Character(limit) => {
                    layout.SetMaxWidth(limit)?;
                    layout.SetWordWrapping(DWRITE_WORD_WRAPPING_CHARACTER)?;
                }
                TextWrapMode::WholeWord(limit) => {
                    layout.SetMaxWidth(limit)?;
                    layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WHOLE_WORD)?;
                }
                TextWrapMode::None if request.max_width.is_some() => {
                    layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WHOLE_WORD)?;
                }
                _ => {}
            }
            if let Some(spacing) = request.line_spacing {
                layout.SetLineSpacing(
                    DWRITE_LINE_SPACING_METHOD_UNIFORM,
                    spacing.height,
                    spacing.baseline,
                )?;
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            let mut count = 0;
            let _ = layout.GetLineMetrics(None, &mut count);
            let mut lines = vec![DWRITE_LINE_METRICS::default(); count as usize];
            if count > 0 {
                layout.GetLineMetrics(Some(&mut lines), &mut count)?;
            }
            Ok(TextMetrics {
                width: metrics.widthIncludingTrailingWhitespace,
                height: metrics.height,
                baseline: lines.first().map_or(0.0, |line| line.baseline),
            })
        }
    }

    fn present(
        &mut self,
        surface: SurfaceId,
        scene: &RenderScene,
        presentation: crate::ui::render::RenderPresentation,
    ) -> Result<(), Self::Error> {
        scene
            .validate(self.capabilities())
            .map_err(|message| windows::core::Error::new(E_INVALIDARG, message))?;
        self.present_surface(surface, scene, presentation)
    }

    fn repaint(
        &mut self,
        surface: SurfaceId,
        scene: &RenderScene,
        presentation: crate::ui::render::RenderPresentation,
    ) -> Result<(), Self::Error> {
        // Pointer callbacks may replace the entire surface, including geometry.
        // The full path skips unchanged SetWindowPos/Resize operations.
        self.present(surface, scene, presentation)
    }

    fn hide(&mut self, surface: SurfaceId) -> Result<(), Self::Error> {
        self.hide_surface(surface);
        Ok(())
    }
}

impl HwndDirect2DRenderer {
    pub(crate) fn measure_layout(
        &self,
        request: &TextLayoutRequest,
    ) -> windows::core::Result<TextMetrics> {
        UiRenderer::measure_layout(self, request)
    }

    pub(crate) fn surface_origin(&self, surface: SurfaceId) -> Option<(i32, i32)> {
        self.surfaces.get(&surface).map(|window| window.origin)
    }
    pub(crate) fn surface_scale(&self, surface: SurfaceId) -> Option<f32> {
        self.surfaces
            .get(&surface)
            .map(|window| window.dpi / 96.0)
            .filter(|scale| *scale > 0.0)
    }

    pub(crate) fn window_origin(&self) -> (i32, i32) {
        self.surfaces
            .get(&SurfaceId::Main)
            .map(|surface| surface.origin)
            .unwrap_or_default()
    }

    pub(crate) fn configure_icon_resources(
        &mut self,
        resources: HashMap<String, crate::ui::render::IconResource>,
    ) {
        if self.image_resources != resources {
            self.images.clear();
            self.image_resources = resources;
        }
    }
}

#[cfg(test)]
impl HwndDirect2DRenderer {
    pub(crate) fn set_suppress_show(&mut self, value: bool) {
        self.suppress_show = value;
    }
    #[cfg(test)]
    pub(crate) fn fail_next_present(&mut self, code: windows::core::HRESULT) {
        self.next_present_error = Some(code);
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.surfaces[&SurfaceId::Main].hwnd
    }

    pub(crate) fn surface_hwnd(&self, surface: SurfaceId) -> Option<HWND> {
        self.surfaces.get(&surface).map(|window| window.hwnd)
    }

    pub(crate) fn has_target(&self) -> bool {
        self.surfaces
            .get(&SurfaceId::Main)
            .is_some_and(|surface| surface.target.is_some())
    }

    pub(crate) fn clear_target(&mut self) {
        for surface in self.surfaces.values_mut() {
            surface.target = None;
            surface.pixel_size = (1, 1);
            surface.dpi = 0.0;
        }
        self.images.clear();
    }

    pub(crate) fn has_image(&self, key: &str) -> bool {
        self.images.keys().any(|(_, resource)| resource == key)
    }
}

impl Drop for HwndDirect2DRenderer {
    fn drop(&mut self) {
        for surface in self.surfaces.values() {
            unsafe {
                let _ = DestroyWindow(surface.hwnd);
            }
        }
    }
}

unsafe fn create_hwnd_target(
    factory: &ID2D1Factory,
    hwnd: HWND,
    size: D2D_SIZE_U,
    dpi: f32,
) -> windows::core::Result<ID2D1HwndRenderTarget> {
    unsafe {
        factory.CreateHwndRenderTarget(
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
                hwnd,
                pixelSize: size,
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            },
        )
    }
}

fn scene_text_format(
    write: &IDWriteFactory,
    font: &FontSpec,
) -> windows::core::Result<IDWriteTextFormat> {
    let family: Vec<u16> = font.family.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let format = write.CreateTextFormat(
            PCWSTR(family.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT(font.weight as i32),
            if font.italic {
                DWRITE_FONT_STYLE_ITALIC
            } else {
                DWRITE_FONT_STYLE_NORMAL
            },
            DWRITE_FONT_STRETCH_NORMAL,
            font.point_size * 96.0 / 72.0,
            windows::core::w!("zh-cn"),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        if !font.faces.is_empty() {
            let factory: IDWriteFactory2 = write.cast()?;
            let builder = factory.CreateFontFallbackBuilder()?;
            for face in &font.faces {
                let name: Vec<u16> = face.family.encode_utf16().chain(Some(0)).collect();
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
            format
                .cast::<IDWriteTextFormat1>()?
                .SetFontFallback(&builder.CreateFontFallback()?)?;
        }
        Ok(format)
    }
}

pub(super) fn apply_font_faces(
    layout: &IDWriteTextLayout,
    text: &str,
    font: &FontSpec,
) -> windows::core::Result<()> {
    let mut position = 0u32;
    for character in text.chars() {
        let length = character.len_utf16() as u32;
        if let Some(face) = font
            .faces
            .iter()
            .find(|face| (face.first..=face.last).contains(&(character as u32)))
        {
            let family: Vec<u16> = face.family.encode_utf16().chain(Some(0)).collect();
            let range = DWRITE_TEXT_RANGE {
                startPosition: position,
                length,
            };
            unsafe {
                layout.SetFontFamilyName(PCWSTR(family.as_ptr()), range)?;
                layout.SetFontWeight(
                    DWRITE_FONT_WEIGHT(face.weight.unwrap_or(font.weight) as i32),
                    range,
                )?;
                layout.SetFontStyle(
                    if face.oblique {
                        DWRITE_FONT_STYLE_OBLIQUE
                    } else if face.italic || font.italic {
                        DWRITE_FONT_STYLE_ITALIC
                    } else {
                        DWRITE_FONT_STYLE_NORMAL
                    },
                    range,
                )?;
                if let Some(stretch) = face.stretch {
                    layout.SetFontStretch(DWRITE_FONT_STRETCH(stretch as i32), range)?;
                }
            }
        }
        position += length;
    }
    Ok(())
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
        if let Some(result) = super::input::handle_message(hwnd, msg, wp, lp) {
            return result;
        }
        match msg {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let _ = BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
                #[cfg(feature = "settings-ui")]
                if super::preview::request_repaint() {
                    return LRESULT(0);
                }
                let _ = PostThreadMessageW(thread as u32, wake as u32, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                #[cfg(feature = "settings-ui")]
                if super::preview::request_repaint() {
                    return DefSubclassProc(hwnd, msg, wp, lp);
                }
                let _ = PostThreadMessageW(thread as u32, wake as u32, WPARAM(1), LPARAM(0));
            }
            WM_NCDESTROY => {
                super::input::unregister_surface(hwnd);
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

    #[test]
    fn local_frames_resize_move_and_create_windows_and_layout_metrics_match_spacing()
    -> windows::core::Result<()> {
        let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let mut renderer =
            HwndDirect2DRenderer::new("Arial", 12.0, thread, WM_APP + 97, WM_APP + 98)?;
        renderer.set_suppress_show(true);
        let mut scene = RenderScene {
            size: crate::ui::render::Size {
                width: 80.0,
                height: 24.0,
            },
            background: SceneColor {
                alpha: 255,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut presentation = crate::ui::render::RenderPresentation {
            size: (80.0, 24.0),
            scale: Some(1.0),
            explicit_origin: Some((100, 120)),
            ..Default::default()
        };
        renderer.present(SurfaceId::Main, &scene, presentation)?;
        scene.size.width = 160.0;
        scene.size.height = 48.0;
        presentation.size = (160.0, 48.0);
        presentation.explicit_origin = Some((240, 260));
        renderer.repaint(SurfaceId::Main, &scene, presentation)?;
        renderer.repaint(SurfaceId::Custom(31), &scene, presentation)?;
        for id in [SurfaceId::Main, SurfaceId::Custom(31)] {
            let mut client = RECT::default();
            unsafe {
                GetClientRect(renderer.surface_hwnd(id).unwrap(), &mut client)?;
            }
            assert_eq!((client.right, client.bottom), (160, 48));
            assert_eq!(renderer.surface_origin(id), Some((240, 260)));
        }
        let mut request = TextLayoutRequest {
            text: "alpha beta gamma delta epsilon".into(),
            font: FontSpec {
                family: "Arial".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let single = renderer.measure_layout(&request)?;
        request.max_width = Some(25.0);
        let wrapped = renderer.measure_layout(&request)?;
        assert!(wrapped.height > single.height);
        assert!(wrapped.baseline > 0.0);
        request.flow.wrap = TextWrapMode::Character(25.0);
        request.line_spacing = Some(crate::ui::render::TextLineSpacing {
            height: 30.0,
            baseline: 20.0,
        });
        let spaced = renderer.measure_layout(&request)?;
        assert!((spaced.baseline - 20.0).abs() < 0.01);
        assert!(spaced.height > wrapped.height);
        renderer.retain_surfaces(&[SurfaceId::Main])?;
        assert!(renderer.surface_hwnd(SurfaceId::Custom(31)).is_none());
        Ok(())
    }

    #[test]
    fn native_measurement_uses_requested_size_instead_of_configured_presets()
    -> windows::core::Result<()> {
        let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let renderer = HwndDirect2DRenderer::new(
            "Microsoft YaHei UI",
            14.0,
            thread,
            WM_APP + 95,
            WM_APP + 96,
        )?;
        let mut request = TextLayoutRequest {
            text: "WWW jgy".into(),
            font: FontSpec {
                family: "Arial".into(),
                point_size: 12.0,
                ..Default::default()
            },
            max_width: None,
            ..Default::default()
        };
        let small = renderer.measure_layout(&request)?;
        request.font.point_size = 36.0;
        let large = renderer.measure_layout(&request)?;
        assert!(large.width > small.width * 2.9);
        assert!(large.height > small.height * 2.9);
        assert!(large.width < small.width * 3.1);
        request.font.weight = 700;
        request.font.italic = true;
        let styled = renderer.text_format(&request.font)?;
        assert_eq!(unsafe { styled.GetFontWeight() }, DWRITE_FONT_WEIGHT_BOLD);
        assert_eq!(unsafe { styled.GetFontStyle() }, DWRITE_FONT_STYLE_ITALIC);
        Ok(())
    }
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
