//! Close competing IMM input only while this host owns the focused target.
//! Bounded messages run on deferred refresh, never from the keyboard hook.
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::Ime::{IMC_SETOPENSTATUS, ImmGetDefaultIMEWnd};
const IMC_GETOPENSTATUS: u32 = 5;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, IsWindow, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SendMessageTimeoutW, WM_IME_CONTROL,
};

#[derive(Default)]
pub(super) struct SystemIme {
    saved: Option<(usize, u32, u32)>,
}
fn message(hwnd: HWND, command: u32, value: isize) -> Option<usize> {
    let mut result = 0usize;
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_IME_CONTROL,
            WPARAM(command as usize),
            LPARAM(value),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            10,
            Some(&mut result),
        )
    };
    (sent.0 != 0).then_some(result)
}
impl SystemIme {
    pub fn restore(&mut self) {
        if let Some((raw, thread, process)) = self.saved.take() {
            let hwnd = HWND(raw as *mut _);
            let mut current_process = 0;
            let current_thread =
                unsafe { GetWindowThreadProcessId(hwnd, Some(&mut current_process)) };
            if unsafe { IsWindow(Some(hwnd)) }.as_bool()
                && (thread, process) == (current_thread, current_process)
            {
                let _ = message(hwnd, IMC_SETOPENSTATUS, 1);
            }
        }
    }
    pub fn refresh(&mut self, enabled: bool) {
        let foreground = unsafe { GetForegroundWindow() };
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(foreground, Some(&mut process)) };
        let mut info = windows::Win32::UI::WindowsAndMessaging::GUITHREADINFO {
            cbSize: size_of::<windows::Win32::UI::WindowsAndMessaging::GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let target = if thread != 0
            && unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetGUIThreadInfo(thread, &mut info)
            }
            .is_ok()
            && !info.hwndFocus.is_invalid()
        {
            info.hwndFocus
        } else {
            foreground
        };
        let ime = if enabled && !target.is_invalid() && process != std::process::id() {
            unsafe { ImmGetDefaultIMEWnd(target) }
        } else {
            HWND::default()
        };
        self.refresh_window(ime);
    }
    fn refresh_window(&mut self, ime: HWND) {
        if self.saved.is_some_and(|(raw, _, _)| raw != ime.0 as usize) {
            self.restore();
        }
        if ime.is_invalid() || message(ime, IMC_GETOPENSTATUS, 0).is_none_or(|value| value == 0) {
            return;
        }
        if message(ime, IMC_SETOPENSTATUS, 0).is_some() && self.saved.is_none() {
            let mut process = 0;
            let thread = unsafe { GetWindowThreadProcessId(ime, Some(&mut process)) };
            self.saved = Some((ime.0 as usize, thread, process));
        }
    }
}
impl Drop for SystemIme {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    unsafe extern "system" fn ime_window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_IME_CONTROL {
            if wp.0 == IMC_GETOPENSTATUS as usize {
                return LRESULT(unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as isize);
            }
            if wp.0 == IMC_SETOPENSTATUS as usize {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp.0 as _);
                }
                return LRESULT(0);
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    #[test]
    fn bounded_imm_messages_restore_only_modified_live_windows_on_switch_and_drop() {
        // Message-only fake IMM windows exercise real Win32 messaging without
        // touching the user's foreground application or system IME.
        unsafe {
            let class = w!("RimeToyTestImeControl");
            let instance = HINSTANCE(GetModuleHandleW(None).unwrap().0);
            let wc = WNDCLASSW {
                hInstance: instance,
                lpszClassName: class,
                lpfnWndProc: Some(ime_window),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&wc), 0);
            let create = || {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    w!(""),
                    WINDOW_STYLE::default(),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    Some(instance),
                    None,
                )
                .unwrap()
            };
            let a = create();
            let b = create();
            SetWindowLongPtrW(a, GWLP_USERDATA, 1);
            let mut guard = SystemIme::default();
            guard.refresh_window(a);
            assert_eq!(message(a, IMC_GETOPENSTATUS, 0), Some(0));
            guard.refresh_window(b);
            assert_eq!(message(a, IMC_GETOPENSTATUS, 0), Some(1));
            assert!(guard.saved.is_none()); // B was already closed.
            SetWindowLongPtrW(b, GWLP_USERDATA, 1);
            guard.refresh_window(b);
            assert_eq!(message(b, IMC_GETOPENSTATUS, 0), Some(0));
            drop(guard);
            assert_eq!(message(b, IMC_GETOPENSTATUS, 0), Some(1));
            let mut guard = SystemIme::default();
            guard.refresh_window(a);
            DestroyWindow(a).unwrap();
            guard.restore(); // Invalid/recycled identity never receives restore.
            assert!(guard.saved.is_none());
            DestroyWindow(b).unwrap();
            UnregisterClassW(class, Some(instance)).unwrap();
        }
    }
}
