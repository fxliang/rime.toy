use crate::protocol::model::AuxiliaryKind;
use crate::protocol::rime::RimeNotification;
use librime_sys::rime_api_call;
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::{Arc, Mutex};

/// Only this mailbox is shared with librime's maintenance worker. Never
/// re-enter librime, access the engine, or call the UI from the callback.
#[derive(Default)]
pub(super) struct Notifications {
    session: usize,
    options: Vec<String>,
    deployment: Option<RimeNotification>,
}

impl Notifications {
    pub fn install(mailbox: &Arc<Mutex<Self>>, session: usize) {
        let mut pending = mailbox.lock().unwrap_or_else(|e| e.into_inner());
        pending.session = session;
        pending.options.clear();
        // Keep the full maintenance result across session recreation.
        drop(pending);
        rime_api_call!(
            set_notification_handler,
            Some(on_message),
            Arc::as_ptr(mailbox).cast_mut().cast()
        );
    }

    pub fn uninstall() {
        // finalize() has already joined the worker; no callback is in flight.
        rime_api_call!(set_notification_handler, None, std::ptr::null_mut());
    }

    pub fn begin_deploy(&mut self) {
        self.options.clear();
        self.deployment = None;
    }

    fn record(&mut self, session: usize, kind: &[u8], value: &str) {
        match (kind, value) {
            (b"deploy", "success") => self.deployment = Some(RimeNotification::DeploySuccess),
            (b"deploy", "failure") => self.deployment = Some(RimeNotification::DeployFailure),
            (b"option", name) if session == self.session && !name.is_empty() => {
                // One key can flip several switches, including unlabeled
                // internal ones. Keep a bounded batch until the next update.
                if self.options.len() == 16 {
                    self.options.remove(0);
                }
                self.options.push(name.to_owned());
            }
            _ => {}
        }
    }

    pub fn take(mailbox: &Mutex<Self>) -> Option<RimeNotification> {
        let mut pending = mailbox.lock().unwrap_or_else(|e| e.into_inner());
        let session = pending.session;
        let options = std::mem::take(&mut pending.options);
        let deployment = pending.deployment.take();
        drop(pending);
        deployment.or_else(|| {
            options.iter().rev().find_map(|value| {
                option_notification(value, |name, enabled| {
                    let name = CString::new(name).ok()?;
                    // This label belongs to the active schema. Copy it before
                    // any further calls into librime.
                    unsafe {
                        let get_label = (*librime_sys::rime_get_api()).get_state_label?;
                        let label = get_label(session, name.as_ptr(), i32::from(enabled));
                        if label.is_null() {
                            return None;
                        }
                        CStr::from_ptr(label).to_str().ok().map(str::to_owned)
                    }
                })
            })
        })
    }
}

fn option_notification(
    value: &str,
    label: impl FnOnce(&str, bool) -> Option<String>,
) -> Option<RimeNotification> {
    let (name, enabled) = match value.strip_prefix('!') {
        Some(name) => (name, false),
        None => (value, true),
    };
    if name.is_empty() {
        return None;
    }
    let kind = match name {
        "ascii_mode" => AuxiliaryKind::AsciiMode,
        "full_shape" => AuxiliaryKind::FullShape,
        _ => AuxiliaryKind::Option,
    };
    label(name, enabled)
        .filter(|s| !s.is_empty())
        .map(|text| RimeNotification::OptionLabel(kind, text))
        .or_else(|| (name == "ascii_mode").then_some(RimeNotification::AsciiMode(enabled)))
}

unsafe extern "C" fn on_message(
    context: *mut c_void,
    session: usize,
    kind: *const c_char,
    value: *const c_char,
) {
    if context.is_null() || kind.is_null() || value.is_null() {
        return;
    }
    // SAFETY: the engine owns the Arc until after finalize + unregister.
    // librime guarantees both strings remain valid during this callback.
    let mailbox = unsafe { &*context.cast::<Mutex<Notifications>>() };
    let kind = unsafe { CStr::from_ptr(kind) }.to_bytes();
    if let Ok(value) = unsafe { CStr::from_ptr(value) }.to_str() {
        mailbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record(session, kind, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_labels_take_precedence_and_only_ascii_has_a_fallback() {
        assert_eq!(
            option_notification("ascii_mode", |_, _| Some("ABC".into())),
            Some(RimeNotification::OptionLabel(
                AuxiliaryKind::AsciiMode,
                "ABC".into()
            ))
        );
        assert_eq!(
            option_notification("!full_shape", |name, enabled| {
                assert_eq!(name, "full_shape");
                assert!(!enabled);
                Some("半寬文字".into())
            }),
            Some(RimeNotification::OptionLabel(
                AuxiliaryKind::FullShape,
                "半寬文字".into()
            ))
        );
        assert_eq!(
            option_notification("!ascii_mode", |_, _| None),
            Some(RimeNotification::AsciiMode(false))
        );
        assert_eq!(
            option_notification("ascii_mode", |_, _| Some(String::new())),
            Some(RimeNotification::AsciiMode(true))
        );
        assert_eq!(option_notification("soft_cursor", |_, _| None), None);
    }

    #[test]
    fn mailbox_filters_foreign_sessions_and_preserves_worker_result_once() {
        let mut pending = Notifications {
            session: 5,
            ..Default::default()
        };
        pending.record(6, b"option", "ascii_mode");
        pending.record(5, b"property", "foo=abc");
        assert!(pending.options.is_empty());
        pending.record(5, b"option", "!ascii_mode");
        assert_eq!(pending.options, ["!ascii_mode"]);
        pending.begin_deploy();
        let mailbox = Arc::new(Mutex::new(pending));
        let worker = mailbox.clone();
        std::thread::spawn(move || unsafe {
            on_message(
                Arc::as_ptr(&worker).cast_mut().cast(),
                0,
                c"deploy".as_ptr(),
                c"failure".as_ptr(),
            );
        })
        .join()
        .unwrap();
        assert_eq!(
            Notifications::take(&mailbox),
            Some(RimeNotification::DeployFailure)
        );
        assert_eq!(Notifications::take(&mailbox), None);
    }
}
