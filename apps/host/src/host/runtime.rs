use super::controller::AppHost;
use super::keyboard::KeyboardState;
use super::restart::RestartPolicy;
use super::tray::Tray;
use super::ui_process::UiProcess;
use crate::protocol::rime::RedeployState;
use crate::protocol::rime::RimeNotification;
use crate::rime::LocalRimePort;
use crate::transport::named_pipe::PipeHostPort;
use std::cell::RefCell;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

thread_local! {
    pub(super) static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

pub(super) fn new_pipe() -> std::io::Result<(String, PipeHostPort)> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = format!(
        r"\\.\pipe\rime.toy.{}.{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let port = PipeHostPort::create(&name, unsafe { GetCurrentThreadId() }, super::WM_UI_INTENT)?;
    Ok((name, port))
}

pub(super) struct Runtime {
    pub(super) host: AppHost<LocalRimePort, PipeHostPort>,
    pub(super) tray: Tray,
    pub(super) child: UiProcess,
    pub(super) ui_executable: PathBuf,
    pub(super) keyboard: KeyboardState,
    pub(super) caret: super::caret::CaretTracker,
    pub(super) input_target: super::focus::Target,
    pub(super) refresh_posted: bool,
    pub(super) restart_policy: RestartPolicy,
    pub(super) config: super::config::AppConfig,
    pub(super) syncing: bool,
    pub(super) deployer: Option<super::instance::SingleInstance>,
    pub(super) watched_deploy: super::watch_deploy::Pending,
    pub(super) system_ime: super::system_ime::SystemIme,
    pub(super) ui_backend: String,
    pub(super) ui_backends: Vec<crate::protocol::view::BackendEntry>,
}

impl Runtime {
    pub(super) fn menu_snapshot(&mut self) -> super::tray_menu::Snapshot {
        use crate::protocol::rime::{RimeRequest, RimeResponse};
        if let Err(error) = self.host.input_target_changed() {
            crate::startup::event(format_args!("TRAY CLEAR ERROR {error}"));
        }
        let busy = self.host.is_redeploying();
        let (mut schemas, mut options) = (Vec::new(), Vec::new());
        if !busy {
            match self.host.request(RimeRequest::GetSchemaList) {
                Ok(RimeResponse::Schemas(items)) => schemas = items,
                result => crate::startup::event(format_args!("TRAY SCHEMA LIST ERROR {result:?}")),
            }
            match self.host.request(RimeRequest::GetOptionList) {
                Ok(RimeResponse::Options(items)) => options = items,
                result => crate::startup::event(format_args!("TRAY OPTION LIST ERROR {result:?}")),
            }
        }
        super::tray_menu::Snapshot {
            enabled: self.host.enabled(),
            busy,
            debug: crate::startup::debug_enabled(),
            language: self.config.language.clone(),
            position: self.config.position_type,
            backend: self.ui_backend.clone(),
            backends: self.ui_backends.clone(),
            schema: self.host.model().status.schema_id.clone(),
            schemas,
            options,
        }
    }

    pub(super) fn execute_menu(
        &mut self,
        command: super::tray_menu::Command,
        config_path: &std::path::Path,
        watcher: &mut super::file_watch::FileWatcher,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::tray_menu::{Command, Directory};
        use crate::protocol::rime::{RimeRequest, RimeResponse};
        let active = self.host.enabled() && !self.host.is_redeploying();
        match command {
            Command::Enable if !self.host.is_redeploying() => {
                if !self.host.enabled() && self.deployer.is_none() {
                    self.deployer = Some(super::instance::deployer_gate()?);
                }
                let result = self.host.set_enabled(!self.host.enabled());
                if !self.host.enabled() {
                    self.deployer = None;
                }
                if !self.host.enabled() {
                    self.system_ime.restore();
                }
                self.keyboard = KeyboardState::initialize();
                self.tray.set_enabled(self.host.enabled());
                result?;
            }
            Command::Schema(schema_id) if active => {
                self.host.input_target_changed()?;
                match self.host.request(RimeRequest::SelectSchema { schema_id })? {
                    RimeResponse::Bool(true) => {}
                    _ => return Err("Rime rejected schema selection".into()),
                }
            }
            Command::Option { schema, name } if active => {
                self.host.input_target_changed()?;
                self.host.request(RimeRequest::SelectMenuOption {
                    schema_id: schema,
                    name,
                })?;
            }
            Command::ToggleAscii if active => {
                self.host.input_target_changed()?;
                self.host.request(RimeRequest::ToggleOption {
                    name: "ascii_mode".into(),
                })?;
            }
            Command::Position(mode) => {
                self.config.save_preference(
                    config_path,
                    "position_type",
                    toml::Value::try_from(mode)?,
                )?;
                self.reload_config(config_path, watcher)?;
            }
            Command::Backend(backend) => {
                crate::startup::event(format_args!(
                    "TRAY BACKEND SELECT current={} next={backend}",
                    self.ui_backend
                ));
                self.host
                    .send_ui_control(crate::protocol::view::UiControlRequest {
                        request_id: 1,
                        action: "set_active_backend".into(),
                        backend: backend.clone(),
                        payload: None,
                    })?;
                crate::startup::event(format_args!(
                    "UI BACKEND CONTROL REQUESTED backend={backend}"
                ));
            }
            Command::RefreshBackends => {
                self.host
                    .send_ui_control(crate::protocol::view::UiControlRequest {
                        request_id: 2,
                        action: "refresh_backends".into(),
                        backend: String::new(),
                        payload: None,
                    })?;
            }
            Command::UiSettings => {
                let exe = std::env::current_exe()?;
                let root = exe.parent().ok_or("no program directory")?;
                std::process::Command::new(root.join("rime.toy.settings.exe"))
                    .arg("--config")
                    .arg(root.join("rime.toy.ui.toml"))
                    .current_dir(root)
                    .spawn()?;
            }
            Command::Language(language) => {
                self.config
                    .save_preference(config_path, "language", language.into())?;
                self.reload_config(config_path, watcher)?;
            }
            Command::Directory(directory) => {
                let exe = std::env::current_exe()?;
                let path = match directory {
                    Directory::Logs => &self.config.log_dir,
                    Directory::Shared => &self.config.shared_data_dir,
                    Directory::User => &self.config.user_data_dir,
                    Directory::Executable => exe.parent().ok_or("no program directory")?,
                };
                if !path.is_dir() {
                    return Err(format!("directory does not exist: {}", path.display()).into());
                }
                let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
                let result = unsafe {
                    windows::Win32::UI::Shell::ShellExecuteW(
                        None,
                        windows::core::w!("open"),
                        windows::core::PCWSTR(wide.as_ptr()),
                        None,
                        None,
                        windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                    )
                };
                if result.0 as isize <= 32 {
                    return Err("Windows could not open the directory".into());
                }
            }
            Command::Debug => crate::startup::toggle_debug(),
            Command::Sync if !self.host.is_redeploying() => self.start_sync(),
            Command::Deploy if !self.host.is_redeploying() => self.start_redeploy(),
            Command::RestartUi => self.restart_ui(true),
            Command::RestartHost if !self.host.is_redeploying() => {
                super::relaunch::launch()?;
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                }
            }
            Command::Quit => unsafe {
                windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
            },
            _ => {}
        }
        self.schedule_refresh();
        Ok(())
    }
    pub(super) fn sync_input_target(&mut self) {
        let current = super::focus::Target::current();
        if current == self.input_target {
            return;
        }
        let process_changed = current.process_id() != self.input_target.process_id();
        self.input_target = current;
        self.caret.invalidate();
        if let Err(error) = self.host.input_target_changed() {
            crate::startup::event(format_args!("FOCUS CLEAR ERROR {error}"));
        }
        if process_changed {
            self.host.set_application(current.application());
        }
        if let Err(error) = self.host.sync_application_options() {
            crate::startup::event(format_args!("APP OPTIONS ERROR {error}"));
        }
        self.schedule_refresh();
    }

    pub(super) fn reload_config(
        &mut self,
        path: &std::path::Path,
        watcher: &mut super::file_watch::FileWatcher,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let next = super::config::AppConfig::load_existing(path)?;
        self.config.check_live_update(&next)?;
        // Prepare all fallible platform resources before changing active settings.
        let caret = if next.position_type != self.config.position_type {
            Some(super::caret::CaretTracker::with_hook(
                next.position_type,
                unsafe { GetCurrentThreadId() },
                next.use_caret_hook,
            )?)
        } else {
            None
        };
        let replacement = if next.watch_files != self.config.watch_files {
            Some(super::file_watch::FileWatcher::new(
                next.watch_paths(path),
                std::time::Duration::from_millis(200),
            )?)
        } else {
            None
        };
        self.host.configure_app_options(next.app_options.clone())?;
        if next.language != self.config.language
            || next.show_notifications_time != self.config.show_notifications_time
        {
            self.host
                .configure_notifications(&next.language, next.show_notifications_time);
        }
        if let Some(caret) = caret {
            self.caret = caret;
        }
        if let Some(replacement) = replacement {
            *watcher = replacement;
        }
        self.config = next;
        self.host
            .set_panel_position(self.config.position_type.panel_position());
        if let Err(error) = self.host.sync_application_options() {
            crate::startup::event(format_args!("APP OPTIONS RELOAD PENDING: {error}"));
        }
        self.schedule_refresh();
        Ok(())
    }

    pub(super) fn schedule_refresh(&mut self) {
        if self.refresh_posted {
            return;
        }
        self.refresh_posted = unsafe {
            PostThreadMessageW(
                GetCurrentThreadId(),
                super::WM_REFRESH_UI,
                WPARAM(0),
                LPARAM(0),
            )
        }
        .is_ok();
    }

    pub(super) fn restart_ui(&mut self, manual: bool) {
        if !self
            .restart_policy
            .request(Instant::now(), !self.child.exited(), manual)
        {
            return;
        }
        let _restart = crate::startup::span("host.ui.restart");
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            crate::startup::event(format_args!(
                "UI RESTART manual={manual} executable={}",
                self.ui_executable.display()
            ));
            // Let WebView2 close its controllers and release its shared user
            // data directory before launching the replacement UI. start() still
            // forcibly cleans up a child which exceeds this bounded grace.
            self.child.shutdown(|| self.host.ui_port().shutdown(), 1500);
            let (name, port) = crate::startup::measure("host.ui.restart.pipe", new_pipe)?;
            let pid = self
                .child
                .start(&self.ui_executable, &name, |pid| port.expect_process(pid))?;
            crate::startup::event(format_args!("UI RESTART LAUNCHED child_pid={pid}"));
            crate::startup::measure("host.ui.restart.replace_port", || {
                self.host.replace_ui_port(port)
            });
            self.ui_backend.clear();
            self.ui_backends.clear();
            for (request_id, action) in [(1, "get_active_backend"), (2, "list_backends")] {
                self.host
                    .send_ui_control(crate::protocol::view::UiControlRequest {
                        request_id,
                        action: action.into(),
                        backend: String::new(),
                        payload: None,
                    })?;
            }
            self.schedule_refresh();
            Ok(())
        })();
        if let Err(error) = result {
            crate::startup::event(format_args!("UI RESTART ERROR {error}"));
            eprintln!("UI restart: {error}");
        }
    }

    pub(super) fn poll_child(&mut self) {
        self.restart_ui(false);
    }

    pub(super) fn start_redeploy(&mut self) {
        self.start_maintenance(false);
    }
    pub(super) fn start_sync(&mut self) {
        self.start_maintenance(true);
    }
    fn start_maintenance(&mut self, sync: bool) {
        if self.deployer.is_none() {
            match super::instance::deployer_gate() {
                Ok(gate) => self.deployer = Some(gate),
                Err(error) => {
                    crate::startup::event(format_args!("DEPLOYER BUSY {error}"));
                    return;
                }
            }
        }
        if self.host.is_redeploying() {
            return;
        }
        match if sync {
            self.host.begin_sync()
        } else {
            self.host.begin_redeploy()
        } {
            Ok(()) => {
                self.syncing = sync;
                crate::startup::event("RIME REDEPLOY STARTED");
                let ascii = self.host.model().status.ascii_mode;
                self.tray.refresh_icon(ascii, true);
                self.tray.notify_deployment(
                    if sync {
                        &RimeNotification::SyncStart
                    } else {
                        &RimeNotification::DeployStart
                    },
                    &self.config.language,
                );
                self.schedule_refresh();
            }
            Err(error) => {
                if !self.host.enabled() {
                    self.deployer = None;
                }
                crate::startup::event(format_args!("RIME REDEPLOY ERROR {error}"));
                eprintln!("Rime redeploy: {error}");
                self.tray.notify_deployment(
                    if sync {
                        &RimeNotification::SyncFailure
                    } else {
                        &RimeNotification::DeployFailure
                    },
                    &self.config.language,
                );
            }
        }
    }

    pub(super) fn poll_redeploy(&mut self) {
        if !self.host.is_redeploying() {
            return;
        }
        let state = match self.host.poll_redeploy() {
            Ok(state) => state,
            Err(error) => {
                crate::startup::event(format_args!("RIME REDEPLOY POLL ERROR {error}"));
                eprintln!("Rime redeploy poll: {error}");
                return;
            }
        };
        if state == RedeployState::Running {
            return;
        }
        let _span = crate::startup::span("host.rime.redeploy.finish");
        match self.host.finish_redeploy() {
            Ok(()) => {
                if self.host.deployment_failed() {
                    crate::startup::event("RIME REDEPLOY FAILED");
                    self.tray.notify_deployment(
                        if self.syncing {
                            &RimeNotification::SyncFailure
                        } else {
                            &RimeNotification::DeployFailure
                        },
                        &self.config.language,
                    );
                } else {
                    crate::startup::event("RIME REDEPLOY COMPLETE");
                    self.tray.notify_deployment(
                        if self.syncing {
                            &RimeNotification::SyncSuccess
                        } else {
                            &RimeNotification::DeploySuccess
                        },
                        &self.config.language,
                    );
                }
            }
            Err(error) => {
                crate::startup::event(format_args!("RIME REDEPLOY ERROR {error}"));
                eprintln!("Rime redeploy: {error}");
                self.tray.notify_deployment(
                    if self.syncing {
                        &RimeNotification::SyncFailure
                    } else {
                        &RimeNotification::DeployFailure
                    },
                    &self.config.language,
                );
            }
        }
        let ascii = self.host.model().status.ascii_mode;
        self.tray.refresh_icon(ascii, self.host.is_redeploying());
        if !self.host.enabled() {
            self.deployer = None;
        }
        self.schedule_refresh();
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.child.shutdown(|| self.host.ui_port().shutdown(), 750);
        // Child/job and pipe worker clean themselves up even on early errors.
    }
}
