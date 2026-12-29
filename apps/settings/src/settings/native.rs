//! Win32 controls own editing, IME, focus and accessibility. Coordinates and
//! scroll offsets are logical pixels; only HWND placement is physical pixels.
//! Window procedures enqueue events, never borrow application state: Win32
//! synchronously re-enters them during control creation, layout and destruction.
use super::{
    model::{self, Draft, EditorValue, Page},
    preview::{Preview, Request},
};
use crate::ui::config::schema::{SettingsFieldKind, SettingsReload};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            LibraryLoader::GetModuleHandleW,
            SystemServices::{
                SS_CENTERIMAGE, SS_EDITCONTROL, SS_ENDELLIPSIS, SS_NOPREFIX, SS_NOTIFY,
            },
        },
        UI::{
            Controls::{
                BST_CHECKED, SetScrollInfo, TBM_SETPOS, TBM_SETRANGEMAX, TBS_NOTICKS,
                TOOLTIPS_CLASSW, TRACKBAR_CLASS, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW,
                TTM_SETMAXTIPWIDTH, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
            },
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const SIDEBAR: usize = 100;
const SAVE: usize = 101;
const RELOAD: usize = 102;
const COLLAPSE: usize = 103;
const ENABLE: usize = 104;
const SELECT: usize = 105;
const RESET: usize = 106;
const HEIGHT: usize = 107;
const BACKEND: usize = 108;
const GROUP: usize = 109;
const SIDEBAR_GROUP: usize = 110;
const FIELD: usize = 1000;
const SLIDER: usize = 20000;
// commctrl.h defines this as WM_USER; the windows crate omits the alias.
const TBM_GETPOS: u32 = WM_USER;
const WINDOW_CLASS: PCWSTR = w!("rime.toy.settings.native");
const PANE_CLASS: PCWSTR = w!("rime.toy.settings.form");

fn sidebar_rows(pages: &[Page]) -> Vec<usize> {
    let mut entries: Vec<_> = pages
        .iter()
        .enumerate()
        .map(|(index, page)| {
            (
                page.id.contains(':'),
                page.title.to_lowercase(),
                &page.id,
                index + 1,
            )
        })
        .collect();
    entries.sort();
    let mut rows = vec![0];
    rows.extend(entries.into_iter().map(|(_, _, _, page)| page));
    rows
}

struct Loaded {
    draft: Draft,
    pages: Vec<Page>,
}

// Only owned data crosses threads. HWND/COM/preview resources stay on the STA.
struct Loader(Receiver<Result<Loaded, String>>);
impl Loader {
    fn start(path: PathBuf) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("settings-load".into())
            .spawn(move || {
                let start = Instant::now();
                let result = (|| {
                    let draft = Draft::load(path)?;
                    super::trace_since(start, "draft loaded");
                    let pages = model::pages(&draft)?;
                    super::trace_since(start, "all page models loaded");
                    Ok(Loaded { draft, pages })
                })()
                .map_err(|e: std::io::Error| e.to_string());
                super::flush_trace();
                // Closing the window drops the receiver; never wait for the worker.
                let _ = sender.send(result);
            })?;
        Ok(Self(receiver))
    }

    fn poll(&self) -> Option<Result<Loaded, String>> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("后台加载线程已退出。".into())),
        }
    }
}

enum Event {
    Command(usize, u32, HWND),
    Resize,
    Dpi(u32, RECT),
    Scroll(HWND, u32, i32),
    Slide(HWND),
    Close,
    Tick,
}
thread_local! { static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) }; }
fn queue(event: Event) {
    EVENTS.with_borrow_mut(|q| q.push(event));
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn text(hwnd: HWND) -> String {
    let mut buffer = vec![0; unsafe { GetWindowTextLengthW(hwnd) }.max(0) as usize + 1];
    let n = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..n as usize])
}
fn set_text(hwnd: HWND, value: &str) {
    // Loading/status text is checked by the periodic tick. Setting identical text
    // still invalidates native controls and can visibly flash their background.
    if text(hwnd) == value {
        return;
    }
    let value = wide(value);
    let _ = unsafe { SetWindowTextW(hwnd, PCWSTR(value.as_ptr())) };
}
fn send(hwnd: HWND, msg: u32, value: usize) -> isize {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(value)), Some(LPARAM(0))).0 }
}
fn checked(hwnd: HWND) -> bool {
    send(hwnd, BM_GETCHECK, 0) == BST_CHECKED.0 as isize
}
fn scale(value: i32, dpi: u32) -> i32 {
    ((value as i64 * dpi as i64 + 48) / 96) as i32
}
fn logical(value: i32, dpi: u32) -> i32 {
    ((value as i64 * 96 + dpi as i64 / 2) / dpi.max(1) as i64) as i32
}
fn settings_bounds(dpi: u32, work: RECT, origin: Option<POINT>) -> RECT {
    let width = scale(1120, dpi).min((work.right - work.left - scale(24, dpi)).max(1));
    let height = scale(800, dpi).min((work.bottom - work.top - scale(24, dpi)).max(1));
    let origin = origin.unwrap_or(POINT {
        x: work.left + (work.right - work.left - width) / 2,
        y: work.top + (work.bottom - work.top - height) / 2,
    });
    let left = origin.x.clamp(work.left, work.right - width);
    let top = origin.y.clamp(work.top, work.bottom - height);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}
fn monitor_dpi(hwnd: HWND) -> u32 {
    let (mut x, mut y) = (96, 96);
    let _ = unsafe {
        GetDpiForMonitor(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            MDT_EFFECTIVE_DPI,
            &mut x,
            &mut y,
        )
    };
    x.max(96)
}
fn client(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut r) };
    r
}
fn place(hwnd: HWND, x: i32, y: i32, width: i32, height: i32, dpi: u32) {
    let (x, y, width, height) = (
        scale(x, dpi),
        scale(y, dpi),
        scale(width.max(1), dpi),
        scale(height.max(1), dpi),
    );
    let mut before = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut before) }.is_ok() {
        let parent = unsafe { GetParent(hwnd) }.unwrap_or_default();
        let mut origin = POINT {
            x: before.left,
            y: before.top,
        };
        let _ = unsafe { ScreenToClient(parent, &mut origin) };
        if origin.x == x
            && origin.y == y
            && before.right - before.left == width
            && before.bottom - before.top == height
        {
            return;
        }
    }
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    };
}

/// Keep intermediate destruction/creation and scrolling positions off screen.
/// WM_SETREDRAW removes WS_VISIBLE, so nested guards must not re-enable drawing.
struct RedrawGuard(HWND, bool);
impl RedrawGuard {
    fn new(hwnd: HWND) -> Self {
        let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
        if visible {
            send(hwnd, WM_SETREDRAW, 0);
        }
        Self(hwnd, visible)
    }
}
impl Drop for RedrawGuard {
    fn drop(&mut self) {
        if self.1 {
            send(self.0, WM_SETREDRAW, 1);
            let _ = unsafe {
                RedrawWindow(
                    Some(self.0),
                    None,
                    None,
                    RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_FRAME,
                )
            };
        }
    }
}

const ROW_HEIGHT: i32 = 36;

struct Row {
    label: HWND,
    editor: HWND,
    slider: HWND,
    index: Option<usize>,
    y: i32,
    height: i32,
    note: Option<String>,
    // Tooltip controls retain this pointer until the form is destroyed.
    _tip: Vec<u16>,
}
struct Settings {
    hwnd: HWND,
    pane: HWND,
    tooltip: HWND,
    sidebar: HWND,
    sidebar_group: HWND,
    heading: HWND,
    status: HWND,
    preview_status: HWND,
    save: HWND,
    reload: HWND,
    collapse: HWND,
    enable: HWND,
    height: HWND,
    draft: Draft,
    pages: Vec<Page>,
    page: usize,
    rows: Vec<Row>,
    choices: Vec<String>,
    errors: BTreeMap<usize, String>,
    font: HFONT,
    dpi: u32,
    scroll: i32,
    content: i32,
    preview: Preview,
    preview_open: bool,
    preview_height: i32,
    preview_rect: RECT,
    changed_at: Instant,
    last_request: String,
    last_inputs: String,
    loading: Option<Loader>,
}

impl Settings {
    fn control(
        &self,
        parent: HWND,
        class: PCWSTR,
        title: &str,
        id: usize,
        style: WINDOW_STYLE,
    ) -> windows::core::Result<HWND> {
        let title = wide(title);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                class,
                PCWSTR(title.as_ptr()),
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                1,
                1,
                Some(parent),
                Some(HMENU(id as *mut _)),
                Some(GetModuleHandleW(None)?.into()),
                None,
            )
        }?;
        send(hwnd, WM_SETFONT, self.font.0 as usize);
        Ok(hwnd)
    }
    fn loaded(data: Loaded, hwnd: HWND) -> Result<Self, Box<dyn std::error::Error>> {
        let start = Instant::now();
        let Loaded { draft, pages } = data;
        let mut s = Self {
            hwnd,
            pane: HWND::default(),
            tooltip: HWND::default(),
            sidebar: HWND::default(),
            sidebar_group: HWND::default(),
            heading: HWND::default(),
            status: HWND::default(),
            preview_status: HWND::default(),
            save: HWND::default(),
            reload: HWND::default(),
            collapse: HWND::default(),
            enable: HWND::default(),
            height: HWND::default(),
            draft,
            pages,
            page: 0,
            rows: Vec::new(),
            choices: Vec::new(),
            errors: BTreeMap::new(),
            font: HFONT::default(),
            dpi: monitor_dpi(hwnd),
            scroll: 0,
            content: 0,
            preview: Preview::start()?,
            preview_open: true,
            preview_height: 160,
            preview_rect: RECT::default(),
            changed_at: Instant::now(),
            last_request: String::new(),
            last_inputs: String::new(),
            loading: None,
        };
        s.replace_font()?;
        s.sidebar_group = s.control(
            hwnd,
            w!("BUTTON"),
            "",
            SIDEBAR_GROUP,
            WS_CLIPSIBLINGS | WINDOW_STYLE(BS_GROUPBOX as u32),
        )?;
        s.sidebar = s.control(
            hwnd,
            w!("LISTBOX"),
            "设置分页",
            SIDEBAR,
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE((LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32),
        )?;
        // A native group box is a sibling frame, not a control-parent HWND;
        // keep the scrollable pane's tab navigation and clipping independent.
        s.heading = s.control(
            hwnd,
            w!("BUTTON"),
            "通用",
            GROUP,
            WS_CLIPSIBLINGS | WINDOW_STYLE(BS_GROUPBOX as u32),
        )?;
        for frame in [s.sidebar_group, s.heading] {
            unsafe { SetWindowSubclass(frame, Some(group_proc), 1, 0) }.ok()?;
        }
        s.pane = unsafe {
            CreateWindowExW(
                // Buffer only the native form subtree. Applying COMPOSITED to
                // the top-level window would also affect the DComp/Web/XAML preview.
                WS_EX_CONTROLPARENT | WS_EX_COMPOSITED,
                PANE_CLASS,
                w!("设置表单"),
                WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_CLIPCHILDREN | WS_CLIPSIBLINGS | WS_TABSTOP,
                0,
                0,
                1,
                1,
                Some(hwnd),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )
        }?;
        // The frame overlaps the pane's rectangle. Keep it behind the pane so
        // WS_CLIPSIBLINGS never clips out the form's buffered child painting.
        unsafe {
            SetWindowPos(
                s.sidebar_group,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )?;
            SetWindowPos(
                s.heading,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        }?;
        s.status = s.control(
            hwnd,
            w!("STATIC"),
            "修改保留在草稿中；保存后生效。",
            0,
            WINDOW_STYLE(SS_CENTERIMAGE.0 | SS_NOPREFIX.0),
        )?;
        s.preview_status =
            s.control(hwnd, w!("STATIC"), "选择后端分页以预览", 0, WINDOW_STYLE(0))?;
        s.save = s.control(
            hwnd,
            w!("BUTTON"),
            "保存",
            SAVE,
            WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
        )?;
        s.reload = s.control(hwnd, w!("BUTTON"), "重新载入", RELOAD, WS_TABSTOP)?;
        s.collapse = s.control(hwnd, w!("BUTTON"), "收起预览", COLLAPSE, WS_TABSTOP)?;
        s.enable = s.control(
            hwnd,
            w!("BUTTON"),
            "显示真实预览",
            ENABLE,
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        )?;
        send(s.enable, BM_SETCHECK, BST_CHECKED.0 as usize);
        s.height = s.control(
            hwnd,
            w!("COMBOBOX"),
            "预览高度",
            HEIGHT,
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
        )?;
        for value in [80, 120, 160, 200, 240, 280, 320] {
            s.add_string(s.height, &format!("预览高度 {value}"));
        }
        send(s.height, CB_SETCURSEL, 2);
        s.fill_sidebar();
        s.build_form()?;
        super::trace_since(start, "controls ready");
        Ok(s)
    }
    fn replace_font(&mut self) -> windows::core::Result<()> {
        // 10.5 point UI font; GDI/Windows performs system font fallback for CJK.
        let font = unsafe {
            CreateFontW(
                -scale(14, self.dpi),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            )
        };
        if font.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        let previous = std::mem::replace(&mut self.font, font);
        unsafe extern "system" fn apply(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
            send(hwnd, WM_SETFONT, param.0 as usize);
            windows::core::BOOL(1)
        }
        let _ = unsafe { EnumChildWindows(Some(self.hwnd), Some(apply), LPARAM(font.0 as isize)) };
        if !previous.is_invalid() {
            let _ = unsafe { DeleteObject(previous.into()) };
        }
        Ok(())
    }
    fn add_string(&self, hwnd: HWND, value: &str) {
        let value = wide(value);
        unsafe {
            SendMessageW(
                hwnd,
                if hwnd == self.sidebar {
                    LB_ADDSTRING
                } else {
                    CB_ADDSTRING
                },
                None,
                Some(LPARAM(value.as_ptr() as isize)),
            );
        }
    }
    fn fill_sidebar(&self) {
        let _redraw = RedrawGuard::new(self.sidebar);
        send(self.sidebar, LB_RESETCONTENT, 0);
        for row in sidebar_rows(&self.pages) {
            match row {
                0 => self.add_string(self.sidebar, "通用"),
                index => {
                    let page = &self.pages[index - 1];
                    self.add_string(
                        self.sidebar,
                        &format!(
                            "{}{}",
                            page.title,
                            if page.error.is_some() {
                                " · 不可用"
                            } else if page.id == self.draft.selected() {
                                " · 使用中"
                            } else {
                                ""
                            }
                        ),
                    );
                }
            }
        }
        self.select_sidebar_page();
        send(self.sidebar, LB_SETITEMHEIGHT, scale(30, self.dpi) as usize);
    }
    fn select_sidebar_page(&self) {
        if let Some(index) = sidebar_rows(&self.pages)
            .iter()
            .position(|page| *page == self.page)
        {
            send(self.sidebar, LB_SETCURSEL, index);
        }
    }
    fn row(
        &mut self,
        title: &str,
        id: usize,
        class: PCWSTR,
        value: &str,
        style: WINDOW_STYLE,
        index: Option<usize>,
    ) -> windows::core::Result<HWND> {
        let caption = index.map(|i| {
            let field = &self.pages[self.page - 1].schema.as_ref().unwrap().fields[i];
            format!(
                "{}  ⓘ",
                field.key.strip_prefix("style.").unwrap_or(&field.key)
            )
        });
        let label = self.control(
            self.pane,
            w!("STATIC"),
            caption.as_deref().unwrap_or(title),
            0,
            WINDOW_STYLE(SS_CENTERIMAGE.0 | SS_ENDELLIPSIS.0 | SS_NOPREFIX.0 | SS_NOTIFY.0),
        )?;
        let editor = self.control(self.pane, class, value, id, WS_TABSTOP | style)?;
        let mut tip = wide(title);
        let tool = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS,
            hwnd: self.pane,
            uId: label.0 as usize,
            lpszText: windows::core::PWSTR(tip.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            SendMessageW(
                self.tooltip,
                TTM_ADDTOOLW,
                None,
                Some(LPARAM(&tool as *const TTTOOLINFOW as isize)),
            );
        }
        self.rows.push(Row {
            label,
            editor,
            slider: HWND::default(),
            index,
            y: self.content,
            height: ROW_HEIGHT,
            note: None,
            _tip: tip,
        });
        self.content += ROW_HEIGHT;
        Ok(editor)
    }
    fn note(&mut self, title: &str) -> windows::core::Result<()> {
        let label = self.control(
            self.pane,
            w!("STATIC"),
            title,
            0,
            WINDOW_STYLE(SS_EDITCONTROL.0 | SS_NOPREFIX.0),
        )?;
        self.rows.push(Row {
            label,
            editor: HWND::default(),
            slider: HWND::default(),
            index: None,
            y: self.content,
            height: 76,
            note: Some(title.to_owned()),
            _tip: Vec::new(),
        });
        self.content += 76;
        Ok(())
    }
    fn build_form(&mut self) -> windows::core::Result<()> {
        let _redraw = RedrawGuard::new(self.pane);
        self.build_form_inner()
    }
    fn build_form_inner(&mut self) -> windows::core::Result<()> {
        if !self.tooltip.is_invalid() {
            let _ = unsafe { DestroyWindow(self.tooltip) };
            self.tooltip = HWND::default();
        }
        for row in self.rows.drain(..) {
            if !row.slider.is_invalid() {
                let _ = unsafe { DestroyWindow(row.slider) };
            }
            let _ = unsafe { DestroyWindow(row.label) };
            if !row.editor.is_invalid() {
                let _ = unsafe { DestroyWindow(row.editor) };
            }
        }
        self.content = 8;
        self.errors.clear();
        self.tooltip = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOPARENTNOTIFY,
                TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                0,
                0,
                0,
                0,
                Some(self.pane),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )
        }?;
        unsafe {
            SendMessageW(
                self.tooltip,
                TTM_SETMAXTIPWIDTH,
                None,
                Some(LPARAM(scale(560, self.dpi) as isize)),
            );
        }
        if self.page == 0 {
            set_text(self.heading, "通用");
            let combo = self.row(
                "默认 UI 后端",
                BACKEND,
                w!("COMBOBOX"),
                "",
                WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
                None,
            )?;
            self.choices.clear();
            let selected = self.draft.selected();
            for page in &self.pages {
                if page.error.is_none() {
                    self.add_string(combo, &page.title);
                    self.choices.push(page.id.clone());
                }
            }
            if !self.choices.contains(&selected) {
                self.add_string(combo, &format!("{selected} · 不可用"));
                self.choices.push(selected.clone());
            }
            send(
                combo,
                CB_SETCURSEL,
                self.choices
                    .iter()
                    .position(|v| *v == selected)
                    .unwrap_or(0),
            );
            self.note("左侧分页仅切换编辑和预览；选择默认后端并保存后才会生效。")?;
            self.note(&format!("配置文件：{}", self.draft.path.display()))?;
            self.note("保存后由 host 文件监视触发重载；未启用监视或字段要求重启时，请从托盘重启 UI。候选位置、语言和引擎设置仍由主程序管理。")?;
        } else {
            let page = &self.pages[self.page - 1];
            set_text(self.heading, &page.title);
            if let Some(error) = page.error.clone() {
                self.note(&error)?;
            } else if let Some(schema) = page.schema.clone() {
                for (index, field) in schema.fields.iter().enumerate() {
                    let value = self.pages[self.page - 1].values[index].clone();
                    let title = format!(
                        "{} — {}{}",
                        field.key.strip_prefix("style.").unwrap_or(&field.key),
                        field.title,
                        if field.reload == SettingsReload::RestartUi {
                            "（需重启 UI）"
                        } else {
                            ""
                        }
                    );
                    match value {
                        EditorValue::Boolean(v) => {
                            let h = self.row(
                                &title,
                                FIELD + index,
                                w!("BUTTON"),
                                "启用",
                                WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
                                Some(index),
                            )?;
                            send(h, BM_SETCHECK, if v { BST_CHECKED.0 as usize } else { 0 });
                        }
                        EditorValue::Number(v) => {
                            self.row(
                                &format!("{title} {}", number_hint(&field.kind)),
                                FIELD + index,
                                w!("EDIT"),
                                &v.to_string(),
                                WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                                Some(index),
                            )?;
                            if let Some(range) = SliderRange::new(&field.kind) {
                                let slider = self.control(
                                    self.pane,
                                    TRACKBAR_CLASS,
                                    &field.key,
                                    SLIDER + index,
                                    WS_TABSTOP | WINDOW_STYLE(TBS_NOTICKS),
                                )?;
                                unsafe {
                                    SendMessageW(
                                        slider,
                                        TBM_SETRANGEMAX,
                                        Some(WPARAM(0)),
                                        Some(LPARAM(range.ticks as isize)),
                                    );
                                }
                                set_slider(slider, range.position(v));
                                self.rows.last_mut().unwrap().slider = slider;
                            }
                        }
                        EditorValue::Text(v) => {
                            self.row(
                                &title,
                                FIELD + index,
                                w!("EDIT"),
                                &v,
                                WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                                Some(index),
                            )?;
                        }
                        EditorValue::Enum {
                            index: selected,
                            values,
                        } => {
                            let h = self.row(
                                &title,
                                FIELD + index,
                                w!("COMBOBOX"),
                                "",
                                WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
                                Some(index),
                            )?;
                            for v in values {
                                self.add_string(h, if v.is_empty() { "默认 / 继承" } else { &v });
                            }
                            send(h, CB_SETCURSEL, selected);
                        }
                    }
                }
                self.row(
                    "后端选择（保存后生效）",
                    SELECT,
                    w!("BUTTON"),
                    "选择此后端",
                    WINDOW_STYLE(0),
                    None,
                )?;
                self.row(
                    "仅恢复本页公开字段，保留高级配置及注释",
                    RESET,
                    w!("BUTTON"),
                    "恢复本页默认值",
                    WINDOW_STYLE(0),
                    None,
                )?;
            } else {
                self.note("此后端未提供设置描述。")?;
            }
        }
        self.last_request.clear();
        self.layout();
        Ok(())
    }
    fn layout(&mut self) {
        let r = client(self.hwnd);
        let width = logical(r.right, self.dpi);
        let height = logical(r.bottom, self.dpi);
        let left = 208;
        let preview_height = if self.preview_open {
            self.preview_height.min((height - 300).max(0))
        } else {
            0
        };
        let footer = height - 54;
        let bar = footer - preview_height - if preview_height > 0 { 68 } else { 38 };
        // Both columns use a GroupBox frame. The ListBox stays inset inside
        // its frame, matching the form viewport on the right.
        let content_bottom = (bar - 10).max(58);
        place(
            self.sidebar_group,
            16,
            14,
            176,
            (content_bottom - 14).max(76),
            self.dpi,
        );
        place(
            self.heading,
            left,
            14,
            width - left - 16,
            (content_bottom - 14).max(76),
            self.dpi,
        );
        // Keep the list entirely inside the frame, including an 8-DIP bottom
        // gutter so its background/scrollbar never paints over the bottom stroke.
        // NOINTEGRALHEIGHT prevents rounding the requested bottom to whole rows.
        place(
            self.sidebar,
            28,
            30,
            152,
            (content_bottom - 38).max(50),
            self.dpi,
        );
        place(
            self.pane,
            left + 12,
            40,
            width - left - 40,
            (bar - 62).max(40),
            self.dpi,
        );
        place(self.collapse, 16, bar, 110, 28, self.dpi);
        place(self.enable, 140, bar, 150, 28, self.dpi);
        place(self.height, 306, bar, 160, 220, self.dpi);
        place(self.preview_status, 16, bar + 34, width - 32, 24, self.dpi);
        let _ = unsafe {
            ShowWindow(
                self.preview_status,
                if preview_height > 0 { SW_SHOW } else { SW_HIDE },
            )
        };
        self.preview_rect = RECT {
            left: scale(16, self.dpi),
            top: scale(bar + 62, self.dpi),
            right: scale(width - 16, self.dpi),
            bottom: scale(bar + 62 + preview_height, self.dpi),
        };
        place(self.save, 16, footer + 10, 84, 30, self.dpi);
        place(self.reload, 112, footer + 10, 100, 30, self.dpi);
        place(self.status, 226, footer + 10, width - 242, 30, self.dpi);
        self.layout_rows();
        // Child controls can leave their former rectangles invalid after a
        // resize, restore or preview collapse. Repaint the complete window
        // after all positions and visibility states have settled.
        unsafe {
            let _ = RedrawWindow(
                Some(self.hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
            );
        }
    }
    fn layout_rows(&mut self) {
        let _redraw = RedrawGuard::new(self.pane);
        // Reflow descriptions using the same font, width and word-breaking
        // rules as the multiline Static control. Repeat once if the scrollbar
        // changes the available client width.
        for _ in 0..2 {
            let r = client(self.pane);
            self.reflow_notes(logical(r.right, self.dpi));
            let height = logical(r.bottom, self.dpi).max(1);
            self.scroll = self.scroll.clamp(0, (self.content - height).max(0));
            let info = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
                nMin: 0,
                nMax: self.content - 1,
                nPage: height as u32,
                nPos: self.scroll,
                ..Default::default()
            };
            unsafe {
                SetScrollInfo(self.pane, SB_VERT, &info, true);
                // SetScrollInfo redraws the bar in most cases, but after a
                // composited child move the old right edge can remain in the
                // invalid region. Explicitly invalidate the non-client frame and
                // the track area after the final position is known.
                let _ = RedrawWindow(
                    Some(self.pane),
                    None,
                    None,
                    RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN,
                );
            }
            if client(self.pane).right == r.right {
                break;
            }
        }
        // Showing/hiding the non-client scrollbar changes the drawable width.
        // Use the new client rect, not the width from before SetScrollInfo.
        let width = logical(client(self.pane).right, self.dpi);
        for row in &self.rows {
            let (label_width, editor_x, editor_width) = row_columns(width);
            place(
                row.label,
                8,
                row.y - self.scroll,
                if row.editor.is_invalid() {
                    width - 24
                } else {
                    label_width
                },
                if row.editor.is_invalid() {
                    row.height - 8
                } else {
                    28
                },
                self.dpi,
            );
            if !row.editor.is_invalid() {
                let id = unsafe { GetDlgCtrlID(row.editor) } as usize;
                let dropdown = id == BACKEND
                    || row.index.is_some_and(|i| {
                        matches!(
                            self.pages[self.page - 1].values[i],
                            EditorValue::Enum { .. }
                        )
                    });
                place(
                    row.editor,
                    if row.slider.is_invalid() {
                        editor_x
                    } else {
                        editor_x + editor_width - numeric_width(editor_width)
                    },
                    row.y - self.scroll,
                    if row.slider.is_invalid() {
                        editor_width
                    } else {
                        numeric_width(editor_width)
                    },
                    if dropdown { 250 } else { 28 },
                    self.dpi,
                );
                if !row.slider.is_invalid() {
                    place(
                        row.slider,
                        editor_x,
                        row.y - self.scroll,
                        editor_width - numeric_width(editor_width) - 8,
                        28,
                        self.dpi,
                    );
                }
            }
        }
    }
    fn reflow_notes(&mut self, width: i32) {
        let mut y = 8;
        for row in &mut self.rows {
            if let Some(text) = &row.note {
                let dc = unsafe { GetDC(Some(row.label)) };
                let font = HGDIOBJ(send(row.label, WM_GETFONT, 0) as *mut _);
                let previous = unsafe { SelectObject(dc, font) };
                let mut text = wide(text);
                text.pop();
                let mut bounds = RECT {
                    right: scale((width - 24).max(1), self.dpi),
                    ..Default::default()
                };
                unsafe {
                    DrawTextW(
                        dc,
                        &mut text,
                        &mut bounds,
                        DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
                    );
                }
                row.height = logical(bounds.bottom, self.dpi) + 9;
                unsafe {
                    SelectObject(dc, previous);
                    ReleaseDC(Some(row.label), dc);
                }
            }
            row.y = y;
            y += row.height;
        }
        self.content = y;
    }
    fn status(&self, message: &str) {
        set_text(self.status, message);
    }
    fn confirm_discard(&self) -> bool {
        (!self.draft.dirty() && self.errors.is_empty())
            || unsafe {
                MessageBoxW(
                    Some(self.hwnd),
                    w!("放弃未保存的更改？"),
                    w!("rime.toy 设置"),
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                )
            } == IDYES
    }
    fn changed(&mut self) {
        self.changed_at = Instant::now();
        self.last_request.clear();
        set_text(
            self.hwnd,
            if self.draft.dirty() || !self.errors.is_empty() {
                "rime.toy · UI 设置 *"
            } else {
                "rime.toy · UI 设置"
            },
        );
    }
    fn edit(&mut self, index: usize) {
        if self.page == 0 {
            return;
        }
        let page = &self.pages[self.page - 1];
        let Some(schema) = &page.schema else {
            return;
        };
        let Some(field) = schema.fields.get(index) else {
            return;
        };
        let Some(row) = self.rows.iter().find(|r| r.index == Some(index)) else {
            return;
        };
        let hwnd = row.editor;
        let result = match &page.values[index] {
            EditorValue::Boolean(_) => Ok(EditorValue::Boolean(checked(hwnd))),
            EditorValue::Text(_) => Ok(EditorValue::Text(text(hwnd))),
            EditorValue::Number(_) => {
                parse_number(&text(hwnd), &field.kind).map(EditorValue::Number)
            }
            EditorValue::Enum { values, .. } => {
                let i = send(hwnd, CB_GETCURSEL, 0);
                if i < 0 {
                    return;
                }
                Ok(EditorValue::Enum {
                    index: i as usize,
                    values: values.clone(),
                })
            }
        };
        let value = match result {
            Ok(v) => v,
            Err(e) => {
                self.errors.insert(index, e.clone());
                self.status(&format!("{}：{e}", field.key));
                self.changed();
                return;
            }
        };
        if let EditorValue::Number(v) = &value {
            if let Some(range) = SliderRange::new(&field.kind) {
                set_slider(row.slider, range.position(*v));
            }
        }
        let corrected = self.errors.remove(&index).is_some();
        if page.values[index] == value {
            if corrected {
                self.status("输入已修正。");
                self.changed();
            }
            return;
        }
        match self.draft.set(&page.id, &field.key, &value) {
            Ok(()) => {
                self.pages[self.page - 1].values[index] = value;
                self.status("修改已加入草稿，尚未保存。");
                self.changed();
                self.sync_inherited(index);
            }
            Err(e) => {
                self.errors.insert(index, e.to_string());
                self.status(&e.to_string());
                self.changed();
            }
        }
    }
    fn sync_inherited(&mut self, edited: usize) {
        let page = &mut self.pages[self.page - 1];
        let Some(schema) = &page.schema else {
            return;
        };
        // Resolve inheritance once per gesture, rather than parsing the whole
        // draft again for every field while a slider is being dragged.
        let Ok(values) = self.draft.fields(&page.id, &schema.fields) else {
            return;
        };
        for (i, (field, value)) in schema.fields.iter().zip(values).enumerate() {
            if i == edited || self.errors.contains_key(&i) {
                continue;
            }
            if page.values[i] == value {
                continue;
            }
            if let Some(row) = self.rows.iter().find(|r| r.index == Some(i)) {
                match &value {
                    EditorValue::Boolean(v) => {
                        send(row.editor, BM_SETCHECK, usize::from(*v));
                    }
                    EditorValue::Number(v) => {
                        set_text(row.editor, &v.to_string());
                        if let Some(range) = SliderRange::new(&field.kind) {
                            set_slider(row.slider, range.position(*v));
                        }
                    }
                    EditorValue::Text(v) => set_text(row.editor, v),
                    EditorValue::Enum { index, .. } => {
                        send(row.editor, CB_SETCURSEL, *index);
                    }
                }
            }
            page.values[i] = value;
        }
    }
    fn command(&mut self, id: usize, notification: u32) -> Result<(), Box<dyn std::error::Error>> {
        if self.loading.is_some() {
            return Ok(());
        }
        match id {
            SIDEBAR if notification == LBN_SELCHANGE => {
                let selected = send(self.sidebar, LB_GETCURSEL, 0);
                let page = usize::try_from(selected)
                    .ok()
                    .and_then(|index| sidebar_rows(&self.pages).get(index).copied());
                if !self.errors.is_empty() {
                    self.status("请先修正当前页无效的输入。");
                } else if let Some(page) = page.filter(|page| *page != self.page) {
                    self.page = page;
                    self.scroll = 0;
                    self.build_form()?;
                }
                self.select_sidebar_page();
            }
            SAVE if notification == BN_CLICKED => {
                if !self.errors.is_empty() {
                    self.status("请先修正无效输入，再保存。");
                } else {
                    match self.draft.save() {
                        Ok(()) => {
                            self.status("已保存；等待 host 重载，必要时从托盘重启 UI。");
                            self.changed();
                            self.fill_sidebar();
                        }
                        Err(e) => self.status(&format!("保存失败：{e}")),
                    }
                }
            }
            RELOAD if notification == BN_CLICKED && self.confirm_discard() => {
                self.loading = Some(Loader::start(self.draft.path.clone())?);
                self.enable_editing(false);
                self.status("正在重新载入配置和后端分页…");
            }
            COLLAPSE if notification == BN_CLICKED => {
                self.preview_open = !self.preview_open;
                if !self.preview_open {
                    // Remove the old preview HWND before expanding the form over
                    // its footprint, not on the next 100 ms preview tick.
                    self.preview.suspend();
                }
                set_text(
                    self.collapse,
                    if self.preview_open {
                        "收起预览"
                    } else {
                        "展开预览"
                    },
                );
                self.layout();
                self.last_request.clear();
            }
            ENABLE if notification == BN_CLICKED => {
                if !checked(self.enable) {
                    self.preview.suspend();
                }
                self.last_request.clear();
            }
            HEIGHT if notification == CBN_SELCHANGE => {
                let i = send(self.height, CB_GETCURSEL, 0);
                if i >= 0 {
                    self.preview_height = 80 + i as i32 * 40;
                    self.layout();
                    self.last_request.clear();
                }
            }
            BACKEND if notification == CBN_SELCHANGE => {
                let hwnd = self.rows[0].editor;
                let i = send(hwnd, CB_GETCURSEL, 0);
                if let Some(id) = self.choices.get(i as usize) {
                    if self.draft.selected() != *id {
                        self.draft.select(id);
                        self.changed();
                        self.fill_sidebar();
                    }
                }
            }
            SELECT if notification == BN_CLICKED && self.page > 0 => {
                self.draft.select(&self.pages[self.page - 1].id);
                self.changed();
                self.fill_sidebar();
                self.status("后端选择已加入草稿。");
            }
            RESET if notification == BN_CLICKED && self.page > 0 => {
                let page = &self.pages[self.page - 1];
                if let Some(schema) = &page.schema {
                    for field in &schema.fields {
                        self.draft
                            .set(&page.id, &field.key, &EditorValue::default_for(field))?;
                    }
                }
                self.pages = model::pages(&self.draft)?;
                self.build_form()?;
                self.changed();
                self.status("本页默认值已加入草稿。");
            }
            id if id >= FIELD && [BN_CLICKED, EN_CHANGE, CBN_SELCHANGE].contains(&notification) => {
                self.edit(id - FIELD)
            }
            _ => {}
        }
        Ok(())
    }
    fn slide(&mut self, source: HWND) {
        if self.loading.is_some() {
            return;
        }
        let Some(row) = self
            .rows
            .iter()
            .find(|row| row.slider == source && !source.is_invalid())
        else {
            return;
        };
        let Some(index) = row.index else { return };
        let field = &self.pages[self.page - 1].schema.as_ref().unwrap().fields[index];
        let Some(range) = SliderRange::new(&field.kind) else {
            return;
        };
        let value = range.value(send(source, TBM_GETPOS, 0) as i32);
        set_text(row.editor, &value.to_string());
        // Use the same validation, draft, inheritance and preview debounce as typing.
        self.edit(index);
    }
    fn tick(&mut self) {
        if let Some(loader) = &self.loading {
            if let Some(result) = loader.poll() {
                self.loading = None;
                self.enable_editing(true);
                match result {
                    Ok(Loaded { draft, pages }) => {
                        self.draft = draft;
                        self.pages = pages;
                        self.page = 0;
                        self.scroll = 0;
                        self.fill_sidebar();
                        match self.build_form() {
                            Ok(()) => self.status("已重新载入。"),
                            Err(e) => self.status(&format!("刷新表单失败：{e}")),
                        }
                        self.changed();
                    }
                    Err(e) => self.status(&format!("载入失败，保留原草稿：{e}")),
                }
            }
            // Do not parse the old draft or start a preview while loading.
            return;
        }
        let page = self.page.checked_sub(1).and_then(|i| self.pages.get(i));
        let enabled = self.preview_open
            && checked(self.enable)
            && self.preview_rect.bottom > self.preview_rect.top
            && self.errors.is_empty()
            && page.is_some_and(|p| p.error.is_none() && p.schema.is_some());
        // Timer ticks also advance async WebView initialization. They must not
        // deserialize the entire TOML again when only polling an idle preview.
        let inputs = format!(
            "{}:{enabled}:{}:{:?}",
            self.page, self.dpi, self.preview_rect
        );
        if (self.last_request.is_empty() || self.last_inputs != inputs)
            && (!enabled || self.changed_at.elapsed() >= Duration::from_millis(200))
            && let Ok(mut config) = self.draft.config()
        {
            if let Some(page) = page {
                config.backend = page.id.clone();
            }
            // Include DPI in the backend key: recreate cached text/layout resources
            // on a monitor change even if the viewport's logical size is unchanged.
            let key = format!(
                "{:?}:{:?}:{}",
                config.backend,
                config.backends.get(&config.backend),
                self.dpi
            );
            let signature = format!("{key}:{enabled}:{:?}", self.preview_rect);
            if signature != self.last_request {
                self.preview.send(Request {
                    config,
                    path: self.draft.path.clone(),
                    key,
                    owner: self.hwnd.0 as isize,
                    offset: (self.preview_rect.left, self.preview_rect.top),
                    size: (
                        (self.preview_rect.right - self.preview_rect.left).max(1),
                        (self.preview_rect.bottom - self.preview_rect.top).max(1),
                    ),
                    enabled,
                    dark_mode: false,
                    background: unsafe { GetSysColor(COLOR_WINDOW) },
                });
                self.last_request = signature;
            }
            self.last_inputs = inputs;
        }
        self.preview.refresh();
        while let Ok(result) = self.preview.results.try_recv() {
            set_text(
                self.preview_status,
                &match result {
                    Ok(()) => "已更新真实后端预览".into(),
                    Err(e) => format!("预览失败：{e}"),
                },
            );
        }
        if self.preview.is_loading() {
            set_text(self.preview_status, "正在加载后端预览…");
        }
    }
    fn enable_editing(&self, enabled: bool) {
        for hwnd in [
            self.sidebar,
            self.pane,
            self.save,
            self.reload,
            self.collapse,
            self.enable,
            self.height,
        ] {
            let _ =
                unsafe { windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(hwnd, enabled) };
        }
    }
    fn scroll(&mut self, code: u32, delta: i32) {
        let height = logical(client(self.pane).bottom, self.dpi);
        match code {
            0 => self.scroll -= 32,
            1 => self.scroll += 32,
            2 => self.scroll -= height,
            3 => self.scroll += height,
            4 | 5 => {
                let mut info = SCROLLINFO {
                    cbSize: size_of::<SCROLLINFO>() as u32,
                    fMask: SIF_TRACKPOS,
                    ..Default::default()
                };
                if unsafe { GetScrollInfo(self.pane, SB_VERT, &mut info) }.is_ok() {
                    self.scroll = info.nTrackPos;
                }
            }
            6 => self.scroll = 0,
            7 => self.scroll = self.content,
            100 => self.scroll -= delta,
            _ => return,
        }
        self.layout_rows();
    }
    fn reveal_focus(&mut self) {
        let focused = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
        if let Some(row) = self
            .rows
            .iter()
            .find(|row| row.editor == focused || row.slider == focused)
        {
            let height = logical(client(self.pane).bottom, self.dpi);
            if row.y < self.scroll {
                self.scroll = row.y;
                self.layout_rows();
            } else if row.y + row.height > self.scroll + height {
                self.scroll = row.y + row.height - height;
                self.layout_rows();
            }
        }
    }
}
impl Drop for Settings {
    fn drop(&mut self) {
        if !self.font.is_invalid() {
            let _ = unsafe { DeleteObject(self.font.into()) };
        }
    }
}

/// Shared columns for all field types, in logical pixels. Leave extra width for
/// font lists and paths; long labels retain their full text in a native tooltip.
fn row_columns(width: i32) -> (i32, i32, i32) {
    let available = (width - 24).max(24);
    let label = (available * 36 / 100).min(320);
    (label, 8 + label + 12, available - label - 12)
}

fn numeric_width(editor_width: i32) -> i32 {
    80.min(editor_width / 2)
}

fn set_slider(hwnd: HWND, position: i32) {
    if !hwnd.is_invalid() && send(hwnd, TBM_GETPOS, 0) != position as isize {
        unsafe {
            SendMessageW(
                hwnd,
                TBM_SETPOS,
                Some(WPARAM(1)),
                Some(LPARAM(position as isize)),
            );
        }
    }
}

/// Trackbars use bounded integer positions; map to the schema's range/step.
/// The adjacent edit preserves precise values even for very large ranges.
struct SliderRange {
    min: f64,
    max: f64,
    step: f64,
    ticks: i32,
    precision: usize,
}
impl SliderRange {
    fn new(kind: &SettingsFieldKind) -> Option<Self> {
        let SettingsFieldKind::Number { min, max, step, .. } = kind else {
            return None;
        };
        let numbers = [min.to_string(), max.to_string(), step.to_string()];
        let precision = numbers
            .iter()
            .filter_map(|s| s.split_once('.').map(|(_, fraction)| fraction.len()))
            .max()
            .unwrap_or(0);
        let min: f64 = numbers[0].parse().ok()?;
        let max: f64 = numbers[1].parse().ok()?;
        let step: f64 = numbers[2].parse().ok()?;
        if !min.is_finite() || !max.is_finite() || !step.is_finite() || max < min || step <= 0.0 {
            return None;
        }
        Some(Self {
            min,
            max,
            step,
            precision,
            ticks: ((max - min) / step).ceil().clamp(1.0, 10000.0) as i32,
        })
    }
    fn position(&self, value: f64) -> i32 {
        if self.max == self.min {
            return 0;
        }
        (((value - self.min) / (self.max - self.min)).clamp(0.0, 1.0) * self.ticks as f64).round()
            as i32
    }
    fn value(&self, position: i32) -> f64 {
        let position = position.clamp(0, self.ticks);
        if position == self.ticks {
            return self.max;
        }
        let steps =
            ((self.max - self.min) * position as f64 / self.ticks as f64 / self.step).round();
        let value = (self.min + steps * self.step).clamp(self.min, self.max);
        // Do not show binary floating-point tails while dragging decimal steps.
        format!("{:.*}", self.precision, value)
            .parse()
            .unwrap_or(value)
    }
}

fn number_hint(kind: &SettingsFieldKind) -> String {
    if let SettingsFieldKind::Number { min, max, step, .. } = kind {
        format!("[{min} … {max}，步长 {step}]")
    } else {
        String::new()
    }
}
fn parse_number(input: &str, kind: &SettingsFieldKind) -> Result<f64, String> {
    let value: f64 = input
        .trim()
        .parse()
        .map_err(|_| "请输入有效数字".to_string())?;
    if let SettingsFieldKind::Number { min, max, .. } = kind {
        if !value.is_finite() || value < *min as f64 || value > *max as f64 {
            return Err(format!("请输入 {min} 到 {max} 之间的有限数字"));
        }
    }
    Ok(value)
}

// A native GroupBox draws its frame/caption, not its whole interior. The main
// HWND has WS_CLIPCHILDREN, so it cannot erase that interior either. Give the
// frames their own background erase; otherwise moved controls/loading text stay
// visible in the gutters even after a whole-window invalidation.
unsafe extern "system" fn group_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_ERASEBKGND {
            FillRect(
                HDC(wp.0 as *mut _),
                &client(hwnd),
                GetSysColorBrush(COLOR_WINDOW),
            );
            return LRESULT(1);
        }
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(group_proc), id);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if matches!(msg, WM_NCCREATE | WM_NCCALCSIZE | WM_CREATE) {
        super::trace_event(&format!("window message 0x{msg:04x} entered"));
    }
    match msg {
        WM_COMMAND => {
            queue(Event::Command(
                wp.0 & 0xffff,
                ((wp.0 >> 16) & 0xffff) as u32,
                HWND(lp.0 as *mut _),
            ));
            return LRESULT(0);
        }
        WM_CLOSE => {
            queue(Event::Close);
            return LRESULT(0);
        }
        WM_SIZE if unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd => queue(Event::Resize),
        WM_GETMINMAXINFO if lp.0 != 0 => {
            let start = Instant::now();
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if unsafe {
                GetMonitorInfoW(
                    MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                    &mut monitor,
                )
            }
            .as_bool()
            {
                let dpi = monitor_dpi(hwnd);
                let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize.x =
                    scale(640, dpi).min(monitor.rcWork.right - monitor.rcWork.left);
                info.ptMinTrackSize.y =
                    scale(480, dpi).min(monitor.rcWork.bottom - monitor.rcWork.top);
            }
            super::trace_since(start, "WM_GETMINMAXINFO");
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            if lp.0 != 0 {
                queue(Event::Dpi((wp.0 & 0xffff) as u32, unsafe {
                    *(lp.0 as *const RECT)
                }));
            }
            return LRESULT(0);
        }
        WM_VSCROLL => {
            queue(Event::Scroll(hwnd, (wp.0 & 0xffff) as u32, 0));
            return LRESULT(0);
        }
        WM_HSCROLL if lp.0 != 0 => {
            queue(Event::Slide(HWND(lp.0 as *mut _)));
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            queue(Event::Scroll(
                hwnd,
                100,
                ((wp.0 >> 16) as u16 as i16 as i32) * 96 / 120,
            ));
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let code = match wp.0 as u16 {
                0x21 => Some(2),
                0x22 => Some(3),
                0x24 => Some(6),
                0x23 => Some(7),
                _ => None,
            };
            if let Some(code) = code {
                queue(Event::Scroll(hwnd, code, 0));
                return LRESULT(0);
            }
        }
        WM_TIMER => {
            queue(Event::Tick);
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let start = Instant::now();
            let mut ps = PAINTSTRUCT::default();
            let dc = unsafe { BeginPaint(hwnd, &mut ps) };
            unsafe {
                FillRect(dc, &ps.rcPaint, GetSysColorBrush(COLOR_WINDOW));
            }
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            super::trace_since(start, "WM_PAINT");
            return LRESULT(0);
        }
        WM_CTLCOLORSTATIC => {
            unsafe {
                SetBkMode(HDC(wp.0 as *mut _), TRANSPARENT);
                SetTextColor(HDC(wp.0 as *mut _), COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
            }
            return LRESULT(unsafe { GetSysColorBrush(COLOR_WINDOW) }.0 as isize);
        }
        _ => {}
    }
    let start = Instant::now();
    let result = unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    if start.elapsed() >= Duration::from_millis(5) {
        super::trace_since(start, &format!("DefWindowProc 0x{msg:04x}"));
    }
    result
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    super::trace_process_entry();
    super::trace_event("run entered");
    let mut args = std::env::args_os().skip(1);
    let path = match args.next() {
        Some(arg) if arg == "--config" => {
            PathBuf::from(args.next().ok_or("--config 需要配置文件路径")?)
        }
        Some(_) => return Err("用法：rime.toy.settings.exe [--config <路径>]".into()),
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
    super::trace_since(start, "DPI initialized");
    unsafe {
        windows::Win32::UI::Controls::InitCommonControlsEx(
            &windows::Win32::UI::Controls::INITCOMMONCONTROLSEX {
                dwSize: size_of::<windows::Win32::UI::Controls::INITCOMMONCONTROLSEX>() as u32,
                dwICC: windows::Win32::UI::Controls::ICC_STANDARD_CLASSES
                    | windows::Win32::UI::Controls::ICC_BAR_CLASSES,
            },
        )
    }
    .ok()?;
    let instance = unsafe { GetModuleHandleW(None) }?;
    for class in [WINDOW_CLASS, PANE_CLASS] {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            hIcon: unsafe { LoadIconW(Some(instance.into()), PCWSTR(101usize as *const u16)) }
                .unwrap_or_default(),
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }?,
            hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
            lpszClassName: class,
            ..Default::default()
        };
        if unsafe { RegisterClassExW(&wc) } == 0
            && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS
        {
            return Err(windows::core::Error::from_thread().into());
        }
    }
    let environment = crate::ui::environment::query(None)?;
    super::trace_since(start, "window environment ready");
    let work = environment.work_area;
    let dpi = (environment.scale * 96.0).round() as u32;
    let bounds = settings_bounds(
        dpi,
        RECT {
            left: work.x as i32,
            top: work.y as i32,
            right: (work.x + work.width) as i32,
            bottom: (work.y + work.height) as i32,
        },
        None,
    );
    let width = bounds.right - bounds.left;
    let height = bounds.bottom - bounds.top;
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_CONTROLPARENT,
            WINDOW_CLASS,
            w!("rime.toy · UI 设置"),
            // Keep the settings layout stable. The requested outer size is
            // reduced below when the monitor work area cannot fit it.
            (WS_OVERLAPPEDWINDOW & !(WS_THICKFRAME | WS_MAXIMIZEBOX)) | WS_CLIPCHILDREN,
            bounds.left,
            bounds.top,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }?;
    super::trace_since(start, "main HWND created");
    // Show the top-level window before configuration/plugin discovery. Startup
    // failures and slow disk access must not leave an invisible process.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        super::trace_since(start, "ShowWindow returned");
        let _ = UpdateWindow(hwnd);
    }
    super::trace_since(start, "main window shown");
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let loading_label = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("正在加载配置和后端分页…"),
                WS_CHILD | WS_VISIBLE,
                scale(24, dpi),
                scale(24, dpi),
                (width - scale(48, dpi)).max(1),
                scale(40, dpi),
                Some(hwnd),
                None,
                Some(instance.into()),
                None,
            )
        }?;
        if unsafe { SetTimer(Some(hwnd), 1, 100, None) } == 0 {
            return Err(windows::core::Error::from_thread().into());
        }
        let mut loader = Some(Loader::start(path)?);
        let mut state: Option<Settings> = None;
        let mut message = MSG::default();
        let mut closing = false;
        while !closing {
            let result = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
            if result == -1 {
                return Err(windows::core::Error::from_thread().into());
            }
            if result == 0 {
                break;
            }
            if !unsafe { IsDialogMessageW(hwnd, &message) }.as_bool() {
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            let events = EVENTS.with_borrow_mut(std::mem::take);
            if state.is_none() {
                // Service the real outer message loop even on slow disks. No
                // nested pump and no HWND is ever passed to the loader thread.
                for event in events {
                    match event {
                        Event::Close => closing = true,
                        Event::Dpi(_, rect) => unsafe {
                            SetWindowPos(
                                hwnd,
                                None,
                                rect.left,
                                rect.top,
                                rect.right - rect.left,
                                rect.bottom - rect.top,
                                SWP_NOACTIVATE | SWP_NOZORDER,
                            )?;
                        },
                        _ => {}
                    }
                }
                if closing {
                    break;
                }
                if let Some(result) = loader.as_ref().and_then(Loader::poll) {
                    loader = None;
                    match result {
                        Ok(data) => {
                            unsafe { DestroyWindow(loading_label)? };
                            // Clear the loading label before GroupBox HWNDs start
                            // clipping their interiors out of the parent's DC.
                            let _ = unsafe {
                                RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW)
                            };
                            let mut ready = Settings::loaded(data, hwnd)?;
                            ready.layout();
                            // Population notifications are not user edits.
                            EVENTS.with_borrow_mut(Vec::clear);
                            state = Some(ready);
                            super::trace_since(start, "settings loaded");
                            super::flush_trace();
                        }
                        Err(e) => {
                            set_text(loading_label, &format!("载入失败：{e}；请关闭窗口后重试。"));
                        }
                    }
                }
                continue;
            }
            let state = state.as_mut().unwrap();
            for event in events {
                match event {
                    Event::Command(id, code, source) => {
                        // Discard notifications from controls destroyed by a
                        // page switch; IDs alone are reused by the next form.
                        if !source.is_invalid()
                            && (!unsafe { IsWindow(Some(source)) }.as_bool()
                                || unsafe { GetDlgCtrlID(source) } as usize != id)
                        {
                            continue;
                        }
                        if let Err(e) = state.command(id, code) {
                            state.status(&e.to_string());
                        }
                    }
                    Event::Resize => {
                        state.layout();
                    }
                    Event::Dpi(dpi, rect) => {
                        state.dpi = dpi.max(1);
                        state.replace_font()?;
                        let mut monitor = MONITORINFO {
                            cbSize: size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        let rect = if unsafe {
                            GetMonitorInfoW(
                                MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST),
                                &mut monitor,
                            )
                        }
                        .as_bool()
                        {
                            settings_bounds(
                                state.dpi,
                                monitor.rcWork,
                                Some(POINT {
                                    x: rect.left,
                                    y: rect.top,
                                }),
                            )
                        } else {
                            rect
                        };
                        unsafe {
                            SetWindowPos(
                                hwnd,
                                None,
                                rect.left,
                                rect.top,
                                rect.right - rect.left,
                                rect.bottom - rect.top,
                                SWP_NOACTIVATE | SWP_NOZORDER,
                            )
                        }?;
                        send(
                            state.sidebar,
                            LB_SETITEMHEIGHT,
                            scale(30, state.dpi) as usize,
                        );
                        state.last_request.clear();
                        state.layout();
                    }
                    Event::Scroll(source, code, delta) => {
                        if source == state.pane || source == hwnd {
                            state.scroll(code, delta);
                        }
                    }
                    Event::Tick => state.tick(),
                    Event::Slide(source) => state.slide(source),
                    Event::Close => {
                        if state.confirm_discard() {
                            closing = true;
                        }
                    }
                }
            }
            // Ensure Tab/Shift+Tab never leaves the focused editor clipped out.
            if message.message == WM_KEYDOWN && message.wParam.0 == VK_TAB_CODE {
                state.reveal_focus();
            }
        }
        unsafe {
            let _ = KillTimer(Some(hwnd), 1);
        }
        // Destroy HWNDs while their font and preview runtime are still alive.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        Ok(())
    })();
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        let _ = unsafe { DestroyWindow(hwnd) };
    }
    result
}
const VK_TAB_CODE: usize = 9;

#[cfg(test)]
mod tests {
    use super::*;
    fn sidebar_page(id: &str, title: &str) -> Page {
        Page {
            id: id.into(),
            title: title.into(),
            schema: None,
            values: Vec::new(),
            error: None,
        }
    }

    #[test]
    fn sidebar_groups_sort_names_and_keep_original_page_mapping() {
        let pages = [
            sidebar_page("web:z", "Zebra"),
            sidebar_page("win10", "Windows 10"),
            sidebar_page("wasm:b", "alpha"),
            sidebar_page("legacy", "Legacy"),
            sidebar_page("lua:a", "Alpha"),
            sidebar_page("abc", "ABC"),
            sidebar_page("invalid:6", "Broken"),
        ];
        let rows = sidebar_rows(&pages);
        assert_eq!(rows, [0, 6, 4, 2, 5, 3, 7, 1]);
        let mut mapped = rows.clone();
        mapped.sort();
        assert_eq!(mapped, (0..=pages.len()).collect::<Vec<_>>());
        assert_eq!(pages[0].id, "web:z");
    }

    #[test]
    fn sidebar_has_only_page_rows() {
        assert_eq!(sidebar_rows(&[]), [0]);
        for id in ["legacy", "lua:only"] {
            assert_eq!(sidebar_rows(&[sidebar_page(id, "Only")]), [0, 1]);
        }
    }

    #[test]
    fn loader_poll_never_waits_and_reports_worker_exit() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let loader = Loader(receiver);
        assert!(loader.poll().is_none());
        drop(loader);
        // Closing a loading window disconnects immediately, without joining.
        assert!(sender.send(Err("late result".into())).is_err());

        let (sender, receiver) = mpsc::sync_channel(1);
        drop(sender);
        assert!(Loader(receiver).poll().unwrap().is_err());
    }

    #[test]
    fn background_loader_returns_complete_snapshot_without_writing() {
        let file = crate::test_support::SignalFile::new("settings-async-load");
        let source = "# untouched\nbackend='legacy'\n[backends.legacy.style]\nfont_point=19\n";
        std::fs::write(file.path(), source).unwrap();
        let loader = Loader::start(file.path().into()).unwrap();
        let loaded = loader
            .0
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert!(!loaded.draft.dirty());
        let legacy = loaded
            .pages
            .iter()
            .find(|page| page.id == "legacy")
            .unwrap();
        assert!(legacy.error.is_none());
        assert_eq!(
            loaded
                .draft
                .fields("legacy", &legacy.schema.as_ref().unwrap().fields)
                .unwrap(),
            legacy.values
        );
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), source);
    }

    #[test]
    fn background_loader_returns_parse_errors() {
        let file = crate::test_support::SignalFile::new("settings-async-invalid");
        std::fs::write(file.path(), "backend=[").unwrap();
        let loader = Loader::start(file.path().into()).unwrap();
        assert!(
            loader
                .0
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn sliders_map_signed_decimal_and_large_ranges_without_display_tails() {
        for (min, max, step, expected) in [
            (-2.0, 2.0, 0.25, -1.25),
            (0.0, 1.0, 0.1, 0.3),
            (0.0, 1.0, 0.3, 0.9),
        ] {
            let range = SliderRange::new(&SettingsFieldKind::Number {
                default: min,
                min,
                max,
                step,
            })
            .unwrap();
            assert_eq!(range.value(0), min as f64);
            assert_eq!(range.value(range.ticks), max as f64);
            assert_eq!(range.value(3), expected);
            assert_eq!(range.value(-100), min as f64);
            assert_eq!(range.value(i32::MAX), max as f64);
        }
        let range = SliderRange::new(&SettingsFieldKind::Number {
            default: 0.0,
            min: 0.0,
            max: 1_000_000.0,
            step: 1.0,
        })
        .unwrap();
        assert_eq!(range.ticks, 10000);
        assert_eq!(range.position(1_000_000.0), range.ticks);
        let fixed = SliderRange::new(&SettingsFieldKind::Number {
            default: 2.0,
            min: 2.0,
            max: 2.0,
            step: 1.0,
        })
        .unwrap();
        assert_eq!(fixed.position(2.0), 0);
        assert_eq!(fixed.value(0), 2.0);
    }
    #[test]
    fn compact_rows_keep_labels_and_editors_in_separate_columns() {
        assert!(ROW_HEIGHT < 64);
        for width in [180, 360, 640, 880, 1400] {
            let (label, editor_x, editor_width) = row_columns(width);
            assert!(label > 0 && editor_width > 0);
            assert_eq!(editor_x - (8 + label), 12);
            assert_eq!(editor_x + editor_width, width - 16);
        }
    }
    #[test]
    fn window_bounds_scale_and_stay_in_monitor_work_area() {
        for dpi in [96, 120, 144, 192, 240, 288] {
            for (width, height) in [(1920, 1040), (3840, 2080), (800, 560)] {
                let work = RECT {
                    left: -width,
                    top: -100,
                    right: 0,
                    bottom: height - 100,
                };
                for origin in [None, Some(POINT { x: 2000, y: 2000 })] {
                    let r = settings_bounds(dpi, work, origin);
                    assert!(r.left >= work.left && r.top >= work.top);
                    assert!(r.right <= work.right && r.bottom <= work.bottom);
                    assert_eq!(
                        r.right - r.left,
                        scale(1120, dpi).min(width - scale(24, dpi))
                    );
                    assert_eq!(
                        r.bottom - r.top,
                        scale(800, dpi).min(height - scale(24, dpi))
                    );
                }
            }
        }
    }
    #[test]
    fn logical_layout_does_not_accumulate_dpi_rounding() {
        for dpi in [96, 120, 144, 168, 192, 240, 288] {
            for value in [0, 8, 14, 28, 176, 208, 760, 1120] {
                assert_eq!(logical(scale(value, dpi), dpi), value);
            }
        }
    }
    #[test]
    fn numeric_edits_reject_incomplete_nonfinite_and_out_of_range_values() {
        let schema = crate::ui::config::schema::schema("legacy").unwrap();
        let field = schema
            .fields
            .iter()
            .find(|f| f.key == "style.font_point")
            .unwrap();
        for input in ["", "-", "NaN", "inf", "1e999", "99999999"] {
            assert!(parse_number(input, &field.kind).is_err(), "{input}");
        }
        assert_eq!(parse_number(" 18.5 ", &field.kind).unwrap(), 18.5);
    }
}
