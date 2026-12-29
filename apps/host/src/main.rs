//! Host executable: Windows input integration, engine and managed candidate UI.

#![windows_subsystem = "windows"]

use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::PCWSTR;

fn main() {
    if let Err(error) = rime_toy::host::run() {
        let message: Vec<u16> = format!("rime.toy failed to start:\n{error}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let title: Vec<u16> = "rime.toy".encode_utf16().chain(Some(0)).collect();
        let _ = unsafe {
            MessageBoxW(
                None,
                PCWSTR(message.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            )
        };
    }
}
