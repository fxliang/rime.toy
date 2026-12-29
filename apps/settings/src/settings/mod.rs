//! Win32 settings frontend, draft editing and local backend preview.
mod model;
mod native;
mod preview;

thread_local! {
    static TRACE_ENABLED: bool = std::env::var_os("RIME_TOY_SETTINGS_TRACE").is_some();
    static TRACE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static TRACE_CLOCK: std::time::Instant = std::time::Instant::now();
}
fn trace_event(phase: &str) {
    if TRACE_ENABLED.with(|enabled| *enabled) {
        TRACE_CLOCK.with(|start| trace_since(*start, phase));
    }
}
fn trace_since(start: std::time::Instant, phase: &str) {
    if TRACE_ENABLED.with(|enabled| *enabled) {
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        TRACE.with_borrow_mut(|lines| lines.push(format!("settings: {phase}: {elapsed:.3} ms")));
    }
}
fn trace_process_entry() {
    if !TRACE_ENABLED.with(|enabled| *enabled) {
        return;
    }
    use windows::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .is_ok()
    {
        let created = ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let ticks = now.as_nanos() / 100 + 116_444_736_000_000_000;
        let elapsed = ticks.saturating_sub(created as u128) as f64 / 10000.0;
        TRACE.with_borrow_mut(|lines| {
            lines.push(format!(
                "settings: process creation to Rust entry: {elapsed:.3} ms"
            ))
        });
    }
}
fn flush_trace() {
    use std::io::Write;
    let lines = TRACE.with_borrow_mut(std::mem::take);
    if !lines.is_empty() {
        let _ = writeln!(std::io::stderr().lock(), "{}", lines.join("\n"));
    }
}

pub use native::run;
