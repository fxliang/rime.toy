//! Input target ownership, independent of caret geometry and UI styles.
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_FOCUS, EVENT_SYSTEM_FOREGROUND, GUITHREADINFO, GetForegroundWindow,
    GetGUIThreadInfo, GetWindowThreadProcessId, IsChild, PostThreadMessageW, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS,
};
use windows::core::PWSTR;

static THREAD: AtomicU32 = AtomicU32::new(0);
static EPOCH: AtomicU64 = AtomicU64::new(0);

pub(super) fn epoch() -> u64 {
    EPOCH.load(Ordering::SeqCst)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Target {
    foreground: usize,
    focus: usize,
    thread: u32,
    process: u32,
    epoch: u64,
}

impl Target {
    pub(super) fn is_current(self) -> bool {
        self.can_inject_to(Self::current())
    }

    fn can_inject_to(self, current: Self) -> bool {
        self == current
            && self.foreground != 0
            && self.focus != 0
            && self.thread != 0
            && self.process != 0
    }
    pub(super) fn process_id(self) -> u32 {
        self.process
    }
    pub(super) fn application(self) -> Option<crate::protocol::application::ApplicationInfo> {
        application_for_process(self.process)
    }
    pub(super) fn current() -> Self {
        let foreground = unsafe { GetForegroundWindow() };
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(foreground, Some(&mut process)) };
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let focus = if thread != 0 && unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok() {
            info.hwndFocus
        } else {
            HWND::default()
        };
        Self {
            foreground: foreground.0 as usize,
            focus: focus.0 as usize,
            thread,
            process,
            epoch: epoch(),
        }
    }
}

fn application_for_process(
    process_id: u32,
) -> Option<crate::protocol::application::ApplicationInfo> {
    if process_id == 0 {
        return None;
    }
    let process =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }.ok()?;
    let mut buffer = vec![0u16; 32768];
    let mut length = buffer.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    let _ = unsafe { CloseHandle(process) };
    result.ok()?;
    let path = String::from_utf16(&buffer[..length as usize]).ok()?;
    let name = path.rsplit(['\\', '/']).next()?;
    Some(crate::protocol::application::ApplicationInfo {
        executable: crate::protocol::application::normalize_executable(name).ok()?,
    })
}

pub(super) struct FocusHooks(Vec<HWINEVENTHOOK>);

impl FocusHooks {
    pub(super) fn new() -> windows::core::Result<Self> {
        THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
        let mut hooks = Self(Vec::new());
        for event in [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_FOCUS] {
            let hook = unsafe {
                SetWinEventHook(
                    event,
                    event,
                    None,
                    Some(changed),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if hook.is_invalid() {
                return Err(windows::core::Error::from_thread());
            }
            hooks.0.push(hook);
        }
        Ok(hooks)
    }
}

impl Drop for FocusHooks {
    fn drop(&mut self) {
        for hook in &self.0 {
            let _ = unsafe { UnhookWinEvent(*hook) };
        }
    }
}

unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let current = Target::current();
    let foreground = HWND(current.foreground as *mut _);
    // Ignore accessibility focus from inactive windows. Child/object focus in
    // the active window still advances the epoch even if hwndFocus is unchanged.
    let relevant = !hwnd.is_invalid()
        && (event == EVENT_SYSTEM_FOREGROUND
            || hwnd.0 as usize == current.foreground
            || hwnd.0 as usize == current.focus
            || unsafe { IsChild(foreground, hwnd) }.as_bool());
    if !relevant {
        return;
    }
    EPOCH.fetch_add(1, Ordering::SeqCst);
    // No runtime borrow or engine work in a reentrant WinEvent callback.
    let _ = unsafe {
        PostThreadMessageW(
            THREAD.load(Ordering::Relaxed),
            super::WM_FOCUS_CHANGED,
            WPARAM(0),
            LPARAM(0),
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_target_requires_complete_identity_and_same_focus_epoch_even_after_return() {
        let original = Target {
            foreground: 1,
            focus: 2,
            thread: 3,
            process: 4,
            epoch: 5,
        };
        assert!(original.can_inject_to(original));
        for next in [
            Target {
                epoch: 6,
                ..original
            }, // same HWND after A -> B -> A
            Target {
                focus: 9,
                ..original
            },
            Target {
                process: 8,
                ..original
            },
            Target {
                foreground: 0,
                ..original
            },
        ] {
            assert!(!original.can_inject_to(next));
        }
        assert!(!Target::default().can_inject_to(Target::default()));
        let unknown = Target {
            focus: 0,
            ..original
        };
        assert!(!unknown.can_inject_to(unknown));
    }

    #[test]
    fn process_query_returns_only_normalized_executable_or_unknown() {
        let app = application_for_process(std::process::id()).unwrap();
        let executable = std::env::current_exe().unwrap();
        let expected = crate::protocol::application::normalize_executable(
            executable.file_name().unwrap().to_str().unwrap(),
        )
        .unwrap();
        assert_eq!(app.executable, expected);
        assert!(application_for_process(0).is_none());
    }
}
