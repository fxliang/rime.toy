use crate::icon::OwnedIcon;
use crate::protocol::model::SchemaIcons;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const WM_TRAY: u32 = WM_APP + 20;
pub(super) const WM_RESTART_UI: u32 = WM_APP + 21;
pub(super) const WM_REDEPLOY: u32 = WM_APP + 22;
pub(super) const WM_RESTORE_TRAY: u32 = WM_APP + 23;
pub(super) const WM_SHOW_MENU: u32 = WM_APP + 24;
pub(super) const WM_TOGGLE_ASCII: u32 = WM_APP + 25;
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
static RESTORE_PENDING: AtomicBool = AtomicBool::new(false);
static MENU_OPEN: AtomicBool = AtomicBool::new(false);

pub(super) fn menu_open() -> bool {
    MENU_OPEN.load(Ordering::Relaxed)
}
struct MenuOpen;
impl Drop for MenuOpen {
    fn drop(&mut self) {
        MENU_OPEN.store(false, Ordering::Relaxed);
    }
}

pub(super) fn take_restore_request() -> bool {
    RESTORE_PENDING.swap(false, Ordering::Relaxed)
}
#[cfg(test)]
const EXIT: usize = 1;
#[cfg(test)]
const RESTART: usize = 2;
#[cfg(test)]
const REDEPLOY: usize = 3;
const IDI_ICON_MAIN: usize = 101;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IconKind {
    Ime,
    Ascii,
    Reload,
}

/// Shell registration is separate from the desired icon. Explorer can lose
/// its registration while our HWND and all owned HICONs remain valid.
#[derive(Default)]
struct Registration {
    registered: bool,
    dirty: bool,
}

impl Registration {
    fn shell_restarted(&mut self) {
        self.registered = false;
        self.dirty = true;
    }

    fn sync(
        &mut self,
        icon: &NOTIFYICONDATAW,
        mut notify: impl FnMut(NOTIFY_ICON_MESSAGE, &NOTIFYICONDATAW) -> bool,
    ) -> Option<bool> {
        if self.registered && !self.dirty {
            return None;
        }
        let success = if self.registered {
            notify(NIM_MODIFY, icon)
        } else {
            // Same HWND/uID makes duplicate broadcasts harmless. Some shells
            // reject ADD for an icon that already exists; MODIFY reconciles it.
            notify(NIM_ADD, icon) || notify(NIM_MODIFY, icon)
        };
        self.registered = success;
        self.dirty = !success;
        Some(success)
    }
}

fn taskbar_created_message() -> windows::core::Result<u32> {
    let message =
        *TASKBAR_CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    if message == 0 {
        Err(windows::core::Error::from_thread())
    } else {
        Ok(message)
    }
}

pub(super) struct Tray {
    instance: HINSTANCE,
    hwnd: HWND,
    icon: NOTIFYICONDATAW,
    kind: IconKind,
    ime_icon: OwnedIcon,
    ascii_icon: OwnedIcon,
    reload_icon: OwnedIcon,
    generation: u64,
    schema_ime: Option<OwnedIcon>,
    schema_ascii: Option<OwnedIcon>,
    registration: Registration,
    enabled: bool,
}

impl Tray {
    pub(super) fn notify_ui_error(&mut self, message: &str) {
        self.retry_registration();
        if !self.registration.registered {
            return;
        }
        let mut data = self.icon;
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_ERROR | NIIF_NOSOUND;
        data.szInfoTitle = shell_text("rime.toy UI");
        data.szInfo = shell_text(message);
        if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
            crate::startup::event("UI ERROR NOTIFICATION FAILED");
        }
    }
    pub(super) fn hwnd(&self) -> HWND {
        self.hwnd
    }
    pub(super) fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.apply_icon();
        }
    }
    pub(super) fn notify_deployment(
        &mut self,
        event: &crate::protocol::rime::RimeNotification,
        language: &str,
    ) {
        self.retry_registration();
        if !self.registration.registered {
            crate::startup::event("TRAY BALLOON SKIPPED: shell unavailable");
            return;
        }
        let data = deployment_balloon(&self.icon, event, language);
        if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
            crate::startup::event("TRAY BALLOON FAILED");
        }
        // Keep NIF_INFO out of the persistent icon. Registration retries and
        // Explorer restarts must never replay an old deployment notification.
    }
    pub(super) fn new() -> windows::core::Result<Self> {
        taskbar_created_message()?;
        let module = unsafe { GetModuleHandleW(None)? };
        let instance = HINSTANCE(module.0);
        let ime_icon =
            OwnedIcon::from_ico(include_bytes!("../../../../resource/rime.toy.ico"), 32)?;
        let ascii_icon = OwnedIcon::from_ico(include_bytes!("../../../../resource/en.ico"), 32)?;
        let reload_icon =
            OwnedIcon::from_ico(include_bytes!("../../../../resource/reload.ico"), 32)?;
        // Embedded EXE resource (IDI_ICON_MAIN) is what Explorer/shortcuts use.
        // The window class also gets it, matching legacy TrayIcon::CreateHwnd().
        let main_icon = unsafe {
            LoadIconW(Some(instance), PCWSTR(IDI_ICON_MAIN as *const u16)).unwrap_or(ime_icon.0)
        };
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            hInstance: instance,
            hIcon: main_icon,
            hIconSm: main_icon,
            lpszClassName: w!("rime.toy.tray"),
            lpfnWndProc: Some(procedure),
            ..Default::default()
        };
        unsafe {
            RegisterClassExW(&class);
        }
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                class.lpszClassName,
                w!("rime.toy"),
                Default::default(),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(class.hInstance),
                None,
            )?
        };
        let mut tray = Self {
            instance,
            hwnd,
            icon: NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY,
                hIcon: ime_icon.0,
                ..Default::default()
            },
            kind: IconKind::Ime,
            ime_icon,
            ascii_icon,
            reload_icon,
            generation: 0,
            schema_ime: None,
            schema_ascii: None,
            registration: Registration::default(),
            enabled: true,
        };
        tray.icon.szTip = shell_text("rime.toy");
        // Explorer may be unavailable during startup. Keep the host running
        // and retry on the watchdog instead of making shell readiness fatal.
        tray.retry_registration();
        Ok(tray)
    }

    pub(super) fn restore_after_explorer_restart(&mut self) {
        self.registration.shell_restarted();
        crate::startup::event("TRAY TASKBAR CREATED: restoring current icon");
        self.retry_registration();
    }

    pub(super) fn retry_registration(&mut self) {
        match self.registration.sync(&self.icon, |command, icon| unsafe {
            Shell_NotifyIconW(command, icon).as_bool()
        }) {
            Some(true) => crate::startup::event("TRAY SYNC COMPLETE"),
            Some(false) => crate::startup::event("TRAY SYNC FAILED: watchdog will retry"),
            None => {}
        }
    }

    pub(super) fn set_schema_icons(&mut self, icons: &SchemaIcons) {
        if self.generation == icons.generation {
            return;
        }
        self.generation = icons.generation;
        self.schema_ime = icons
            .chinese
            .as_deref()
            .and_then(|p| OwnedIcon::from_file(p, 32));
        self.schema_ascii = icons
            .ascii
            .as_deref()
            .and_then(|p| OwnedIcon::from_file(p, 32));
        self.apply_icon();
    }

    /// During deployment the legacy tray shows reload.ico; afterwards it
    /// restores the schema/ASCII state icon (legacy m_ime_icon/m_ascii_icon).
    pub(super) fn refresh_icon(&mut self, ascii: bool, redeploying: bool) {
        let next = icon_kind(ascii, redeploying);
        if self.kind == next {
            return;
        }
        self.kind = next;
        self.apply_icon();
    }

    fn apply_icon(&mut self) {
        self.icon.hIcon = if !self.enabled && self.kind != IconKind::Reload {
            unsafe { LoadIconW(None, IDI_ERROR) }.unwrap_or(self.ime_icon.0)
        } else {
            match self.kind {
                IconKind::Ime => self.schema_ime.as_ref().unwrap_or(&self.ime_icon).0,
                IconKind::Ascii => self.schema_ascii.as_ref().unwrap_or(&self.ascii_icon).0,
                IconKind::Reload => self.reload_icon.0,
            }
        };
        self.registration.dirty = true;
        self.retry_registration();
    }
}

struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

fn build_menu(
    items: &[super::tray_menu::Item],
    commands: &mut Vec<super::tray_menu::Command>,
    language: &str,
) -> windows::core::Result<Menu> {
    use super::tray_menu::Item;
    let menu = Menu(unsafe { CreatePopupMenu()? });
    if items.is_empty() {
        let label = super::tray_menu::text(language, ["No items", "无可用项目", "無可用項目"]);
        let wide: Vec<_> = label.encode_utf16().chain(Some(0)).collect();
        unsafe {
            AppendMenuW(menu.0, MF_STRING | MF_GRAYED, 0, PCWSTR(wide.as_ptr()))?;
        }
    }
    for item in items {
        let (label, flags, id, child) = match item {
            Item::Separator => {
                unsafe {
                    AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
                }
                continue;
            }
            Item::Action {
                text,
                command,
                checked,
                enabled,
            } => {
                commands.push(command.clone());
                if commands.len() > 60000 {
                    return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                        0x80070057_u32 as i32,
                    )));
                }
                (
                    text,
                    MF_STRING
                        | if *checked { MF_CHECKED } else { MF_UNCHECKED }
                        | if *enabled { MF_ENABLED } else { MF_GRAYED },
                    commands.len() + 100,
                    None,
                )
            }
            Item::Submenu(text, items) => {
                let child = build_menu(items, commands, language)?;
                (text, MF_POPUP, child.0.0 as usize, Some(child))
            }
        };
        let wide: Vec<_> = label
            .replace('&', "&&")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe {
            AppendMenuW(menu.0, flags, id, PCWSTR(wide.as_ptr()))?;
        }
        if let Some(child) = child {
            std::mem::forget(child);
        } // parent owns it now
    }
    Ok(menu)
}

/// Called outside RUNTIME.borrow_mut(): TrackPopupMenu dispatches nested hooks.
pub(super) fn show_menu(
    hwnd: HWND,
    snapshot: &super::tray_menu::Snapshot,
) -> windows::core::Result<Option<super::tray_menu::Command>> {
    MENU_OPEN.store(true, Ordering::Relaxed);
    let _open = MenuOpen;
    let mut commands = Vec::new();
    let menu = build_menu(
        &super::tray_menu::items(snapshot),
        &mut commands,
        &snapshot.language,
    )?;
    let mut point = POINT::default();
    unsafe {
        GetCursorPos(&mut point)?;
    }
    let previous = unsafe { GetForegroundWindow() };
    let command = unsafe {
        let _ = SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
        .0 as usize
    };
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        if GetForegroundWindow() == hwnd && !previous.is_invalid() {
            let _ = SetForegroundWindow(previous);
        }
    }
    Ok(command
        .checked_sub(101)
        .and_then(|index| commands.get(index))
        .cloned())
}

fn deployment_balloon(
    icon: &NOTIFYICONDATAW,
    event: &crate::protocol::rime::RimeNotification,
    language: &str,
) -> NOTIFYICONDATAW {
    let mut data = *icon;
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = if matches!(
        event,
        crate::protocol::rime::RimeNotification::DeployFailure
            | crate::protocol::rime::RimeNotification::SyncFailure
    ) {
        NIIF_ERROR | NIIF_NOSOUND
    } else {
        NIIF_INFO | NIIF_NOSOUND
    };
    data.szInfoTitle = shell_text("rime.toy");
    data.szInfo = shell_text(&super::notifications::deployment_text(language, event));
    data
}

// NOTIFYICONDATAW is packed on x86. Build an aligned array and assign it by
// value, never create a reference to one of the structure's text fields.
fn shell_text<const N: usize>(text: &str) -> [u16; N] {
    let mut dest = [0; N];
    let mut offset = 0;
    for ch in text.chars().take_while(|ch| *ch != '\0') {
        let mut pair = [0; 2];
        let encoded = ch.encode_utf16(&mut pair);
        if offset + encoded.len() >= N {
            break;
        }
        dest[offset..offset + encoded.len()].copy_from_slice(encoded);
        offset += encoded.len();
    }
    dest
}

fn icon_kind(ascii: bool, redeploying: bool) -> IconKind {
    if redeploying {
        IconKind::Reload
    } else if ascii {
        IconKind::Ascii
    } else {
        IconKind::Ime
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.icon);
            let _ = DestroyWindow(self.hwnd);
            let _ = UnregisterClassW(w!("rime.toy.tray"), Some(self.instance));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_popup_tree_owns_submenus_and_keeps_command_identity_without_showing_ui() {
        use super::super::tray_menu::{Command, Snapshot};
        let snapshot = Snapshot {
            backends: vec![crate::protocol::view::BackendEntry {
                id: "test-plugin".into(),
                name: "Test plugin".into(),
                available: true,
                error: None,
            }],
            enabled: true,
            busy: false,
            debug: true,
            language: "zh-Hant".into(),
            position: super::super::config::PositionMode::Center,
            backend: "legacy".into(),
            schema: "test".into(),
            schemas: vec![("test".into(), "Test & scheme".into())],
            options: Vec::new(),
        };
        let mut commands = Vec::new();
        let menu = build_menu(
            &super::super::tray_menu::items(&snapshot),
            &mut commands,
            &snapshot.language,
        )
        .unwrap();
        assert!(unsafe { GetMenuItemCount(Some(menu.0)) } > 10);
        assert!(commands.contains(&Command::Schema("test".into())));
        assert!(commands.contains(&Command::RestartHost));
        assert!(commands.contains(&Command::RestartUi));
        assert!(commands.contains(&Command::Sync));
        let schema_menu = unsafe { GetSubMenu(menu.0, 2) };
        assert!(!schema_menu.is_invalid());
        let handle = menu.0;
        drop(menu);
        assert_eq!(unsafe { GetMenuItemCount(Some(handle)) }, -1);
    }

    #[test]
    fn deployment_balloons_use_one_shot_silent_payload_without_mutating_registration() {
        use crate::protocol::rime::RimeNotification::*;
        let persistent = NOTIFYICONDATAW {
            hWnd: HWND(1_usize as *mut _),
            uID: 7,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            ..Default::default()
        };
        for (event, expected, error) in [
            (DeployStart, "Deploying", false),
            (DeploySuccess, "Deployment completed", false),
            (DeployFailure, "Deployment failed. Check the log.", true),
        ] {
            let data = deployment_balloon(&persistent, &event, "en");
            // Copy packed fields before assert_eq! borrows its arguments.
            assert_eq!({ data.hWnd }, { persistent.hWnd });
            assert_eq!({ data.uID }, 7);
            assert_eq!({ data.uFlags }, NIF_INFO);
            assert_eq!(
                { data.dwInfoFlags },
                (if error { NIIF_ERROR } else { NIIF_INFO }) | NIIF_NOSOUND
            );
            let info = data.szInfo;
            let title = data.szInfoTitle;
            assert_eq!(
                String::from_utf16_lossy(&info[..expected.encode_utf16().count()]),
                expected
            );
            assert_eq!(String::from_utf16_lossy(&title[..8]), "rime.toy");
            assert_eq!(title[8], 0);
            assert_eq!({ persistent.uFlags }, NIF_MESSAGE | NIF_ICON | NIF_TIP);
            let persistent_info = persistent.szInfo;
            assert!(persistent_info.iter().all(|c| *c == 0));
        }
        assert_eq!(shell_text::<4>("ab😀"), [97, 98, 0, 0]);
        assert_eq!(shell_text::<4>("中\0旧"), ['中' as u16, 0, 0, 0]);
        assert_eq!(shell_text::<0>("a"), [0_u16; 0]);
        assert_eq!(shell_text::<1>("a"), [0]);
    }

    #[test]
    fn embedded_legacy_icons_decode_and_are_owned() {
        for bytes in [
            include_bytes!("../../../../resource/rime.toy.ico").as_slice(),
            include_bytes!("../../../../resource/en.ico").as_slice(),
            include_bytes!("../../../../resource/reload.ico").as_slice(),
        ] {
            let icon = OwnedIcon::from_ico(bytes, 32).unwrap();
            assert!(!icon.0.is_invalid());
        }
        assert!(OwnedIcon::from_ico(&[], 32).is_err());
        assert!(OwnedIcon::from_ico(&[0, 0, 1, 0, 1, 0], 32).is_err());
    }

    #[test]
    fn deploy_icon_overrides_ascii_state_and_restores() {
        assert_eq!(icon_kind(false, false), IconKind::Ime);
        assert_eq!(icon_kind(true, false), IconKind::Ascii);
        assert_eq!(icon_kind(false, true), IconKind::Reload);
        assert_eq!(icon_kind(true, true), IconKind::Reload);
    }

    #[test]
    fn main_icon_resource_and_menu_messages_are_distinct() {
        let rc = include_str!("../../../../resource/rime.toy.rc");
        assert!(rc.contains("IDI_ICON_MAIN ICON \"rime.toy.ico\""));
        assert_eq!(
            include_str!("../../../../resource/resource.h")
                .lines()
                .find(|line| line.starts_with("#define IDI_ICON_MAIN"))
                .and_then(|line| line.split_whitespace().nth(2)),
            Some("101")
        );
        assert_ne!(REDEPLOY, RESTART);
        assert_ne!(RESTART, EXIT);
        assert_ne!(WM_REDEPLOY, WM_RESTART_UI);
        assert_ne!(WM_REDEPLOY, WM_TRAY);
        assert_ne!(WM_RESTORE_TRAY, WM_REDEPLOY);
        assert_ne!(WM_RESTORE_TRAY, WM_RESTART_UI);
        assert_ne!(WM_RESTORE_TRAY, WM_TRAY);
    }

    #[test]
    fn shell_restart_readds_latest_icon_with_full_callback_identity() {
        let mut state = Registration::default();
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: HWND(123_usize as *mut _),
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: HICON(456_usize as *mut _),
            ..Default::default()
        };
        data.szTip = shell_text("r");
        let mut calls = Vec::new();
        let mut notify = |command, icon: &NOTIFYICONDATAW| {
            let tip = icon.szTip;
            calls.push((
                command,
                icon.hWnd,
                icon.uID,
                icon.hIcon,
                icon.uFlags,
                icon.uCallbackMessage,
                tip[0],
            ));
            true
        };
        assert_eq!(state.sync(&data, &mut notify), Some(true));
        assert_eq!(state.sync(&data, &mut notify), None);
        // Schema, ASCII, or deployment changes all update the desired HICON.
        data.hIcon = HICON(789_usize as *mut _);
        state.dirty = true;
        assert_eq!(state.sync(&data, &mut notify), Some(true));
        state.shell_restarted();
        assert_eq!(state.sync(&data, &mut notify), Some(true));
        assert_eq!(state.sync(&data, &mut notify), None);
        assert_eq!(
            calls.iter().map(|call| call.0).collect::<Vec<_>>(),
            [NIM_ADD, NIM_MODIFY, NIM_ADD]
        );
        let restored = calls.last().unwrap();
        assert_eq!(restored.1, { data.hWnd });
        assert_eq!(restored.2, 1);
        assert_eq!(restored.3, { data.hIcon });
        assert_eq!(restored.4, NIF_MESSAGE | NIF_ICON | NIF_TIP);
        assert_eq!(restored.5, WM_TRAY);
        assert_eq!(restored.6, b'r' as u16);
    }

    #[test]
    fn shell_unavailable_and_failed_modifications_retry_without_new_input() {
        let mut state = Registration::default();
        let mut data = NOTIFYICONDATAW::default();
        let mut attempts = Vec::new();
        // Startup with no Explorer must remain pending for the watchdog.
        assert_eq!(
            state.sync(&data, |command, _| {
                attempts.push(command);
                false
            }),
            Some(false)
        );
        assert!(!state.registered && state.dirty);
        assert_eq!(attempts, [NIM_ADD, NIM_MODIFY]);
        data.hIcon = HICON(123_usize as *mut _);
        assert_eq!(
            state.sync(&data, |command, icon| {
                assert_eq!(command, NIM_ADD);
                assert_eq!({ icon.hIcon }, { data.hIcon });
                true
            }),
            Some(true)
        );
        state.dirty = true;
        assert_eq!(
            state.sync(&data, |command, _| {
                assert_eq!(command, NIM_MODIFY);
                false
            }),
            Some(false)
        );
        assert!(!state.registered);
        // The next timer can repair a failed MODIFY even if kind never changes.
        assert_eq!(
            state.sync(&data, |command, _| {
                assert_eq!(command, NIM_ADD);
                true
            }),
            Some(true)
        );
        state.shell_restarted();
        for _ in 0..2 {
            assert_eq!(state.sync(&data, |_, _| false), Some(false));
        }
        assert_eq!(state.sync(&data, |_, _| true), Some(true));
    }

    #[test]
    fn duplicate_restart_broadcast_reconciles_an_existing_registration() {
        let mut state = Registration::default();
        let data = NOTIFYICONDATAW::default();
        assert_eq!(state.sync(&data, |_, _| true), Some(true));
        for _ in 0..2 {
            state.shell_restarted();
            let mut commands = Vec::new();
            assert_eq!(
                state.sync(&data, |command, _| {
                    commands.push(command);
                    command == NIM_MODIFY
                }),
                Some(true)
            );
            assert_eq!(commands, [NIM_ADD, NIM_MODIFY]);
            assert_eq!(state.sync(&data, |_, _| panic!("already reconciled")), None);
        }
    }

    #[test]
    fn registered_taskbar_message_posts_deferred_restore_without_runtime_access() {
        let mut message = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        }
        let registered = taskbar_created_message().unwrap();
        assert!(registered >= 0xc000);
        assert_eq!(taskbar_created_message().unwrap(), registered);
        assert_eq!(
            unsafe { procedure(HWND::default(), registered, WPARAM(0), LPARAM(0)) },
            LRESULT(0)
        );
        assert!(
            unsafe {
                PeekMessageW(
                    &mut message,
                    None,
                    WM_RESTORE_TRAY,
                    WM_RESTORE_TRAY,
                    PM_REMOVE,
                )
            }
            .as_bool()
        );
        assert!(message.hwnd.is_invalid());
        assert_eq!(message.message, WM_RESTORE_TRAY);
        // Removing the wake message (as a modal menu might) doesn't lose work.
        assert!(take_restore_request());
        assert!(!take_restore_request());
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if TASKBAR_CREATED
        .get()
        .is_some_and(|&id| id != 0 && message == id)
    {
        // Match menu commands: never borrow runtime from a window procedure.
        // TrackPopupMenu can dispatch this broadcast in a nested message loop.
        RESTORE_PENDING.store(true, Ordering::Relaxed);
        post_thread_message(WM_RESTORE_TRAY);
        return LRESULT(0);
    }
    if message == WM_TRAY && matches!(lparam.0 as u32, WM_RBUTTONUP | WM_CONTEXTMENU) {
        post_thread_message(WM_SHOW_MENU);
        return LRESULT(0);
    }
    if message == WM_TRAY && lparam.0 as u32 == WM_LBUTTONUP {
        post_thread_message(WM_TOGGLE_ASCII);
        return LRESULT(0);
    }
    if message == WM_QUERYENDSESSION {
        return LRESULT(1);
    }
    if message == WM_ENDSESSION && wparam.0 != 0 {
        unsafe {
            PostQuitMessage(0);
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn post_thread_message(message: u32) {
    unsafe {
        let _ = PostThreadMessageW(
            windows::Win32::System::Threading::GetCurrentThreadId(),
            message,
            WPARAM(0),
            LPARAM(0),
        );
    }
}
