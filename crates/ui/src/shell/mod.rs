//! Shared backend assembly and renderer ownership for candidate and preview hosts.
pub mod backend_host;
mod environment;
pub mod webview;

/// Messages posted by native renderers to the owning UI thread.
pub const WM_THEME: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;
pub const WM_REPAINT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 6;
pub const WM_WEB: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 7;
