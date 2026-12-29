#![windows_subsystem = "windows"]

fn main() {
    if let Err(error) = rime_toy_settings::settings::run() {
        use windows::{
            Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
            core::PCWSTR,
        };
        let message: Vec<u16> = format!("无法打开 UI 设置：\n{error}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe {
            let _ = MessageBoxW(
                None,
                PCWSTR(message.as_ptr()),
                windows::core::w!("rime.toy · UI 设置"),
                MB_OK | MB_ICONERROR,
            );
        }
        std::process::exit(1);
    }
}
