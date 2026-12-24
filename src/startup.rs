//! 临时启动计时，通过 DebugView 或调试器查看。
use std::sync::OnceLock;
#[cfg(feature = "librime")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::core::PCWSTR;

static START: OnceLock<(&'static str, Instant)> = OnceLock::new();
#[cfg(feature = "librime")]
static DEBUG: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "librime")]
pub(crate) fn debug_enabled() -> bool {
    DEBUG.load(Ordering::Relaxed)
}
#[cfg(feature = "librime")]
pub(crate) fn toggle_debug() {
    DEBUG.fetch_xor(true, Ordering::Relaxed);
}
#[cfg(feature = "librime")]
pub(crate) fn debug(message: impl std::fmt::Display) {
    if DEBUG.load(Ordering::Relaxed) {
        event(message);
    }
}

pub(crate) fn initialize(role: &'static str) {
    START.get_or_init(|| (role, Instant::now()));
    event(format_args!(
        "PROCESS START version={} profile={}",
        env!("CARGO_PKG_VERSION"),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    ));
}

pub(crate) fn event(message: impl std::fmt::Display) {
    let Some((role, started)) = START.get() else {
        return;
    };
    let line = format!(
        "[startup] {role} pid={} +{:.3}ms {message}\n",
        std::process::id(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    let wide: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
    unsafe { OutputDebugStringW(PCWSTR(wide.as_ptr())) };
}

pub(crate) struct Span {
    name: &'static str,
    started: Instant,
}

pub(crate) fn span(name: &'static str) -> Span {
    event(format_args!("BEGIN {name}"));
    Span {
        name,
        started: Instant::now(),
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        event(format_args!(
            "END {} took={:.3}ms",
            self.name,
            self.started.elapsed().as_secs_f64() * 1000.0
        ));
    }
}

pub(crate) fn measure<T>(name: &'static str, operation: impl FnOnce() -> T) -> T {
    let _span = span(name);
    operation()
}
