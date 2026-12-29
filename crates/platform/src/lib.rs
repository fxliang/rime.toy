//! Windows facilities shared by the applications and transport.
#[cfg(not(windows))]
compile_error!("rime.toy platform support requires Windows");
pub mod dpi;
pub mod icon;
pub mod startup;
