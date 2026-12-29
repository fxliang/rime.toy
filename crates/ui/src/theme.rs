use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_VALUE_TYPE, RRF_RT_REG_DWORD, RegGetValueW,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_NCDESTROY, WM_SETTINGCHANGE};
use windows::core::w;

pub(crate) fn watch_settings(hwnd: HWND, thread: u32, message: u32) -> windows::core::Result<()> {
    unsafe { SetWindowSubclass(hwnd, Some(settings_proc), message as usize, thread as usize).ok() }
}

unsafe extern "system" fn settings_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    thread: usize,
) -> LRESULT {
    unsafe {
        if message == WM_SETTINGCHANGE {
            // Broadcasts can be sent synchronously, inside GetMessage. Do not
            // render or borrow SESSION reentrantly in the window procedure.
            let _ = PostThreadMessageW(thread as u32, id as u32, WPARAM(0), LPARAM(0));
        } else if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(settings_proc), id);
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

/// Read the current user's DWM accent colour as straight RGBA.
///
/// The registry stores ABGR in a DWORD; missing or malformed values use the
/// Windows 11 default blue so a backend can still render predictably.
pub fn system_accent_color() -> (u8, u8, u8, u8) {
    const FALLBACK: (u8, u8, u8, u8) = (0, 120, 212, 255);
    let mut kind = REG_VALUE_TYPE::default();
    let mut data = 0_u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            Some(&mut kind),
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if result == windows::Win32::Foundation::WIN32_ERROR(0) && kind == REG_VALUE_TYPE(4) {
        (
            data as u8,
            (data >> 8) as u8,
            (data >> 16) as u8,
            (data >> 24) as u8,
        )
    } else {
        FALLBACK
    }
}

/// Match WeaselUI's `IsUserDarkMode`: missing or malformed values mean light.
pub fn apps_use_dark_mode() -> bool {
    let mut kind = REG_VALUE_TYPE::default();
    let mut data = 1_u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            Some(&mut kind),
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        )
    };
    result == windows::Win32::Foundation::WIN32_ERROR(0) && kind == REG_VALUE_TYPE(4) && data == 0
}

#[cfg(test)]
mod tests {
    #[test]
    fn synchronously_sent_setting_change_wakes_the_ui_queue() -> windows::core::Result<()> {
        use super::*;
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("theme test"),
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
            let wake = WM_APP + 77;
            let result = super::watch_settings(
                hwnd,
                windows::Win32::System::Threading::GetCurrentThreadId(),
                wake,
            );
            if result.is_ok() {
                SendMessageW(hwnd, WM_SETTINGCHANGE, None, None);
            }
            let queued = PeekMessageW(&mut msg, None, wake, wake, PM_REMOVE).as_bool();
            DestroyWindow(hwnd)?;
            result?;
            assert!(queued);
            assert!(msg.hwnd.is_invalid());
        }
        Ok(())
    }

    #[test]
    fn dark_mode_query_is_safe_when_registry_value_is_missing() {
        let _ = super::apps_use_dark_mode();
    }
}
