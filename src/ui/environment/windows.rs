//! Window-system queries owned by the UI shell, separate from rendering.
use super::WindowEnvironment;
use crate::protocol::model::Rect;
use windows::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect},
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::GetCursorPos,
    },
};

pub fn query(anchor: Option<Rect>) -> windows::core::Result<WindowEnvironment> {
    let anchor = match anchor {
        Some(anchor) => anchor,
        None => {
            let mut point = POINT::default();
            unsafe {
                GetCursorPos(&mut point)?;
            }
            Rect {
                x: point.x as f32,
                y: point.y as f32,
                ..Default::default()
            }
        }
    };
    let bounds = RECT {
        left: anchor.x as i32,
        top: anchor.y as i32,
        right: (anchor.x + anchor.width.max(1.0)) as i32,
        bottom: (anchor.y + anchor.height.max(1.0)) as i32,
    };
    let monitor = unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut x, mut y) = (96, 96);
    unsafe {
        GetMonitorInfoW(monitor, &mut info).ok()?;
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y)?;
    }
    Ok(WindowEnvironment {
        scale: x.max(1) as f32 / 96.0,
        anchor,
        work_area: Rect {
            x: info.rcWork.left as f32,
            y: info.rcWork.top as f32,
            width: (info.rcWork.right - info.rcWork.left) as f32,
            height: (info.rcWork.bottom - info.rcWork.top) as f32,
        },
    })
}
pub(crate) fn watch(
    hwnd: windows::Win32::Foundation::HWND,
    thread: u32,
    wake: u32,
) -> windows::core::Result<()> {
    unsafe {
        windows::Win32::UI::Shell::SetWindowSubclass(
            hwnd,
            Some(environment_proc),
            wake as usize,
            thread as usize,
        )
        .ok()
    }
}

unsafe extern "system" fn environment_proc(
    hwnd: windows::Win32::Foundation::HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    wake: usize,
    thread: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::{
        Foundation::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    };
    unsafe {
        if matches!(message, WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE) {
            let _ = PostThreadMessageW(thread as u32, wake as u32, WPARAM(1), LPARAM(0));
        } else if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(environment_proc), wake);
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}
