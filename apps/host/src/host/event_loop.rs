//! Host startup, hooks and Windows message loop.

use super::config::AppConfig;
use super::keyboard::KeyboardState;
use super::runtime::{RUNTIME, Runtime};
use super::{WM_REFRESH_UI, WM_UI_INTENT, runtime, tray};
use crate::host::controller::AppHost;
use crate::host::instance::SingleInstance;
use crate::host::restart::RestartPolicy;
use crate::host::ui_process::UiProcess;
use crate::protocol::key::KeyAction;
use crate::rime::{LocalRimePort, RimeEngine};
use crate::startup::{self, measure};
use std::time::Instant;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, KillTimer, MSG, PM_NOREMOVE,
    PeekMessageW, SetTimer, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
};
use windows::core::Error;

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    startup::initialize("host");
    let result = run_inner();
    if let Err(error) = &result {
        startup::event(format_args!("HOST ERROR {error}"));
    }
    startup::event("HOST EXIT");
    result
}

fn run_inner() -> Result<(), Box<dyn std::error::Error>> {
    super::relaunch::wait_for_parent()?;
    // 必须在创建任何窗口前统一使用物理屏幕坐标。
    measure("host.dpi", crate::dpi::initialize)?;
    let Some(_instance) = measure("host.single_instance", || {
        SingleInstance::acquire("Local\\rime.toy.single-instance")
    })?
    else {
        startup::event("another host already owns the instance");
        return Ok(());
    };

    let executable = std::env::current_exe()?;
    let root = executable
        .parent()
        .ok_or("application directory unavailable")?;
    let config_path = root.join("rime.toy.toml");
    let legacy_path = root.join("rime.toy.json");
    let config = measure("host.config.load_or_migrate", || {
        AppConfig::load_or_migrate(&config_path, &legacy_path)
    })?;
    let deployer = super::instance::deployer_gate()?;
    measure("host.data_directories", || -> std::io::Result<()> {
        std::fs::create_dir_all(&config.user_data_dir)?;
        std::fs::create_dir_all(&config.log_dir)
    })?;
    let mut message = MSG::default();
    measure("host.message_queue", || unsafe {
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
    });
    let (pipe_name, host_link) = measure("host.pipe.create", runtime::new_pipe)?;
    let mut child = measure("host.ui.job", UiProcess::new)?;
    let ui_executable = root.join("rime.toy.ui.exe");
    let pid = measure("host.ui.start", || {
        child.start(&ui_executable, &pipe_name, |pid| {
            host_link.expect_process(pid)
        })
    })?;
    startup::event(format_args!("UI PROCESS LAUNCHED child_pid={pid}"));
    // 先启动 UI，让两边的 COM 初始化并行，不依赖 host 的 COM 就绪。
    // 初始化失败时，局部 UiProcess 的析构仍会清理子进程。
    let _com = measure("host.com", ComApartment::initialize)?;
    let tray = measure("host.tray", tray::Tray::new)?;
    let caret = measure("host.caret_worker", || {
        super::caret::CaretTracker::with_hook(
            config.position_type,
            unsafe { GetCurrentThreadId() },
            config.use_caret_hook,
        )
    })?;
    let engine = measure("host.rime.initialize", || {
        RimeEngine::initialize_with_options(
            &config.shared_data_dir,
            &config.user_data_dir,
            &config.log_dir,
            &[("soft_cursor", config.rime.soft_cursor)],
        )
    })?;
    startup::event(format_args!("RIME soft_cursor={}", config.rime.soft_cursor));
    startup::event("ENGINE READY");
    let mut host = AppHost::with_notifications(
        LocalRimePort::new(engine),
        host_link,
        &config.language,
        config.show_notifications_time,
    );
    host.request(crate::protocol::rime::RimeRequest::GetState)?;
    host.configure_app_options(config.app_options.clone())?;
    let input_target = super::focus::Target::current();
    host.set_application(input_target.application());
    host.sync_application_options()?;
    host.set_panel_position(config.position_type.panel_position());
    measure("host.runtime", || {
        RUNTIME.with(|runtime| {
            *runtime.borrow_mut() = Some(Runtime {
                host,
                tray,
                child,
                ui_executable,
                keyboard: KeyboardState::initialize(),
                caret,
                input_target,
                refresh_posted: false,
                restart_policy: RestartPolicy::new(std::time::Instant::now()),
                config: config.clone(),
                syncing: false,
                deployer: Some(deployer),
                watched_deploy: Default::default(),
                system_ime: Default::default(),
                ui_backend: String::new(),
                ui_backends: Vec::new(),
            })
        })
    });
    struct RuntimeCleanup;
    impl Drop for RuntimeCleanup {
        fn drop(&mut self) {
            RUNTIME.with(|runtime| runtime.borrow_mut().take());
        }
    }
    let _runtime_cleanup = RuntimeCleanup;

    let module = unsafe { GetModuleHandleW(None)? };
    let hook = measure("host.keyboard_hook", || unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(low_level_keyboard_proc),
            Some(HINSTANCE(module.0)),
            0,
        )
    })?;
    let _keyboard_hook = HookHandle(hook);
    let _focus_hooks = measure("host.focus_hooks", super::focus::FocusHooks::new)?;
    let timer = measure("host.timer", || {
        let timer = unsafe { SetTimer(None, 0, 1000, None) };
        if timer == 0 {
            Err(Error::from_thread())
        } else {
            Ok(timer)
        }
    })?;
    let _timer = Timer(timer);
    let mut notification_timer: Option<(Instant, Timer)> = None;
    let mut watcher = super::file_watch::FileWatcher::new(
        config.watch_paths(&config_path),
        std::time::Duration::from_millis(200),
    )?;
    let ui_config_path = root.join("rime.toy.ui.toml");
    RUNTIME.with(|runtime| {
        if let Some(runtime) = runtime.borrow_mut().as_mut() {
            let _ = runtime
                .host
                .send_ui_control(crate::protocol::view::UiControlRequest {
                    request_id: 2,
                    action: "list_backends".into(),
                    backend: String::new(),
                    payload: None,
                });
            if let Err(error) =
                runtime
                    .host
                    .send_ui_control(crate::protocol::view::UiControlRequest {
                        request_id: 1,
                        action: "get_active_backend".into(),
                        backend: String::new(),
                        payload: None,
                    })
            {
                startup::event(format_args!("UI BACKEND QUERY ERROR {error}"));
            }
        }
    });
    let mut reload_deadline = None;
    let mut host_reload_deadline = None;
    RUNTIME.with(|runtime| runtime.borrow_mut().as_mut().unwrap().schedule_refresh());
    startup::event("HOST MESSAGE LOOP READY");
    let mut first_publication = false;
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 == 0 {
            break;
        }
        if result.0 < 0 {
            return Err(Error::from_thread().into());
        }
        // Also covers a delayed WinEvent, watchdog fallback, caret replies,
        // and an intent already queued before the foreground changed.
        RUNTIME.with(|runtime| {
            if let Some(runtime) = runtime.borrow_mut().as_mut() {
                runtime.sync_input_target();
            }
        });
        if message.hwnd.is_invalid() && message.message == super::WM_FOCUS_CHANGED {
            continue;
        }
        if message.hwnd.is_invalid() && message.message == tray::WM_SHOW_MENU {
            let snapshot = RUNTIME.with(|runtime| {
                let mut runtime = runtime.borrow_mut();
                let runtime = runtime.as_mut()?;
                Some((runtime.tray.hwnd(), runtime.menu_snapshot()))
            });
            if let Some((hwnd, snapshot)) = snapshot {
                let result = tray::show_menu(hwnd, &snapshot);
                RUNTIME.with(|runtime| {
                    if let Some(runtime) = runtime.borrow_mut().as_mut() {
                        runtime.sync_input_target();
                        runtime.keyboard = KeyboardState::initialize();
                        // A modal menu can consume thread wake messages.
                        runtime.refresh_posted = false;
                        match result {
                            Ok(Some(command)) => {
                                startup::event(format_args!("TRAY COMMAND {command:?}"));
                                if let Err(error) =
                                    runtime.execute_menu(command, &config_path, &mut watcher)
                                {
                                    startup::event(format_args!("TRAY COMMAND ERROR {error}"));
                                }
                            }
                            Ok(None) => {}
                            Err(error) => startup::event(format_args!("TRAY MENU ERROR {error}")),
                        }
                        runtime.schedule_refresh();
                    }
                });
            }
            continue;
        }
        if message.hwnd.is_invalid() && message.message == tray::WM_TOGGLE_ASCII {
            RUNTIME.with(|runtime| {
                if let Some(runtime) = runtime.borrow_mut().as_mut() {
                    if let Err(error) = runtime.execute_menu(
                        super::tray_menu::Command::ToggleAscii,
                        &config_path,
                        &mut watcher,
                    ) {
                        startup::event(format_args!("TRAY ASCII ERROR {error}"));
                    }
                    runtime.schedule_refresh();
                }
            });
            continue;
        }
        if message.hwnd.is_invalid() && message.message == WM_REFRESH_UI {
            RUNTIME.with(|runtime| {
                let mut runtime = runtime.borrow_mut();
                if let Some(runtime) = runtime.as_mut() {
                    runtime.refresh_posted = false;
                    loop {
                        match runtime.host.try_ui_control_response() {
                            Ok(Some(response)) => {
                                if response.success {
                                    if let Some(entries) = response
                                        .payload
                                        .as_ref()
                                        .and_then(|payload| payload.get("entries"))
                                    {
                                        match serde_json::from_value::<
                                            Vec<crate::protocol::view::BackendEntry>,
                                        >(
                                            entries.clone()
                                        ) {
                                            Ok(entries) => runtime.ui_backends = entries,
                                            Err(error) => startup::event(format_args!(
                                                "UI BACKEND LIST ERROR {error}"
                                            )),
                                        }
                                    }
                                    if !response.backend.is_empty() {
                                        runtime.ui_backend = response.backend.clone();
                                    }
                                    startup::event(format_args!(
                                        "UI CONTROL OK id={} backend={}",
                                        response.request_id, response.backend
                                    ));
                                } else {
                                    let error =
                                        response.error.as_deref().unwrap_or("unknown UI error");
                                    runtime.tray.notify_ui_error(error);
                                    if !response.backend.is_empty() {
                                        runtime.ui_backend = response.backend.clone();
                                    }
                                    startup::event(format_args!(
                                        "UI CONTROL ERROR id={} backend={} error={}",
                                        response.request_id, response.backend, error
                                    ));
                                }
                            }
                            Ok(None) => break,
                            Err(error) => {
                                startup::event(format_args!("UI CONTROL RESPONSE ERROR {error}"));
                                break;
                            }
                        }
                    }
                    runtime
                        .system_ime
                        .refresh(runtime.host.enabled() && !runtime.host.is_redeploying());
                    if let Err(error) = runtime.host.sync_application_options() {
                        startup::event(format_args!("APP OPTIONS ERROR {error}"));
                    }
                    if let Err(error) = runtime.host.refresh_schema_icons() {
                        startup::event(format_args!("SCHEMA ICON ERROR {error}"));
                    }
                    runtime
                        .tray
                        .set_schema_icons(&runtime.host.model().schema_icons);
                    runtime.host.expire_notification(Instant::now());
                    let deadline = runtime.host.notification_deadline();
                    if notification_timer.as_ref().map(|(end, _)| *end) != deadline {
                        notification_timer =
                            deadline.and_then(|end| Timer::until(end).map(|timer| (end, timer)));
                    }
                    let _first_refresh =
                        (!first_publication).then(|| startup::span("host.first_refresh"));
                    let rect = if first_publication {
                        runtime.caret.refresh()
                    } else {
                        measure("host.first_position", || runtime.caret.refresh())
                    };
                    if let Some(rect) = rect {
                        runtime.host.update_input_position(rect);
                    }
                    let ascii = runtime.host.model().status.ascii_mode;
                    let redeploying = runtime.host.is_redeploying();
                    runtime.tray.refresh_icon(ascii, redeploying);
                    if let Err(error) = runtime.host.publish_model() {
                        startup::event(format_args!("MODEL PUBLICATION ERROR {error}"));
                        eprintln!("candidate model publication failed: {error}");
                    } else if !first_publication {
                        first_publication = true;
                        startup::event("FIRST MODEL QUEUED");
                    }
                }
            });
            continue;
        }
        if message.hwnd.is_invalid() && message.message == super::WM_CARET_READY {
            RUNTIME.with(|runtime| {
                if let Some(runtime) = runtime.borrow_mut().as_mut()
                    && let Some(rect) = runtime.caret.take_result()
                {
                    runtime.host.update_input_position(rect);
                    if let Err(error) = runtime.host.publish_model() {
                        eprintln!("candidate position publication failed: {error}");
                    }
                }
            });
            continue;
        }
        if message.hwnd.is_invalid() && message.message == WM_UI_INTENT {
            let commit = RUNTIME.with(|runtime| {
                let mut runtime = runtime.borrow_mut();
                let runtime = runtime.as_mut()?;
                let target = runtime.input_target;
                let result = runtime.host.process_ui_action();
                runtime.sync_input_target();
                runtime.schedule_refresh();
                match result {
                    Ok(Some(update)) => update.commit.map(|commit| (target, commit)),
                    Ok(None) => None,
                    Err(error) => {
                        eprintln!("UI intent: {error:?}");
                        None
                    }
                }
            });
            if let Some((target, commit)) = commit
                && target.is_current()
            {
                super::injection::inject_unicode(&commit);
            }
            continue;
        }
        if message.hwnd.is_invalid()
            && message.message == WM_TIMER
            && notification_timer
                .as_ref()
                .is_some_and(|(_, id)| id.0 == message.wParam.0)
        {
            notification_timer = None;
            // Refresh rechecks the current deadline. A queued old WM_TIMER
            // must not hide a replacement tip or an active composition.
            RUNTIME.with(|runtime| {
                if let Some(runtime) = runtime.borrow_mut().as_mut() {
                    runtime.schedule_refresh();
                }
            });
            continue;
        }
        if message.hwnd.is_invalid()
            && (message.message == tray::WM_RESTART_UI
                || message.message == tray::WM_REDEPLOY
                || message.message == tray::WM_RESTORE_TRAY
                || (message.message == WM_TIMER && message.wParam.0 == timer))
        {
            RUNTIME.with(|runtime| {
                if let Some(runtime) = runtime.borrow_mut().as_mut() {
                    match message.message {
                        tray::WM_RESTART_UI => runtime.restart_ui(true),
                        tray::WM_REDEPLOY => runtime.start_redeploy(),
                        tray::WM_RESTORE_TRAY => {
                            if tray::take_restore_request() {
                                runtime.tray.restore_after_explorer_restart();
                            }
                        }
                        _ => {
                            if tray::take_restore_request() {
                                runtime.tray.restore_after_explorer_restart();
                            } else {
                                runtime.tray.retry_registration();
                            }
                            while let Ok(Some(change)) = watcher.try_recv() {
                                if change.0 == ui_config_path {
                                    reload_deadline = Some(
                                        Instant::now() + std::time::Duration::from_millis(300),
                                    );
                                } else if change.0 == config_path {
                                    host_reload_deadline = Some(
                                        Instant::now() + std::time::Duration::from_millis(300),
                                    );
                                } else {
                                    startup::event(format_args!(
                                        "WATCH FILE CHANGED {}",
                                        change.0.display()
                                    ));
                                    if super::watch_deploy::is_engine_file(
                                        &change.0,
                                        &config_path,
                                        &ui_config_path,
                                    ) {
                                        runtime.watched_deploy.changed(change.0, Instant::now());
                                    }
                                }
                            }
                            if host_reload_deadline
                                .is_some_and(|deadline| Instant::now() >= deadline)
                            {
                                host_reload_deadline = None;
                                match runtime.reload_config(&config_path, &mut watcher) {
                                    Ok(()) => {
                                        startup::event("HOST CONFIG RELOADED");
                                        if !runtime.config.watch_files.contains(&ui_config_path) {
                                            reload_deadline = None;
                                        }
                                    }
                                    Err(error) => startup::event(format_args!(
                                        "HOST CONFIG RELOAD REJECTED: {error}"
                                    )),
                                }
                            }
                            if reload_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                                match runtime.host.reload_ui_config() {
                                    Ok(()) => {
                                        reload_deadline = None;
                                        startup::event("UI CONFIG RELOAD QUEUED");
                                    }
                                    Err(error) => startup::event(format_args!(
                                        "UI CONFIG RELOAD SEND ERROR {error}"
                                    )),
                                }
                            }
                            if runtime.host.expire_notification(Instant::now()) {
                                runtime.schedule_refresh();
                            }
                            if let Err(error) = runtime.host.sync_application_options() {
                                startup::event(format_args!("APP OPTIONS RETRY ERROR {error}"));
                            }
                            if runtime.host.needs_publish() {
                                runtime.schedule_refresh();
                            }
                            runtime.poll_child();
                            runtime.poll_redeploy();
                            if runtime.watched_deploy.ready(
                                &runtime.config.watch_files,
                                runtime.host.is_redeploying(),
                                runtime.host.enabled(),
                                Instant::now(),
                            ) {
                                runtime.start_redeploy();
                                if runtime.host.is_redeploying() {
                                    runtime.watched_deploy.started();
                                }
                            }
                        }
                    }
                }
            });
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

struct Timer(usize);

impl Timer {
    fn until(deadline: Instant) -> Option<Self> {
        let millis = deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        let id = unsafe { SetTimer(None, 0, millis.clamp(1, i32::MAX as u128) as u32, None) };
        if id == 0 {
            // The one-second watchdog also checks notification expiry.
            startup::event("NOTIFICATION TIMER ERROR");
            return None;
        }
        Some(Self(id))
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        let _ = unsafe { KillTimer(None, self.0) };
    }
}

struct ComApartment;
impl ComApartment {
    fn initialize() -> windows::core::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

struct HookHandle(windows::Win32::UI::WindowsAndMessaging::HHOOK);
impl Drop for HookHandle {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

unsafe extern "system" fn low_level_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code != 0 || lparam.0 == 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    if super::keyboard::bypass_engine(key) {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let action = match wparam.0 as u32 {
        WM_KEYDOWN | WM_SYSKEYDOWN => KeyAction::Press,
        WM_KEYUP | WM_SYSKEYUP => KeyAction::Release,
        _ => return unsafe { CallNextHookEx(None, code, wparam, lparam) },
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        RUNTIME.with(|runtime| {
            let Ok(mut runtime) = runtime.try_borrow_mut() else {
                crate::startup::debug(format_args!(
                    "KEY SKIP runtime_busy vk={:#x} scan={:#x} flags={:#x} action={action:?}",
                    key.vkCode, key.scanCode, key.flags.0
                ));
                return None;
            };
            let runtime = runtime.as_mut()?;
            runtime.keyboard.synchronize_modifiers(key);
            if tray::menu_open() {
                let _ = runtime.keyboard.event(key, action);
                runtime.keyboard.finish_event(key, action, false);
                return None;
            }
            runtime.sync_input_target();
            let Some((event, repeat)) = runtime.keyboard.event(key, action) else {
                crate::startup::debug(format_args!(
                    "KEY UNMAPPED vk={:#x} scan={:#x} flags={:#x} action={action:?}",
                    key.vkCode, key.scanCode, key.flags.0
                ));
                return None;
            };
            let target = runtime.input_target;
            let result = runtime.host.process_key(event);
            crate::startup::debug(format_args!(
                "KEY vk={:#x} scan={:#x} flags={:#x} keysym={:#x} modifiers={:#x} action={:?} result={:?} commit_units={}",
                key.vkCode,
                key.scanCode,
                key.flags.0,
                event.keysym,
                event.modifiers.bits(),
                event.action,
                result.as_ref().map(|update| update.consumed),
                result.as_ref().ok().and_then(|update| update.commit.as_ref()).map_or(0, |text| text.encode_utf16().count())
            ));
            runtime.keyboard.finish_event(
                key,
                action,
                result.as_ref().is_ok_and(|update| update.consumed),
            );
            runtime.sync_input_target();
            runtime.schedule_refresh();
            let update = result.ok()?;
            if event.keysym == 0xffe5 && action == KeyAction::Press && !repeat && !update.consumed {
                runtime.keyboard.caps_lock = !runtime.keyboard.caps_lock;
            }
            Some((update.consumed, update.commit, target))
        })
    }))
    .ok()
    .flatten();
    if let Some((_, Some(commit), target)) = &outcome
        && target.is_current()
    {
        super::injection::inject_unicode(commit);
    } else if matches!(&outcome, Some((_, Some(_), _))) {
        crate::startup::debug("COMMIT SKIP target_changed");
    }
    if action == KeyAction::Press && outcome.is_some_and(|(consumed, _, _)| consumed) {
        return LRESULT(1);
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}
