use super::{
    Hit, Interaction, Layout, PointerEvent, Rect, Settings, Theme, UiAction, UiBackend, UiModel,
    enabled,
};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// Owns its HWND and D2D HWND target; no legacy layout or display list is used.
pub struct Win10Backend {
    hwnd: HWND,
    factory: ID2D1Factory,
    write: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    format: IDWriteTextFormat,
    small: IDWriteTextFormat,
    settings: Settings,
    dark: bool,
    layout: Layout,
    model: UiModel,
    interaction: Interaction,
    origin: (i32, i32),
    scale: f32,
    bounds: Option<(i32, i32, i32, i32)>,
    visible: bool,
    splits: Vec<(f32, f32)>,
    #[cfg(test)]
    suppress_show: bool,
}

impl Win10Backend {
    pub fn new(
        settings: Settings,
        thread: u32,
        theme: u32,
        repaint: u32,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        settings.validate()?;
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (format, small) = formats(&write, &settings)?;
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
                    return Err(error.into());
                }
            };
            // Install only after all fallible graphics/font creation has succeeded.
            if let Err(error) =
                SetWindowSubclass(hwnd, Some(window_proc), repaint as usize, thread as usize).ok()
            {
                let _ = DestroyWindow(hwnd);
                return Err(error.into());
            }
            if let Err(error) = crate::ui::theme::watch_settings(hwnd, thread, theme) {
                let _ = DestroyWindow(hwnd);
                return Err(error.into());
            }
            Ok(Self {
                hwnd,
                factory,
                write,
                target: Some(target),
                format,
                small,
                settings,
                dark: crate::ui::theme::apps_use_dark_mode(),
                layout: Layout::default(),
                model: UiModel::default(),
                interaction: Interaction::default(),
                origin: (0, 0),
                scale: 1.0,
                bounds: None,
                visible: false,
                splits: Vec::new(),
                #[cfg(test)]
                suppress_show: false,
            })
        }
    }

    pub fn configure(&mut self, settings: Settings) -> Result<(), Box<dyn std::error::Error>> {
        settings.validate()?;
        let (format, small) = formats(&self.write, &settings)?;
        self.format = format;
        self.small = small;
        self.settings = settings;
        self.interaction = Interaction::default();
        Ok(())
    }

    pub fn set_dark_mode(&mut self, dark: bool) -> bool {
        let changed = self.dark != dark;
        self.dark = dark;
        changed && self.settings.theme == Theme::System
    }

    fn measure(&self, value: &str, small: bool) -> windows::core::Result<f32> {
        unsafe {
            let value: Vec<u16> = value.encode_utf16().collect();
            let layout = self.write.CreateTextLayout(
                &value,
                if small { &self.small } else { &self.format },
                1_000_000.0,
                1000.0,
            )?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(metrics.widthIncludingTrailingWhitespace)
        }
    }

    fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        if !self.visible {
            return None;
        }
        self.layout.hit(
            (x as f32 - self.origin.0 as f32) / self.scale,
            (y as f32 - self.origin.1 as f32) / self.scale,
        )
    }

    fn draw(&mut self) -> windows::core::Result<()> {
        let dark = match self.settings.theme {
            Theme::System => self.dark,
            Theme::Light => false,
            Theme::Dark => true,
        };
        let (background, border, active, hover, text, secondary, disabled) = if dark {
            (
                0x202020, 0x484848, 0x164e70, 0x383838, 0xf5f5f5, 0xbebebe, 0x777777,
            )
        } else {
            (
                0xf8f8f8, 0xd9d9d9, 0xa6d8ff, 0xdcdcdc, 0x111111, 0x555555, 0xa5a5a5,
            )
        };
        let target = self.target.as_ref().unwrap();
        unsafe {
            let brush = target.CreateSolidColorBrush(&color(text), None)?;
            target.BeginDraw();
            target.Clear(Some(&color(background)));
            // Everything between BeginDraw/EndDraw is infallible.
            let draw_text = |value: &str, bounds: Rect, small: bool, rgb| {
                let value: Vec<u16> = value.encode_utf16().collect();
                brush.SetColor(&color(rgb));
                target.DrawText(
                    &value,
                    if small { &self.small } else { &self.format },
                    &rect(bounds),
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            };
            let mut y = 0.0;
            for value in [
                &self.model.context.preedit.value,
                &self.model.context.auxiliary.value,
            ] {
                if !value.is_empty() {
                    draw_text(
                        value,
                        Rect {
                            x: 10.0,
                            y,
                            width: (self.layout.width - 20.0).max(0.0),
                            height: self.layout.row,
                        },
                        false,
                        text,
                    );
                    y += self.layout.row;
                }
            }
            for cell in &self.layout.cells {
                let usable = enabled(&self.model, cell.hit);
                let selected =
                    matches!(cell.hit, Hit::Candidate(i) if i == self.model.context.highlighted);
                if selected || (usable && self.interaction.hovered == Some(cell.hit)) {
                    brush.SetColor(&color(if selected { active } else { hover }));
                    target.FillRectangle(&rect(cell.rect), &brush);
                }
                let mut bounds = cell.rect;
                bounds.x += 10.0;
                bounds.width = (bounds.width - 20.0).max(0.0);
                match cell.hit {
                    Hit::Candidate(i) => {
                        let candidate = &self.model.context.candidates[i];
                        // Widths are measured before BeginDraw; use cached splits.
                        let label = format!("{} ", candidate.label);
                        let label_width = self.splits[i].0;
                        let primary_width = self.splits[i].1;
                        let mut label_bounds = bounds;
                        label_bounds.width = label_bounds.width.min(label_width);
                        draw_text(&label, label_bounds, true, secondary);
                        bounds.x += label_width;
                        bounds.width = (bounds.width - label_width).max(0.0);
                        let mut primary_bounds = bounds;
                        primary_bounds.width = primary_bounds.width.min(primary_width);
                        draw_text(&candidate.text, primary_bounds, false, text);
                        bounds.x += primary_width + 8.0;
                        bounds.width = (bounds.width - primary_width - 8.0).max(0.0);
                        if bounds.width > 0.0 {
                            draw_text(&candidate.comment, bounds, true, secondary);
                        }
                    }
                    Hit::Previous | Hit::Next => draw_text(
                        if cell.hit == Hit::Previous {
                            "‹"
                        } else {
                            "›"
                        },
                        bounds,
                        false,
                        if usable { text } else { disabled },
                    ),
                }
                if cell.hit == Hit::Previous {
                    brush.SetColor(&color(border));
                    target.DrawLine(
                        windows_numerics::Vector2 {
                            x: cell.rect.x,
                            y: cell.rect.y,
                        },
                        windows_numerics::Vector2 {
                            x: cell.rect.x,
                            y: cell.rect.y + cell.rect.height,
                        },
                        &brush,
                        1.0,
                        None,
                    );
                }
            }
            brush.SetColor(&color(border));
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: self.layout.width - 0.5,
                    bottom: self.layout.height - 0.5,
                },
                &brush,
                1.0,
                None,
            );
            if self.layout.header > 0.0 && !self.model.context.candidates.is_empty() {
                target.DrawLine(
                    windows_numerics::Vector2 {
                        x: 0.0,
                        y: self.layout.header,
                    },
                    windows_numerics::Vector2 {
                        x: self.layout.width,
                        y: self.layout.header,
                    },
                    &brush,
                    1.0,
                    None,
                );
            }
            target.EndDraw(None, None)
        }
    }
}

impl UiBackend for Win10Backend {
    type Error = windows::core::Error;
    fn name(&self) -> &'static str {
        "win10"
    }

    fn update(&mut self, model: &UiModel) -> Result<(), Self::Error> {
        // A highlight response to our own press must preserve that press.
        let mut old_context = self.model.context.clone();
        old_context.highlighted = model.context.highlighted;
        if old_context != model.context
            || self.model.status != model.status
            || self.model.application != model.application
            || self.model.input_position != model.input_position
            || self.model.panel_position != model.panel_position
        {
            self.interaction = Interaction::default();
        }
        self.model = model.clone();
        if model.status.disabled || model.context.is_empty() {
            self.visible = false;
            self.layout = Layout::default();
            self.interaction = Interaction::default();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            return Ok(());
        }
        let anchor = model.input_position.unwrap_or_else(|| {
            let mut point = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut point);
            }
            Rect {
                x: point.x as f32,
                y: point.y as f32,
                ..Default::default()
            }
        });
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
        self.scale = dpi_x.max(1) as f32 / 96.0;
        let work = info.rcWork;
        let max = self
            .settings
            .max_width
            .min((work.right - work.left) as f32 / self.scale);
        let row = 46.0_f32.max(self.settings.font_point * 96.0 / 72.0 * 1.8);
        let mut widths = Vec::new();
        self.splits.clear();
        for candidate in &model.context.candidates {
            let label = self.measure(&format!("{} ", candidate.label), true)?;
            let primary = self.measure(&candidate.text, false)?;
            let comment = if candidate.comment.is_empty() {
                0.0
            } else {
                self.measure(&candidate.comment, true)? + 8.0
            };
            widths.push(20.0 + label + primary + comment);
            self.splits.push((label, primary));
        }
        let mut header_width = 0.0_f32;
        let mut lines = 0;
        for value in [&model.context.preedit.value, &model.context.auxiliary.value] {
            if !value.is_empty() {
                header_width = header_width.max(self.measure(value, false)? + 20.0);
                lines += 1;
            }
        }
        self.layout = Layout::new(&widths, header_width, lines, max, row);
        let width = (self.layout.width * self.scale).ceil().max(1.0) as i32;
        let height = (self.layout.height * self.scale)
            .ceil()
            .max(1.0)
            .min((work.bottom - work.top) as f32) as i32;
        // Restrict hit geometry to the actual surface when the monitor is too short.
        self.layout.height = height as f32 / self.scale;
        let (x, y) = place(model.panel_position, anchor, width, height, work);
        self.origin = (x, y);
        let bounds = (x, y, width, height);
        unsafe {
            if self.bounds != Some(bounds) {
                SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE,
                )?;
                self.bounds = Some(bounds);
            }
            let size = D2D_SIZE_U {
                width: width as u32,
                height: height as u32,
            };
            if let Some(target) = &self.target {
                target.SetDpi(dpi_x as f32, dpi_x as f32);
                if let Err(error) = target.Resize(&size) {
                    self.target = None;
                    return Err(error);
                }
            } else {
                self.target = Some(self.factory.CreateHwndRenderTarget(
                    &D2D1_RENDER_TARGET_PROPERTIES {
                        dpiX: dpi_x as f32,
                        dpiY: dpi_x as f32,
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
                )?);
            }
        }
        if let Err(error) = self.draw() {
            self.target = None;
            // Retry a lost target once, within this presentation transaction.
            if error.code() == D2DERR_RECREATE_TARGET {
                unsafe {
                    self.target = Some(self.factory.CreateHwndRenderTarget(
                        &D2D1_RENDER_TARGET_PROPERTIES {
                            dpiX: dpi_x as f32,
                            dpiY: dpi_x as f32,
                            ..Default::default()
                        },
                        &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                            hwnd: self.hwnd,
                            pixelSize: D2D_SIZE_U {
                                width: width as u32,
                                height: height as u32,
                            },
                            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                        },
                    )?);
                }
                self.draw()?;
            } else {
                return Err(error);
            }
        }
        if !self.visible {
            #[cfg(test)]
            let show = !self.suppress_show;
            #[cfg(not(test))]
            let show = true;
            if show {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
            }
            self.visible = true;
        }
        Ok(())
    }

    fn handle_pointer(&mut self, event: PointerEvent) -> Option<UiAction> {
        let hit = match event {
            PointerEvent::LeftPress { x, y }
            | PointerEvent::LeftRelease { x, y }
            | PointerEvent::Move { x, y }
            | PointerEvent::LeftClick { x, y }
            | PointerEvent::Wheel { x, y, .. } => {
                let local_y = (y as f32 - self.origin.1 as f32) / self.scale;
                if local_y >= self.layout.height {
                    None
                } else {
                    self.hit(x, y)
                }
            }
            PointerEvent::Cancel => None,
        };
        if matches!(event, PointerEvent::Wheel { .. }) && hit.is_none() {
            return None;
        }
        self.interaction.handle(event, hit, &self.model)
    }

    fn take_repaint_request(&mut self) -> bool {
        std::mem::take(&mut self.interaction.repaint)
    }
}

impl Drop for Win10Backend {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn formats(
    write: &IDWriteFactory,
    settings: &Settings,
) -> windows::core::Result<(IDWriteTextFormat, IDWriteTextFormat)> {
    let family: Vec<u16> = settings.font_face.encode_utf16().chain(Some(0)).collect();
    let make = |factor| -> windows::core::Result<IDWriteTextFormat> {
        unsafe {
            let format = write.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                settings.font_point * 96.0 / 72.0 * factor,
                w!("zh-CN"),
            )?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(format)
        }
    };
    Ok((make(1.0)?, make(0.75)?))
}

fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.0,
        g: ((rgb >> 8) & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a: 1.0,
    }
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
    use crate::protocol::model::{Candidate, Text};
    use crate::protocol::view::HostUiPort;
    use crate::transport::local::local_ui_link;
    use crate::ui::UiSession;

    #[test]
    fn hidden_native_target_presents_models_and_roundtrips_press_highlight_release()
    -> Result<(), Box<dyn std::error::Error>> {
        unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
            .ok()?;
        }
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe {
                    windows::Win32::System::Com::CoUninitialize();
                }
            }
        }
        let _com = Com;
        let mut message = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        }
        let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let mut view = Win10Backend::new(
            Settings {
                max_width: 200.0,
                ..Default::default()
            },
            thread,
            WM_APP + 80,
            WM_APP + 81,
        )?;
        view.suppress_show = true;
        let hwnd = view.hwnd;
        let (mut host, link) = local_ui_link();
        let mut session = UiSession::new(link, view);
        let mut model = UiModel {
            revision: 1,
            ..Default::default()
        };
        model.input_position = Some(Rect {
            x: -100.0,
            y: 100.0,
            width: 1.0,
            height: 20.0,
        });
        model.context.preedit = Text::new("ni hao");
        model.context.auxiliary = Text::new("辅助提示");
        model.context.total_pages = 1;
        model.context.candidates = vec![
            Candidate {
                label: "a".into(),
                text: "你好😀".into(),
                comment: "hello".into(),
            },
            Candidate {
                label: "b".into(),
                text: "很长的候选文本用于宽度约束".into(),
                comment: String::new(),
            },
        ];
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        let view = session.ui().backend();
        assert!(view.target.is_some());
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        assert_eq!(view.layout.header, view.layout.row * 2.0);
        assert!(view.layout.width <= 200.0);
        let cell = view
            .layout
            .cells
            .iter()
            .find(|c| c.hit == Hit::Candidate(1))
            .unwrap()
            .rect;
        let x = view.origin.0 + ((cell.x + 3.0) * view.scale) as i32;
        let y = view.origin.1 + ((cell.y + 3.0) * view.scale) as i32;
        assert!(
            session
                .handle_pointer(PointerEvent::LeftPress { x, y })
                .unwrap()
        );
        assert_eq!(
            host.try_intent().unwrap().unwrap().action,
            UiAction::HighlightCandidate(1)
        );
        model.context.highlighted = 1;
        model.revision = 2;
        host.publish_model(model.clone()).unwrap();
        session.flush_ui().unwrap();
        assert_eq!(session.ui().backend().interaction.pressed, Some(1));
        assert!(
            session
                .handle_pointer(PointerEvent::LeftRelease { x, y })
                .unwrap()
        );
        let selected = host.try_intent().unwrap().unwrap();
        assert_eq!(selected.revision, 2);
        assert_eq!(selected.action, UiAction::SelectCandidate(1));
        session.flush_ui().unwrap();

        // Fast release and cancellation must work before a local repaint flush.
        session
            .handle_pointer(PointerEvent::LeftPress { x, y })
            .unwrap();
        assert!(session.ui().needs_refresh());
        session
            .handle_pointer(PointerEvent::LeftRelease { x, y })
            .unwrap();
        assert_eq!(
            host.try_intent().unwrap().unwrap().action,
            UiAction::HighlightCandidate(1)
        );
        assert_eq!(
            host.try_intent().unwrap().unwrap().action,
            UiAction::SelectCandidate(1)
        );
        session.flush_ui().unwrap();
        session
            .handle_pointer(PointerEvent::LeftPress { x, y })
            .unwrap();
        host.try_intent().unwrap();
        session.handle_pointer(PointerEvent::Cancel).unwrap();
        session.flush_ui().unwrap();
        session
            .handle_pointer(PointerEvent::LeftRelease { x, y })
            .unwrap();
        assert!(host.try_intent().unwrap().is_none());

        session
            .handle_pointer(PointerEvent::LeftPress { x, y })
            .unwrap();
        host.try_intent().unwrap();
        model.revision = 3;
        session.ui_mut().stage_model(model.clone());
        session
            .handle_pointer(PointerEvent::LeftRelease { x, y })
            .unwrap();
        assert_eq!(session.ui().backend().interaction.pressed, None);
        assert!(host.try_intent().unwrap().is_none());
        session.flush_ui().unwrap();

        // Target recreation and settings replacement while the HWND stays hidden.
        session.ui_mut().backend_mut().target = None;
        session.ui_mut().backend_mut().configure(Settings {
            theme: Theme::Dark,
            ..Default::default()
        })?;
        let settings = session.ui().backend().settings.clone();
        assert!(
            session
                .ui_mut()
                .backend_mut()
                .configure(Settings {
                    font_point: 0.0,
                    ..Default::default()
                })
                .is_err()
        );
        assert_eq!(session.ui().backend().settings, settings);
        session.ui_mut().mark_dirty();
        session.flush_ui().unwrap();
        assert!(session.ui().backend().target.is_some());
        model.context = Default::default();
        model.revision = 4;
        host.publish_model(model).unwrap();
        session.flush_ui().unwrap();
        assert!(!session.ui().backend().visible);
        assert!(session.ui().backend().layout.cells.is_empty());
        drop(session);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
        Ok(())
    }

    #[test]
    fn placement_respects_negative_work_area_and_fixed_positions() {
        use crate::protocol::model::PanelPosition::*;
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
