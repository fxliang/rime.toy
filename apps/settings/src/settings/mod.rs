//! On-demand CPUI settings process. Candidate UI and host do not depend on CPUI.
mod model;
mod pointer;
mod preview;
use crate::ui::config::schema::{SettingsFieldKind, SettingsReload};
use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{App, Appearance, Bitmap, Options, Scrollbar, Ui, Window};
use model::{Draft, EditorValue, Page};
use preview::{Preview, Request};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, PostMessageW, WM_MOUSEMOVE,
};

struct Settings {
    draft: Draft,
    pages: Vec<Page>,
    page: usize,
    form_page: usize,
    status: String,
    preview: Preview,
    preview_enabled: bool,
    preview_open: bool,
    preview_height: f64,
    preview_status: String,
    changed_at: Instant,
    last_request: String,
    confirm_close: bool,
    confirm_reload: bool,
    was_focused: bool,
    pointer_hook_installed: bool,
    dark_mode: bool,
}

impl Settings {
    fn load(path: PathBuf) -> Result<Self, Box<dyn std::error::Error>> {
        let draft = Draft::load(path)?;
        let pages = model::pages(&draft)?;
        Ok(Self {
            draft,
            pages,
            page: 0,
            form_page: 0,
            status: String::new(),
            preview: Preview::start()?,
            preview_enabled: true,
            preview_open: true,
            preview_height: 160.0,
            preview_status: "选择后端分页以预览".into(),
            changed_at: Instant::now(),
            last_request: String::new(),
            confirm_close: false,
            confirm_reload: false,
            was_focused: false,
            pointer_hook_installed: false,
            dark_mode: crate::ui::theme::apps_use_dark_mode(),
        })
    }

    fn changed(&mut self) {
        self.changed_at = Instant::now();
        self.preview_status = "正在等待更新…".into();
    }

    fn reload(&mut self) {
        match Draft::load(self.draft.path.clone()).and_then(|draft| {
            let pages = model::pages(&draft)?;
            Ok((draft, pages))
        }) {
            Ok((draft, pages)) => {
                self.draft = draft;
                self.pages = pages;
                self.page = 0;
                self.last_request.clear();
                self.status = "已重新载入配置和后端列表".into();
            }
            Err(e) => self.status = format!("重新载入失败：{e}"),
        }
    }

    fn form(&mut self, ui: &mut Ui<'_>, index: usize) {
        let page = &mut self.pages[index];
        ui.heading(&page.title);
        ui.text(&page.id).muted();
        if let Some(error) = &page.error {
            ui.text(format!("此分页暂不可编辑：{error}"));
            return;
        }
        let Some(schema) = &page.schema else {
            ui.text("此后端没有提供设置描述。");
            return;
        };
        let mut changes = Vec::new();
        for (field, value) in schema.fields.iter().zip(&mut page.values) {
            ui.key(&field.key, |ui| {
                ui.row().w_fill().gap(12).children(|ui| {
                    ui.text(field.key.strip_prefix("style.").unwrap_or(&field.key))
                        .w(190)
                        .tooltip(&field.title);
                    let before = value.clone();
                    match (&field.kind, &mut *value) {
                        (_, EditorValue::Boolean(v)) => {
                            ui.switch(v, "").aria_label(&field.title);
                        }
                        (
                            SettingsFieldKind::Number { min, max, step, .. },
                            EditorValue::Number(v),
                        ) => {
                            ui.number_input(v, *min as f64..=*max as f64)
                                .step(*step as f64)
                                .w(200)
                                .aria_label(&field.title);
                        }
                        (_, EditorValue::Text(v)) => {
                            ui.text_input(v).w_fill().aria_label(&field.title);
                        }
                        (_, EditorValue::Enum { index, values }) => {
                            let options: Vec<_> = values
                                .iter()
                                .enumerate()
                                .map(|(i, s)| {
                                    (
                                        i,
                                        if s.is_empty() {
                                            "默认 / 继承"
                                        } else {
                                            s.as_str()
                                        },
                                    )
                                })
                                .collect();
                            ui.select(index, &options).w_fill().aria_label(&field.title);
                        }
                        _ => {}
                    }
                    if before != *value {
                        changes.push((field.key.clone(), value.clone()));
                    }
                    if field.reload == SettingsReload::RestartUi {
                        ui.text("保存后需要重启 UI").muted();
                    }
                });
            });
        }
        if page.id == "legacy" {
            ui.text("layout.align_type 控制 label、text、comment 矩形的相对对齐，与行高和基线设置独立。").muted();
        }
        if ui.button("恢复本页表单默认值").clicked() {
            for (field, value) in schema.fields.iter().zip(&mut page.values) {
                *value = EditorValue::default_for(field);
                changes.push((field.key.clone(), value.clone()));
            }
        }
        let id = page.id.clone();
        if !changes.is_empty() {
            for (key, value) in changes {
                if let Err(e) = self.draft.set(&id, &key, &value) {
                    self.status = e.to_string();
                }
            }
            // Refresh dependent controls from the same parser used by preview.
            // Keep invalid in-progress edits visible so they can be corrected.
            if let Some(schema) = &page.schema {
                if let Ok(values) = schema
                    .fields
                    .iter()
                    .map(|field| self.draft.field(&id, field))
                    .collect::<std::io::Result<Vec<_>>>()
                {
                    page.values = values;
                }
            }
            self.changed();
        }
        let selected = self.draft.selected() == id;
        if ui
            .button(if selected {
                "已选为使用的后端"
            } else {
                "选择此后端（保存后生效）"
            })
            .disabled(selected)
            .clicked()
        {
            self.draft.select(&id);
            self.status = "后端选择已加入草稿".into();
        }
        ui.text("这里只列出后端公开的设置；未列出的高级配置会原样保留。")
            .muted();
    }
}

impl App for Settings {
    fn close_requested(&mut self, _window: Window) -> bool {
        self.confirm_close = self.draft.dirty();
        !self.confirm_close
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.refresh_pointer_after_activation(ui);
        while let Ok(result) = self.preview.results.try_recv() {
            self.preview_status = match result {
                Ok(()) => "已更新真实后端预览".into(),
                Err(e) => format!("预览失败：{e}"),
            };
        }
        let mut preview_rect = None;
        ui.column().fill().p(16).gap(12).children(|ui| {
            let mut buttons_left = 0.0;
            let (_, title) = ui.row().w_fill().h(32).gap(12).children_with_response(|ui| {
                ui.heading("rime.toy · UI 设置");
                ui.text(if self.draft.dirty() { "有未保存的更改" } else { "已保存" }).muted();
                ui.spacer();
                let theme_button = ui
                    .button(if self.dark_mode { "Light" } else { "Dark" })
                    .small()
                    .tooltip(if self.dark_mode { "切换浅色主题" } else { "切换深色主题" })
                    .response();
                buttons_left = theme_button.rect().x;
                if theme_button.clicked() {
                    self.dark_mode = !self.dark_mode;
                    ui.set_appearance(if self.dark_mode {
                        Appearance::Dark
                    } else {
                        Appearance::Light
                    });
                }
                if ui.button("-").small().tooltip("最小化").clicked() {
                    ui.minimize_window();
                }
                if ui.button("X").small().tooltip("关闭").clicked() {
                    self.confirm_close = self.draft.dirty();
                    if !self.confirm_close {
                        ui.quit();
                    }
                }
            });
            pointer::title_rect(title.rect(), buttons_left, ui.scale_factor());
            ui.row().w_fill().h_fill().gap(20).children(|ui| {
                ui.key("settings-sidebar", |ui| { ui.scroll()
                    .w(185)
                    .h_fill()
                    .scrollbar(Scrollbar::Auto)
                    .scrollbar_gutter()
                    .gap(8)
                    .children(|ui| {
                    if ui.button("通用").w_fill().when(self.page == 0, |b| b.primary()).clicked() { self.page = 0; self.last_request.clear(); }
                    let selected = self.draft.selected();
                    for (i, page) in self.pages.iter().enumerate() {
                        let suffix = if page.id == selected { " · 使用中" } else if page.error.is_some() { " · 不可用" } else { "" };
                        if ui.button(format!("{}{suffix}", page.title)).w_fill().when(self.page == i + 1, |b| b.primary()).clicked() {
                            self.page = i + 1; self.last_request.clear();
                        }
                    }
                    }); });
                ui.key("settings-form-scroll", |ui| { let (_, area) = ui.scroll()
                    .w_fill()
                    .h_fill()
                    .scrollbar(Scrollbar::Auto)
                    .scrollbar_gutter()
                    .gap(6)
                    .children_with_response(|ui| { ui.key(("settings-form", self.page), |ui| {
                    if self.page == 0 {
                        ui.heading("通用");
                        ui.text("默认 UI 后端");
                        let mut selected = self.draft.selected();
                        let before = selected.clone();
                        let options: Vec<_> = self.pages.iter().filter(|p| p.error.is_none()).map(|p| (p.id.clone(), p.title.as_str())).collect();
                        // Keep an unavailable configured backend visible rather than silently selecting another.
                        if !options.iter().any(|(id, _)| id == &selected) {
                            ui.text(format!("当前配置的后端不可用：{selected}"));
                        }
                        ui.select(&mut selected, &options).w_fill().aria_label("默认 UI 后端");
                        if selected != before { self.draft.select(&selected); }
                        ui.text("左侧切换分页仅切换编辑和预览；后端选择在保存后生效。");
                        ui.text(format!("配置文件：{}", self.draft.path.display())).muted();
                        ui.text("保存后由 host 的文件监视触发重载。若已关闭 UI 配置监视，请从托盘重启 UI；标记为需要重启的设置也应重启 UI。").muted();
                        ui.text("候选窗位置、语言和输入引擎设置仍由主程序管理。").muted();
                        } else {
                            self.form(ui, self.page - 1);
                        }
                    }); });
                    if self.form_page != self.page {
                        // The viewport remains the same wheel target across
                        // backend changes; only the form controls change IDs.
                        ui.set_scroll_offset(&area, 0.0);
                        self.form_page = self.page;
                    }
                });
            });
            ui.row().w_fill().gap(12).children(|ui| {
                if ui.button(if self.preview_open { "收起预览" } else { "展开预览" }).clicked() {
                    self.preview_open = !self.preview_open;
                }
                if self.preview_open {
                    if ui.switch(&mut self.preview_enabled, "显示真实候选窗预览").changed() { self.last_request.clear(); }
                    ui.text("预览高度");
                    ui.number_input(&mut self.preview_height, 80.0..=320.0).step(20.0).w(130).aria_label("预览高度");
                }
            });
            if self.preview_open {
                ui.text(&self.preview_status).muted();
                preview_rect = Some(ui.custom_area(0, cpui::Sizing::FILL, self.preview_height as f32).response().rect());
            }
            ui.row().w_fill().gap(12).children(|ui| {
                if ui.button("保存").primary().disabled(!self.draft.dirty()).clicked() {
                    self.status = match self.draft.save() {
                        Ok(()) => "配置已保存，等待 host 重载；若未启用监视或设置要求重启，请从托盘重启 UI。".into(),
                        Err(e) => format!("保存失败：{e}"),
                    };
                }
                if ui.button("重新载入").clicked() {
                    if self.draft.dirty() { self.confirm_reload = true; } else { self.reload(); }
                }
                ui.text(&self.status).muted();
            });
        });
        if std::mem::take(&mut self.confirm_close) {
            ui.open_dialog("discard-close");
        }
        if ui
            .alert_dialog("discard-close", "放弃未保存的更改并关闭？")
            .confirm("放弃并关闭")
            .danger()
            .confirmed()
        {
            ui.quit();
        }
        if std::mem::take(&mut self.confirm_reload) {
            ui.open_dialog("discard-reload");
        }
        if ui
            .alert_dialog("discard-reload", "放弃草稿并重新载入配置？")
            .confirm("重新载入")
            .danger()
            .confirmed()
        {
            self.reload();
        }

        if let Ok(handle) = ui.window_handle() {
            if let RawWindowHandle::Win32(handle) = handle.as_raw() {
                let page = self.page.checked_sub(1).and_then(|i| self.pages.get(i));
                let enabled = self.preview_open
                    && self.preview_enabled
                    && page.is_some_and(|p| p.error.is_none() && p.schema.is_some());
                let mut config = match self.draft.config() {
                    Ok(c) => c,
                    Err(_) => return,
                };
                if let Some(page) = page {
                    config.backend = page.id.clone();
                }
                let scale = ui.scale_factor();
                let color = ui.theme().background;
                let background = (color.r * 255.0).round() as u32
                    | ((color.g * 255.0).round() as u32) << 8
                    | ((color.b * 255.0).round() as u32) << 16;
                let (offset, size) = if let Some(rect) = preview_rect {
                    let offset = ((rect.x + 8.0) * scale, (rect.y + 8.0) * scale);
                    let size = (
                        ((rect.w - 16.0).max(1.0) * scale) as i32,
                        ((rect.h - 16.0).max(1.0) * scale) as i32,
                    );
                    (offset, size)
                } else {
                    ((0.0, 0.0), (1, 1))
                };
                let key = format!(
                    "{:?}:{:?}",
                    config.backend,
                    config.backends.get(&config.backend)
                );
                let signature = format!(
                    "{key}:{enabled}:{}:{background}:{offset:?}:{size:?}",
                    self.dark_mode
                );
                if signature != self.last_request
                    && (!enabled || self.changed_at.elapsed() >= Duration::from_millis(200))
                {
                    if self.preview.send(Request {
                        config,
                        path: self.draft.path.clone(),
                        key,
                        owner: handle.hwnd.get(),
                        offset: (offset.0 as i32, offset.1 as i32),
                        size,
                        enabled,
                        dark_mode: self.dark_mode,
                        background,
                    }) {
                        self.last_request = signature;
                    }
                }
            }
        }
        // Refresh after layout/request changes, so a resize does not first
        // render the previous viewport and then immediately render the new one.
        self.preview.refresh();
        if self.preview.is_loading() {
            self.preview_status = "正在加载后端预览…".into();
        }
        ui.request_repaint_after(Duration::from_millis(100));
    }
}

impl Settings {
    /// winit does not always send a fresh cursor-move event after another
    /// application gives this window focus. Replaying the current pointer
    /// position restores CPUI's scroll-area hit target without moving the
    /// user's cursor.
    fn refresh_pointer_after_activation(&mut self, ui: &Ui<'_>) {
        let Ok(handle) = ui.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        if !self.pointer_hook_installed {
            match pointer::install(hwnd) {
                Ok(()) => self.pointer_hook_installed = true,
                Err(error) => self.status = format!("滚轮定位初始化失败：{error}"),
            }
        }
        let focused = unsafe { GetForegroundWindow() == hwnd };
        if focused && !self.was_focused {
            let mut point = POINT::default();
            if unsafe { GetCursorPos(&mut point) }.is_ok()
                && unsafe { ScreenToClient(hwnd, &mut point) }.as_bool()
            {
                let packed =
                    LPARAM(((point.x as u16 as u32) | ((point.y as u16 as u32) << 16)) as isize);
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), packed);
                }
            }
        }
        self.was_focused = focused;
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let path = match args.next() {
        Some(arg) if arg == "--config" => {
            PathBuf::from(args.next().ok_or("--config 需要配置文件路径")?)
        }
        Some(_) => return Err("用法：rime.toy.settings.exe [--config <rime.toy.ui.toml>]".into()),
        None => std::env::current_exe()?
            .parent()
            .ok_or("程序目录不可用")?
            .join("rime.toy.ui.toml"),
    };
    if args.next().is_some() {
        return Err("多余的命令行参数".into());
    }
    let path = if path.is_relative() {
        std::env::current_dir()?.join(path)
    } else {
        path
    };
    crate::dpi::initialize()?;
    let settings = Settings::load(path)?;
    let icon = application_icon();
    let environment = crate::ui::environment::query(None)?;
    let width = 1120.0_f32.min(((environment.work_area.width - 32.0) / environment.scale).max(1.0));
    let height =
        760.0_f32.min(((environment.work_area.height - 32.0) / environment.scale).max(1.0));
    let mut options = Options::new("rime.toy · UI 设置")
        .size(width, height)
        .resizable(false)
        .decorations(false);
    if let Some(icon) = icon {
        options = options.icon(icon);
    }
    cpui::run(options, settings)?;
    Ok(())
}

/// The ICO contains a 256px PNG entry in addition to the classic DIB entries.
/// CPUI accepts RGBA/PNG bitmaps, so use that entry for the taskbar and window
/// icon while the same ICO remains embedded in the executable resources.
fn application_icon() -> Option<Bitmap> {
    let bytes = include_bytes!("../../../../resource/rime.toy.ico");
    let count = u16::from_le_bytes(bytes.get(4..6)?.try_into().ok()?) as usize;
    for entry in bytes.get(6..6 + count * 16)?.chunks_exact(16) {
        let length = u32::from_le_bytes(entry.get(8..12)?.try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(entry.get(12..16)?.try_into().ok()?) as usize;
        let image = bytes.get(offset..offset.checked_add(length)?)?;
        if image.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Bitmap::from_png(image).ok();
        }
    }
    None
}
