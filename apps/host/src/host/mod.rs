//! Host application, engine orchestration and managed candidate process.

mod app_options;
pub mod config;
pub mod controller;
pub mod file_watch;
pub mod instance;
mod navigation;
mod notifications;
pub mod restart;
pub mod ui_process;
#[cfg(any(feature = "librime", test))]
mod watch_deploy;

#[cfg(feature = "librime")]
mod caret;
#[cfg(feature = "librime")]
mod caret_hook;
#[cfg(feature = "librime")]
mod event_loop;
#[cfg(feature = "librime")]
mod focus;
#[cfg(feature = "librime")]
mod injection;
#[cfg(feature = "librime")]
mod keyboard;
#[cfg(feature = "librime")]
mod relaunch;
#[cfg(feature = "librime")]
mod runtime;
#[cfg(feature = "librime")]
mod system_ime;
#[cfg(feature = "librime")]
mod tray;
#[cfg(feature = "librime")]
mod tray_menu;

#[cfg(feature = "librime")]
pub use event_loop::run;

#[cfg(feature = "librime")]
const WM_REFRESH_UI: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
#[cfg(feature = "librime")]
const WM_UI_INTENT: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 2;

#[cfg(feature = "librime")]
const WM_CARET_READY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;
#[cfg(feature = "librime")]
const WM_FOCUS_CHANGED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;
