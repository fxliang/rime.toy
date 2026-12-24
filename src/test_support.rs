//! Test-only fixtures: bounded waits, unique signals and automatic child cleanup.
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub(crate) fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "acceptance fixture timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) struct TestChild(Child);

impl TestChild {
    pub(crate) fn spawn(test: &str, env: &[(&str, &str)]) -> Self {
        use std::os::windows::process::CommandExt;
        Self(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test, "--ignored", "--nocapture"])
                .envs(env.iter().copied())
                .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
                .spawn()
                .unwrap(),
        )
    }

    pub(crate) fn wait(&mut self) -> ExitStatus {
        let mut status = None;
        wait_until(|| {
            status = self.0.try_wait().unwrap();
            status.is_some()
        });
        status.unwrap()
    }

    pub(crate) fn wait_success(&mut self) {
        assert!(self.wait().success(), "acceptance child failed");
    }

    pub(crate) fn terminate(&mut self) {
        self.0.kill().unwrap();
        self.wait();
    }
}

impl Drop for TestChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) struct SignalFile(PathBuf);

impl SignalFile {
    pub(crate) fn new(label: &str) -> Self {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        Self(std::env::temp_dir().join(format!(
            "rime-toy-test-{label}-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        )))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn wait_read(&self) -> String {
        let mut text = String::new();
        wait_until(|| {
            text = std::fs::read_to_string(&self.0).unwrap_or_default();
            !text.is_empty()
        });
        text
    }
}

impl Drop for SignalFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
