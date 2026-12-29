//! Suspended child creation and kill-on-close job ownership.
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::*;
use windows::core::{Error, PCWSTR, PWSTR};

pub struct UiProcess {
    process: Option<HANDLE>,
    job: HANDLE,
}

impl UiProcess {
    pub fn new() -> windows::core::Result<Self> {
        let job = crate::startup::measure("ui_process.create_job", || unsafe {
            CreateJobObjectW(None, None)
        })?;
        let owner = Self { process: None, job };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        crate::startup::measure("ui_process.configure_job", || unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _,
                std::mem::size_of_val(&limits) as u32,
            )
        })?;
        Ok(owner)
    }

    pub fn start(
        &mut self,
        executable: &Path,
        pipe: &str,
        before_resume: impl FnOnce(u32),
    ) -> windows::core::Result<u32> {
        // Only internally generated ASCII arguments; executable is passed separately.
        let command = format!(
            "rime.toy.ui.exe --pipe {pipe} --parent {}",
            std::process::id()
        );
        self.start_command(executable, &command, before_resume)
    }

    fn start_command(
        &mut self,
        executable: &Path,
        command: &str,
        before_resume: impl FnOnce(u32),
    ) -> windows::core::Result<u32> {
        crate::startup::measure("ui_process.stop_previous", || self.stop());
        use std::os::windows::ffi::OsStrExt;
        let app: Vec<u16> = executable
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut command: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut info = PROCESS_INFORMATION::default();
        crate::startup::measure("ui_process.create_suspended", || unsafe {
            CreateProcessW(
                PCWSTR(app.as_ptr()),
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_SUSPENDED | CREATE_NO_WINDOW,
                None,
                None,
                &startup,
                &mut info,
            )
        })?;
        self.process = Some(info.hProcess);
        let assigned = crate::startup::measure("ui_process.assign_job", || unsafe {
            AssignProcessToJobObject(self.job, info.hProcess)
        });
        before_resume(info.dwProcessId);
        let resumed = if assigned.is_ok() {
            crate::startup::measure("ui_process.resume", || {
                if unsafe { ResumeThread(info.hThread) } == u32::MAX {
                    Err(Error::from_thread())
                } else {
                    Ok(())
                }
            })
        } else {
            Ok(())
        };
        let _ = unsafe { CloseHandle(info.hThread) };
        if let Err(error) = assigned {
            self.stop();
            return Err(error);
        }
        if let Err(error) = resumed {
            self.stop();
            return Err(error);
        }
        Ok(info.dwProcessId)
    }

    pub fn exited(&self) -> bool {
        self.process
            .is_none_or(|p| unsafe { WaitForSingleObject(p, 0) } == WAIT_OBJECT_0)
    }

    /// Caller sends Shutdown first. The wait is bounded and only used at exit.
    pub fn wait_for_exit(&self, milliseconds: u32) {
        if let Some(process) = self.process {
            let _ = unsafe { WaitForSingleObject(process, milliseconds) };
        }
    }

    /// Request graceful shutdown, then forcibly clean up a nonresponsive child.
    /// Returns true if the process exited within the grace period.
    pub fn shutdown(&mut self, request_close: impl FnOnce(), grace_ms: u32) -> bool {
        request_close();
        self.wait_for_exit(grace_ms);
        let graceful = self.exited();
        self.stop();
        graceful
    }

    pub fn stop(&mut self) {
        if let Some(process) = self.process.take() {
            if unsafe { WaitForSingleObject(process, 0) } != WAIT_OBJECT_0 {
                let _ = unsafe { TerminateProcess(process, 1) };
                let _ = unsafe { WaitForSingleObject(process, 1000) };
            }
            let _ = unsafe { CloseHandle(process) };
        }
    }
}

impl Drop for UiProcess {
    fn drop(&mut self) {
        self.stop();
        let _ = unsafe { CloseHandle(self.job) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Keeps a handle after UiProcess closes its copy, so tests verify actual OS
    // process exit rather than only checking that the owner forgot its handle.
    struct ObservedProcess(HANDLE);
    impl ObservedProcess {
        fn open(pid: u32) -> Self {
            Self(unsafe {
                OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid).unwrap()
            })
        }
        fn assert_exited(&self) {
            assert_eq!(unsafe { WaitForSingleObject(self.0, 5000) }, WAIT_OBJECT_0);
        }
    }
    impl Drop for ObservedProcess {
        fn drop(&mut self) {
            // Cleanup only the dedicated fixture process if an assertion fails.
            if unsafe { WaitForSingleObject(self.0, 0) } != WAIT_OBJECT_0 {
                let _ = unsafe { TerminateProcess(self.0, 1) };
                let _ = unsafe { WaitForSingleObject(self.0, 1000) };
            }
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    #[test]
    fn replacing_running_child_terminates_previous_process_and_starts_new_one() {
        let mut child = UiProcess::new().unwrap();
        let executable = std::env::current_exe().unwrap();
        let command = "fixture --exact host::ui_process::tests::job_child --ignored";
        let first = child.start_command(&executable, command, |_| {}).unwrap();
        let previous = ObservedProcess::open(first);
        let second = child.start_command(&executable, command, |_| {}).unwrap();
        assert_ne!(first, second);
        previous.assert_exited();
        assert!(!child.exited());
        let current = ObservedProcess::open(second);
        drop(child);
        current.assert_exited();
    }

    #[cfg(feature = "ui-runtime")]
    #[test]
    fn replacing_ui_process_reads_edited_config_from_disk() {
        let mut child = UiProcess::new().unwrap();
        let executable = std::env::current_exe().unwrap();
        let source_dir =
            std::env::temp_dir().join(format!("rime-ui-config-owner-{}", std::process::id()));
        std::fs::create_dir_all(&source_dir).unwrap();
        let source = source_dir.join("rime.toy.ui.toml");
        let mut previous = None;
        for point in [12, 24] {
            std::fs::write(&source, format!("[backends.legacy.style]\nfont_point={point}\n[backends.legacy.style.layout]\nhilite_padding={point}")).unwrap();
            let mut exchange = std::path::PathBuf::new();
            let pid = child
                .start_command(
                    &executable,
                    "fixture --exact host::ui_process::tests::config_child --ignored",
                    |pid| {
                        exchange = std::env::temp_dir().join(format!("rime-ui-config-child-{pid}"));
                        std::fs::create_dir_all(&exchange).unwrap();
                        std::fs::write(exchange.join("source"), source.to_str().unwrap()).unwrap();
                    },
                )
                .unwrap();
            if let Some(previous) = previous.take() {
                ObservedProcess::assert_exited(&previous);
            }
            previous = Some(ObservedProcess::open(pid));
            let output = exchange.join("resolved");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !output.exists() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "config child timed out"
                );
                assert!(
                    !child.exited(),
                    "config child exited before loading configuration"
                );
                std::thread::park_timeout(std::time::Duration::from_millis(5));
            }
            // 子进程先写临时文件再 rename，父进程不会读到半份结果。
            assert_eq!(
                std::fs::read_to_string(&output).unwrap(),
                format!("{} {point}", point as f32 * 96.0 / 72.0)
            );
            std::fs::remove_file(output).unwrap();
            std::fs::remove_file(exchange.join("source")).unwrap();
            std::fs::remove_dir(exchange).unwrap();
        }
        child.stop();
        previous.unwrap().assert_exited();
        std::fs::remove_file(source).unwrap();
        std::fs::remove_dir(source_dir).unwrap();
    }

    #[cfg(feature = "ui-runtime")]
    #[test]
    #[ignore = "subprocess fixture for replacing_ui_process_reads_edited_config_from_disk"]
    fn config_child() {
        let dir = std::env::temp_dir().join(format!("rime-ui-config-child-{}", std::process::id()));
        let path = std::fs::read_to_string(dir.join("source")).unwrap();
        let style = crate::ui::config::UiConfig::load_legacy_style(Path::new(&path)).unwrap();
        std::fs::write(
            dir.join("resolved.tmp"),
            format!(
                "{} {}",
                style.font_size, style.layout_settings.hilite_padding_y
            ),
        )
        .unwrap();
        std::fs::rename(dir.join("resolved.tmp"), dir.join("resolved")).unwrap();
        std::thread::park_timeout(std::time::Duration::from_secs(20));
    }

    #[test]
    fn failed_launch_leaves_no_managed_process_and_owner_can_be_reused() {
        let mut child = UiProcess::new().unwrap();
        assert!(
            child
                .start(
                    Path::new(r"Z:\rime-toy-nonexistent-fixture\ui.exe"),
                    "unused",
                    |_| {}
                )
                .is_err()
        );
        assert!(child.exited());
        child
            .start_command(
                &std::env::current_exe().unwrap(),
                "fixture --exact host::ui_process::tests::job_child --ignored",
                |_| {},
            )
            .unwrap();
        assert!(!child.exited());
    }

    #[test]
    fn closing_job_kills_assigned_child() {
        let mut child = UiProcess::new().unwrap();
        let pid = child
            .start_command(
                &std::env::current_exe().unwrap(),
                "fixture --exact host::ui_process::tests::job_child --ignored",
                |_| {},
            )
            .unwrap();
        let observed = ObservedProcess::open(pid);
        assert_ne!(pid, 0);
        assert!(!child.exited());
        // Close just the job, without invoking UiProcess::stop.
        let job = std::mem::take(&mut child.job);
        unsafe {
            CloseHandle(job).unwrap();
        }
        child.wait_for_exit(3000);
        assert!(
            child.exited(),
            "KILL_ON_JOB_CLOSE did not terminate the child"
        );
        observed.assert_exited();
    }

    #[test]
    fn shutdown_forces_nonresponsive_ui_after_grace_period() {
        let mut child = UiProcess::new().unwrap();
        let pid = child
            .start_command(
                &std::env::current_exe().unwrap(),
                "fixture --exact host::ui_process::tests::job_child --ignored",
                |_| {},
            )
            .unwrap();
        let observed = ObservedProcess::open(pid);
        let requested = std::cell::Cell::new(false);
        let graceful = child.shutdown(|| requested.set(true), 0);
        assert!(requested.get());
        assert!(!graceful);
        assert!(child.exited());
        observed.assert_exited();
    }

    #[test]
    #[ignore = "subprocess fixture for closing_job_kills_assigned_child"]
    fn job_child() {
        std::thread::park_timeout(std::time::Duration::from_secs(20));
    }
    #[cfg(feature = "ui-runtime")]
    #[test]
    #[ignore = "requires RIME_TEST_UI_EXE pointing to a built standalone UI"]
    fn standalone_ui_snapshot_reload_switch_and_shutdown() {
        use crate::protocol::{model::UiModel, view::HostUiPort};
        use crate::test_support::wait_until;
        use crate::transport::named_pipe::PipeHostPort;
        let source = std::path::PathBuf::from(
            std::env::var_os("RIME_TEST_UI_EXE").expect("RIME_TEST_UI_EXE"),
        );
        for backend in crate::ui::requirements::BACKENDS
            .into_iter()
            .chain(["wasm:example.horizontal", "wasm:example.vertical"])
        {
            if !backend.starts_with("wasm:") && crate::ui::requirements::check(backend).is_err() {
                println!("UI smoke skipped on unsupported OS: {backend}");
                continue;
            }
            println!("UI v1 smoke starting: {backend}");
            let serial = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let directory = std::env::temp_dir()
                .join(format!("rime-ui-v1-smoke-{}-{serial}", std::process::id()));
            std::fs::create_dir(&directory).unwrap();
            struct Cleanup(std::path::PathBuf);
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    let _ = std::fs::remove_dir_all(&self.0);
                }
            }
            let _cleanup = Cleanup(directory.clone());
            let executable = directory.join("rime.toy.ui.exe");
            std::fs::copy(&source, &executable).unwrap();
            for name in ["example.horizontal", "example.vertical"] {
                let package = directory.join("backend").join(name);
                std::fs::create_dir_all(&package).unwrap();
                for file in ["backend.toml", "ui.wasm"] {
                    std::fs::copy(
                        source
                            .parent()
                            .unwrap()
                            .join("backend")
                            .join(name)
                            .join(file),
                        package.join(file),
                    )
                    .unwrap();
                }
            }
            let dll = source.parent().unwrap().join("rime.dll");
            if dll.exists() {
                std::fs::copy(dll, directory.join("rime.dll")).unwrap();
            }
            let config = include_str!("../../../../rime.toy.ui.toml.example").replacen(
                "backend = \"legacy\"",
                &format!("backend = \"{backend}\""),
                1,
            );
            std::fs::write(directory.join("rime.toy.ui.toml"), &config).unwrap();
            let name = format!(
                r"\\.\pipe\rime.toy.ui-smoke.{}.{serial}",
                std::process::id()
            );
            let mut host = PipeHostPort::create(&name, 0, 0).unwrap();
            let mut child = UiProcess::new().unwrap();
            child
                .start(&executable, &name, |pid| host.expect_process(pid))
                .unwrap();
            host.publish_model(UiModel {
                revision: 1,
                ..Default::default()
            })
            .unwrap();
            // Empty context hides the window. Feedback proves the real UI event
            // loop consumed and presented it, without exercising desktop input.
            wait_until(|| {
                assert!(!child.exited(), "standalone UI exited during startup");
                host.try_presentation()
                    .unwrap()
                    .is_some_and(|p| p.revision == 1)
            });
            println!("UI v1 smoke snapshot received: {backend}");
            host.reload_config().unwrap();
            wait_until(|| {
                assert!(!child.exited(), "standalone UI exited during reload");
                host.try_presentation()
                    .unwrap()
                    .is_some_and(|p| p.revision == 1)
            });
            println!("UI v1 smoke reload received: {backend}");
            if backend == "eleven" || backend.starts_with("wasm:") {
                // Empty snapshots cannot catch scene/service borrow conflicts.
                // Keep candidates live while switching away from and back to
                // eleven, and require presentation feedback from the child.
                let mut model = UiModel {
                    revision: 2,
                    input_position: Some(crate::protocol::model::Rect {
                        x: 20.0,
                        y: 20.0,
                        width: 1.0,
                        height: 20.0,
                    }),
                    ..Default::default()
                };
                model.context.preedit = crate::protocol::model::Text::new("hou");
                model
                    .context
                    .candidates
                    .push(crate::protocol::model::Candidate {
                        label: "1".into(),
                        text: "候选".into(),
                        comment: "candidate".into(),
                    });
                host.publish_model(model).unwrap();
                wait_until(|| {
                    assert!(!child.exited(), "eleven exited while presenting candidates");
                    host.try_presentation()
                        .unwrap()
                        .is_some_and(|p| p.revision == 2)
                });
                for (request_id, next) in [(101, "win10"), (102, backend)] {
                    host.send_control(crate::protocol::view::UiControlRequest {
                        request_id,
                        action: "set_active_backend".into(),
                        backend: next.into(),
                        payload: None,
                    })
                    .unwrap();
                    wait_until(|| {
                        assert!(
                            !child.exited(),
                            "UI exited during candidate backend switch to {next}"
                        );
                        host.try_control_response()
                            .unwrap()
                            .is_some_and(|response| {
                                assert!(response.success, "{:?}", response.error);
                                assert_eq!(response.backend, next);
                                response.request_id == request_id
                            })
                    });
                    wait_until(|| {
                        assert!(
                            !child.exited(),
                            "UI exited while presenting candidates after switching to {next}"
                        );
                        host.try_presentation()
                            .unwrap()
                            .is_some_and(|p| p.revision == 2)
                    });
                }
                host.publish_model(UiModel {
                    revision: 3,
                    ..Default::default()
                })
                .unwrap();
                wait_until(|| {
                    assert!(!child.exited(), "UI exited while hiding candidates");
                    host.try_presentation()
                        .unwrap()
                        .is_some_and(|p| p.revision == 3)
                });
                println!("UI v1 live candidate switch smoke passed: {backend}");
            }
            assert!(
                child.shutdown(|| host.shutdown(), 2000),
                "standalone UI failed graceful shutdown"
            );
            println!("UI v1 smoke passed: {backend}");
        }
    }
}
