use super::notifications::Notifications;
use crate::protocol::key::{KeyAction, KeyEvent, Modifiers};
use crate::protocol::model::{Candidate, InputContext, InputStatus, SchemaIcons, Text};
use crate::protocol::rime::{RimeNotification, RimeUpdate};
use crate::startup::{self, measure};
use librime_sys::{
    RimeCommit, RimeContext, RimeSchemaList, RimeStatus, RimeTraits, rime_api_call, rime_struct_new,
};
use std::ffi::{CStr, CString, NulError};
use std::marker::PhantomData;
use std::path::{Component, Path, PathBuf, Prefix};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

static ENGINE_OWNED: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
pub enum EngineError {
    AlreadyInitialized,
    InvalidPath(NulError),
    InitializationFailed(&'static str),
    NotInitialized,
    RedeployNotActive,
    RedeployStillRunning,
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyInitialized => write!(f, "librime already has an active owner"),
            Self::InvalidPath(error) => write!(f, "librime path contains an embedded NUL: {error}"),
            Self::InitializationFailed(stage) => {
                write!(f, "librime initialization failed at {stage}")
            }
            Self::NotInitialized => write!(f, "librime engine is not initialized"),
            Self::RedeployNotActive => write!(f, "librime redeploy has not been started"),
            Self::RedeployStillRunning => write!(f, "librime maintenance is still running"),
        }
    }
}

impl std::error::Error for EngineError {}

/// Owns librime's global runtime and exactly one session. Intentionally !Send
/// and !Sync: callers must serialize access on their input/UI thread.
pub struct RimeEngine {
    session: usize,
    initialized: bool,
    redeploying: bool,
    shared_dir: CString,
    user_dir: CString,
    log_dir: CString,
    startup_options: Vec<(CString, bool)>,
    notifications: Arc<Mutex<Notifications>>,
    _thread_affine: PhantomData<Rc<()>>,
}

impl RimeEngine {
    pub fn start_sync(&mut self) -> Result<(), EngineError> {
        if !self.initialized {
            return Err(EngineError::NotInitialized);
        }
        if self.redeploying {
            return Err(EngineError::RedeployStillRunning);
        }
        self.notifications
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin_deploy();
        if rime_api_call!(sync_user_data) == 0 {
            return Err(EngineError::InitializationFailed("sync_user_data"));
        }
        self.redeploying = true;
        Ok(())
    }
    pub fn initialize(shared: &Path, user: &Path, logs: &Path) -> Result<Self, EngineError> {
        Self::initialize_with_options(shared, user, logs, &[])
    }

    /// Initialize librime and apply host-owned session options now and again
    /// after every redeploy. The options are not reset by UI model updates.
    pub fn initialize_with_options(
        shared: &Path,
        user: &Path,
        logs: &Path,
        startup_options: &[(&str, bool)],
    ) -> Result<Self, EngineError> {
        if ENGINE_OWNED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(EngineError::AlreadyInitialized);
        }

        let result = (|| {
            let shared_dir = path_to_cstring(shared)?;
            let user_dir = path_to_cstring(user)?;
            let log_dir = path_to_cstring(logs)?;
            let startup_options = startup_options
                .iter()
                .map(|(name, enabled)| {
                    Ok((
                        CString::new(*name).map_err(EngineError::InvalidPath)?,
                        *enabled,
                    ))
                })
                .collect::<Result<Vec<_>, EngineError>>()?;
            let session = open_runtime(&shared_dir, &user_dir, &log_dir, &startup_options)?;
            let notifications = Arc::default();
            Notifications::install(&notifications, session);
            Ok(Self {
                notifications,
                session,
                initialized: true,
                redeploying: false,
                shared_dir,
                user_dir,
                log_dir,
                startup_options,
                _thread_affine: PhantomData,
            })
        })();
        if result.is_err() {
            ENGINE_OWNED.store(false, Ordering::Release);
        }
        result
    }

    /// Start the full librime maintenance job on librime's worker thread. The
    /// host message loop keeps running; input is bypassed until completion.
    pub fn start_redeploy(&mut self) -> Result<(), EngineError> {
        if !self.initialized {
            return Err(EngineError::NotInitialized);
        }
        if self.redeploying {
            return Err(EngineError::RedeployStillRunning);
        }
        self.notifications
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin_deploy();
        let started = measure("rime.start_maintenance.full", || {
            rime_api_call!(start_maintenance, 1)
        }) != 0;
        startup::event(format_args!(
            "RIME redeploy_started={started} full_check=true"
        ));
        if !started {
            return Err(EngineError::InitializationFailed("start_maintenance(full)"));
        }
        self.redeploying = true;
        Ok(())
    }

    pub fn redeploy_ready(&self) -> bool {
        self.initialized && rime_api_call!(is_maintenance_mode) == 0
    }

    /// Finalize the old session/runtime and build a fresh session from the
    /// just-deployed data. Must only run on the owning thread after maintenance
    /// has completed.
    pub fn finish_redeploy(&mut self) -> Result<(), EngineError> {
        if !self.initialized || !self.redeploying {
            return Err(EngineError::RedeployNotActive);
        }
        if !self.redeploy_ready() {
            return Err(EngineError::RedeployStillRunning);
        }
        measure("rime.redeploy.finalize", || {
            rime_api_call!(destroy_session, self.session);
            self.session = 0;
            rime_api_call!(finalize);
            Notifications::uninstall();
        });
        self.initialized = false;
        let result = measure("rime.redeploy.initialize", || {
            open_runtime(
                &self.shared_dir,
                &self.user_dir,
                &self.log_dir,
                &self.startup_options,
            )
        });
        self.redeploying = false;
        match result {
            Ok(session) => {
                Notifications::install(&self.notifications, session);
                self.session = session;
                self.initialized = true;
                Ok(())
            }
            Err(error) => {
                // open_runtime finalizes a partially started runtime on its
                // failure path; release global ownership so Drop is a no-op.
                ENGINE_OWNED.store(false, Ordering::Release);
                Err(error)
            }
        }
    }

    pub fn session_id(&self) -> usize {
        self.session
    }

    pub fn process_key(&mut self, event: KeyEvent) -> bool {
        let mut mask = 0;
        if event.modifiers.contains(Modifiers::SHIFT) {
            mask |= 1 << 0;
        }
        if event.modifiers.contains(Modifiers::CAPS_LOCK) {
            mask |= 1 << 1;
        }
        if event.modifiers.contains(Modifiers::CONTROL) {
            mask |= 1 << 2;
        }
        if event.modifiers.contains(Modifiers::ALT) {
            mask |= 1 << 3;
        }
        if event.modifiers.contains(Modifiers::NUM_LOCK) {
            mask |= 1 << 4;
        }
        if event.modifiers.contains(Modifiers::SUPER) {
            // librime uses IBus SuperMask, not the distinct X11 Mod4Mask
            // (1 << 6). The old host expanded its packed bit 10 to bit 26.
            mask |= 1 << 26;
        }
        if event.action == KeyAction::Release {
            mask |= 1 << 30;
        }
        rime_api_call!(process_key, self.session, event.keysym as i32, mask) != 0
    }

    pub fn update_key(&mut self, event: KeyEvent) -> Result<RimeUpdate, EngineError> {
        let consumed = self.process_key(event);
        let commit = self.take_commit();
        let (context, status) = self.input_state()?;
        Ok(RimeUpdate {
            consumed,
            commit,
            context,
            status,
            notification: self.take_notification(),
        })
    }

    pub(super) fn take_notification(&self) -> Option<RimeNotification> {
        Notifications::take(&self.notifications)
    }

    /// Drain a commit separately from context/status; Rime owns all returned
    /// strings until its matching free_* function is called below.
    pub fn take_commit(&mut self) -> Option<String> {
        let mut commit: RimeCommit = rime_struct_new!();
        if rime_api_call!(get_commit, self.session, &mut commit) == 0 {
            return None;
        }
        let commit = CommitGuard(commit);
        unsafe { copy_c_string(commit.0.text) }
    }

    pub fn input_state(&mut self) -> Result<(InputContext, InputStatus), EngineError> {
        let mut context: RimeContext = rime_struct_new!();
        let context_ok = rime_api_call!(get_context, self.session, &mut context) != 0;
        let mut status: RimeStatus = rime_struct_new!();
        let status_ok = rime_api_call!(get_status, self.session, &mut status) != 0;
        if !context_ok || !status_ok {
            if context_ok {
                rime_api_call!(free_context, &mut context);
            }
            if status_ok {
                rime_api_call!(free_status, &mut status);
            }
            return Err(EngineError::InitializationFailed("get_context/get_status"));
        }

        let context = ContextGuard(context);
        let status = StatusGuard(status);
        let mut state = unsafe { (copy_context(&context.0), copy_status(&status.0)) };
        suppress_embedded_cursor(&mut state.0, self.get_option("soft_cursor")?);
        Ok(state)
    }

    pub fn select_candidate(&mut self, index: usize) -> bool {
        rime_api_call!(select_candidate_on_current_page, self.session, index) != 0
    }

    pub fn highlight_candidate(&mut self, index: usize) -> bool {
        rime_api_call!(highlight_candidate_on_current_page, self.session, index) != 0
    }

    pub fn change_page(&mut self, down: bool) -> bool {
        rime_api_call!(change_page, self.session, (!down).into()) != 0
    }

    pub fn select_schema(&mut self, schema_id: &str) -> Result<bool, EngineError> {
        let schema_id = CString::new(schema_id).map_err(EngineError::InvalidPath)?;
        Ok(rime_api_call!(select_schema, self.session, schema_id.as_ptr()) != 0)
    }

    pub fn current_schema(&mut self) -> Option<String> {
        let mut value = [0i8; 512];
        if rime_api_call!(
            get_current_schema,
            self.session,
            value.as_mut_ptr(),
            value.len()
        ) == 0
        {
            return None;
        }
        unsafe { copy_c_string(value.as_ptr()) }
    }

    pub fn set_option(&mut self, name: &str, enabled: bool) -> Result<(), EngineError> {
        let name = CString::new(name).map_err(EngineError::InvalidPath)?;
        rime_api_call!(set_option, self.session, name.as_ptr(), i32::from(enabled));
        Ok(())
    }

    pub fn get_option(&mut self, name: &str) -> Result<bool, EngineError> {
        let name = CString::new(name).map_err(EngineError::InvalidPath)?;
        Ok(rime_api_call!(get_option, self.session, name.as_ptr()) != 0)
    }

    pub fn toggle_option(&mut self, name: &str) -> Result<bool, EngineError> {
        let enabled = !self.get_option(name)?;
        self.set_option(name, enabled)?;
        Ok(enabled)
    }

    pub fn schema_list(&mut self) -> Vec<(String, String)> {
        let mut list: RimeSchemaList = rime_struct_new!();
        if rime_api_call!(get_schema_list, &mut list) == 0 {
            return Vec::new();
        }
        let list = SchemaListGuard(list);
        if list.0.list.is_null() {
            return Vec::new();
        }
        let mut schemas = Vec::with_capacity(list.0.size);
        for index in 0..list.0.size {
            let item = unsafe { &*list.0.list.add(index) };
            let id = unsafe { copy_c_string(item.schema_id) }.unwrap_or_default();
            let name = unsafe { copy_c_string(item.name) }.unwrap_or_default();
            schemas.push((id, name));
        }
        schemas
    }

    /// Called on the host refresh message, never from the keyboard hook.
    pub(super) fn schema_icons(&mut self) -> SchemaIcons {
        let Some(id) = self
            .current_schema()
            .filter(|id| !id.is_empty() && id != ".default")
        else {
            return SchemaIcons::default();
        };
        let Ok(id) = CString::new(id) else {
            return SchemaIcons::default();
        };
        let mut config: librime_sys::RimeConfig = rime_struct_new!();
        if rime_api_call!(schema_open, id.as_ptr(), &mut config) == 0 {
            return SchemaIcons::default();
        }
        let mut read = |key: &CStr| {
            let value = rime_api_call!(config_get_cstring, &mut config, key.as_ptr());
            unsafe { copy_c_string(value) }.filter(|s| !s.is_empty())
        };
        let user = self.user_dir.to_string_lossy();
        let shared = self.shared_dir.to_string_lossy();
        let resolve = |value: Option<String>| {
            resolve_icon(
                value.as_deref()?,
                Path::new(user.as_ref()),
                Path::new(shared.as_ref()),
            )
        };
        let icons = SchemaIcons {
            chinese: resolve(read(c"schema/icon").or_else(|| read(c"schema/zhung_icon"))),
            ascii: resolve(read(c"schema/ascii_icon")),
            full: resolve(read(c"schema/full_icon")),
            half: resolve(read(c"schema/half_icon")),
            ..Default::default()
        };
        rime_api_call!(config_close, &mut config);
        icons
    }

    pub fn clear_composition(&mut self) {
        rime_api_call!(clear_composition, self.session);
    }
}

fn open_runtime(
    shared: &CString,
    user: &CString,
    logs: &CString,
    startup_options: &[(CString, bool)],
) -> Result<usize, EngineError> {
    let app = CString::new("rime.toy").unwrap();
    let version = CString::new(env!("CARGO_PKG_VERSION")).unwrap();

    let mut traits: RimeTraits = rime_struct_new!();
    traits.shared_data_dir = shared.as_ptr();
    traits.user_data_dir = user.as_ptr();
    traits.log_dir = logs.as_ptr();
    traits.distribution_name = app.as_ptr();
    traits.distribution_code_name = app.as_ptr();
    traits.distribution_version = version.as_ptr();
    traits.app_name = app.as_ptr();
    measure("rime.setup", || rime_api_call!(setup, &mut traits));
    measure("rime.initialize", || {
        rime_api_call!(initialize, &mut traits)
    });
    // 正常启动使用快速检查；确需部署时，在创建 session 前等待完成。
    let maintenance_started = measure("rime.start_maintenance.quick", || {
        rime_api_call!(start_maintenance, 0)
    }) != 0;
    startup::event(format_args!(
        "RIME maintenance_started={maintenance_started} full_check=false"
    ));
    if maintenance_started {
        measure("rime.join_maintenance", || {
            rime_api_call!(join_maintenance_thread)
        });
    }
    let session = measure("rime.create_session", || rime_api_call!(create_session));
    if session == 0 {
        startup::event("RIME create_session failed");
        measure("rime.finalize.failed_startup", || rime_api_call!(finalize));
        return Err(EngineError::InitializationFailed("create_session"));
    }
    apply_options(session, startup_options);
    Ok(session)
}

fn apply_options(session: usize, options: &[(CString, bool)]) {
    for (name, enabled) in options {
        rime_api_call!(set_option, session, name.as_ptr(), i32::from(*enabled));
    }
}

/// librime's soft cursor is already part of the preedit string. Do not ask
/// renderers to overlay a second insertion caret; selection stays untouched.
fn suppress_embedded_cursor(context: &mut InputContext, soft_cursor: bool) {
    if soft_cursor {
        context.preedit.cursor = None;
    }
}

struct CommitGuard(RimeCommit);
impl Drop for CommitGuard {
    fn drop(&mut self) {
        rime_api_call!(free_commit, &mut self.0);
    }
}

struct ContextGuard(RimeContext);
impl Drop for ContextGuard {
    fn drop(&mut self) {
        rime_api_call!(free_context, &mut self.0);
    }
}

struct StatusGuard(RimeStatus);
impl Drop for StatusGuard {
    fn drop(&mut self) {
        rime_api_call!(free_status, &mut self.0);
    }
}

struct SchemaListGuard(RimeSchemaList);
impl Drop for SchemaListGuard {
    fn drop(&mut self) {
        rime_api_call!(free_schema_list, &mut self.0);
    }
}

impl Drop for RimeEngine {
    fn drop(&mut self) {
        if self.initialized {
            rime_api_call!(destroy_session, self.session);
            rime_api_call!(finalize);
            Notifications::uninstall();
            self.initialized = false;
            ENGINE_OWNED.store(false, Ordering::Release);
        }
    }
}

fn resolve_icon(name: &str, user: &Path, shared: &Path) -> Option<PathBuf> {
    let path = Path::new(name);
    if !path.extension()?.eq_ignore_ascii_case("ico") {
        return None;
    }
    // Avoid interpreting schema entries as UNC, device or drive-relative paths.
    if let Some(Component::Prefix(prefix)) = path.components().next() {
        return (matches!(prefix.kind(), Prefix::Disk(_)) && path.is_absolute() && path.is_file())
            .then(|| path.to_owned());
    }
    if !path
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    [user, shared]
        .into_iter()
        .map(|dir| dir.join(path))
        .find(|p| p.is_file())
}

fn path_to_cstring(path: &Path) -> Result<CString, EngineError> {
    let value = path.to_string_lossy();
    CString::new(value.as_bytes()).map_err(EngineError::InvalidPath)
}

unsafe fn copy_c_string(value: *const std::ffi::c_char) -> Option<String> {
    if value.is_null() {
        return None;
    }
    // SAFETY: librime returns NUL-terminated strings valid until free_*.
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .ok()
        .map(str::to_owned)
}

unsafe fn copy_context(context: &RimeContext) -> InputContext {
    let composition = &context.composition;
    let mut result = InputContext::default();
    result.commit_preview = unsafe { copy_c_string(context.commit_text_preview) };
    if let Some(preedit) = unsafe { copy_c_string(composition.preedit) } {
        result.preedit = Text {
            value: preedit,
            highlight: Some((
                composition.sel_start.max(0) as usize,
                composition.sel_end.max(0) as usize,
            )),
            cursor: Some(composition.cursor_pos.max(0) as usize),
        };
    }

    let menu = &context.menu;
    result.highlighted = menu.highlighted_candidate_index.max(0) as usize;
    result.page = menu.page_no.max(0) as usize;
    result.total_pages = if menu.is_last_page != 0 {
        result.page + 1
    } else {
        0
    };
    let candidate_count = menu.num_candidates.clamp(0, 100) as usize;
    let select_keys = unsafe { copy_c_string(menu.select_keys) }.unwrap_or_default();
    if !menu.candidates.is_null() {
        for index in 0..candidate_count {
            // SAFETY: `num_candidates` entries are owned by RimeContext.
            let candidate = unsafe { &*menu.candidates.add(index) };
            result.candidates.push(Candidate {
                label: candidate_label(
                    if !context.select_labels.is_null() {
                        unsafe { copy_c_string(*context.select_labels.add(index)) }
                    } else {
                        None
                    },
                    &select_keys,
                    index,
                ),
                text: unsafe { copy_c_string(candidate.text) }.unwrap_or_default(),
                comment: unsafe { copy_c_string(candidate.comment) }.unwrap_or_default(),
            });
        }
    }

    result
}

fn candidate_label(explicit: Option<String>, select_keys: &str, index: usize) -> String {
    explicit
        .filter(|label| !label.is_empty())
        .or_else(|| select_keys.chars().nth(index).map(|key| key.to_string()))
        .unwrap_or_else(|| ((index + 1) % 10).to_string())
}

#[cfg(test)]
mod label_tests {
    use super::*;

    #[test]
    fn embedded_cursor_suppresses_only_preedit_overlay() {
        let mut context = InputContext {
            preedit: Text {
                value: "ni‸hao".into(),
                highlight: Some((0, 2)),
                cursor: Some(2),
            },
            auxiliary: Text {
                cursor: Some(0),
                ..Text::default()
            },
            ..InputContext::default()
        };
        let original = context.clone();
        suppress_embedded_cursor(&mut context, false);
        assert_eq!(context, original);
        suppress_embedded_cursor(&mut context, true);
        let mut expected = original;
        expected.preedit.cursor = None;
        assert_eq!(context, expected);
    }

    #[test]
    fn labels_use_custom_select_keys_then_page_local_numbers() {
        assert_eq!(candidate_label(Some("甲".into()), "asdf", 0), "甲");
        assert_eq!(candidate_label(None, "asdf", 1), "s");
        assert_eq!(candidate_label(Some(String::new()), "asdf", 2), "d");
        assert_eq!(candidate_label(None, "", 0), "1");
        assert_eq!(candidate_label(None, "", 9), "0");
        assert_eq!(candidate_label(None, "ab", 2), "3");
    }
}

unsafe fn copy_status(status: &RimeStatus) -> InputStatus {
    InputStatus {
        schema_id: unsafe { copy_c_string(status.schema_id) }.unwrap_or_default(),
        schema_name: unsafe { copy_c_string(status.schema_name) }.unwrap_or_default(),
        ascii_mode: status.is_ascii_mode != 0,
        composing: status.is_composing != 0,
        disabled: status.is_disabled != 0,
        full_shape: status.is_full_shape != 0,
    }
}
