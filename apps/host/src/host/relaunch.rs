//! Child waits for the old process to exit before the single-instance gate.
use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

pub(super) fn wait_for_parent() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let Some(pid) = restart_pid(&args)? else {
        return Ok(());
    };
    wait_for_process(pid)
}

fn wait_for_process(pid: u32) -> Result<(), Box<dyn std::error::Error>> {
    let process = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        Ok(process) => process,
        Err(error)
            if error.code()
                == windows::core::HRESULT::from_components(1, 7, ERROR_INVALID_PARAMETER.0) =>
        {
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    let result = unsafe { WaitForSingleObject(process, 15000) };
    let _ = unsafe { CloseHandle(process) };
    if result != WAIT_OBJECT_0 {
        return Err("old host did not exit within 15 seconds; restart aborted".into());
    }
    Ok(())
}

fn restart_pid(args: &[String]) -> Result<Option<u32>, Box<dyn std::error::Error>> {
    if args.is_empty() {
        return Ok(None);
    }
    if args.len() != 2 || args[0] != "--restart" {
        return Err("expected --restart <old-host-pid>".into());
    }
    let pid: u32 = args[1].parse()?;
    if pid == 0 || pid == std::process::id() {
        return Err("invalid restart parent PID".into());
    }
    Ok(Some(pid))
}

pub(super) fn launch() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    std::process::Command::new(&exe)
        .arg("--restart")
        .arg(std::process::id().to_string())
        .current_dir(
            exe.parent()
                .ok_or_else(|| std::io::Error::other("no executable directory"))?,
        )
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{SignalFile, TestChild};

    #[test]
    fn restart_waits_for_actual_old_process_exit_without_terminating_it() {
        let signal = SignalFile::new("restart-parent");
        let mut owner = TestChild::spawn(
            "host::relaunch::tests::restart_parent_peer",
            &[("RIME_RESTART_SIGNAL", signal.path().to_str().unwrap())],
        );
        let pid: u32 = signal.wait_read().parse().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let waiter = std::thread::spawn(move || {
            send.send(wait_for_process(pid).map_err(|e| e.to_string()))
                .unwrap();
        });
        assert!(
            receive
                .recv_timeout(std::time::Duration::from_millis(50))
                .is_err()
        );
        owner.terminate();
        receive
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap()
            .unwrap();
        waiter.join().unwrap();
        assert!(restart_pid(&[]).unwrap().is_none());
        assert!(restart_pid(&["--restart".into(), "0".into()]).is_err());
        assert!(restart_pid(&["--restart".into(), std::process::id().to_string()]).is_err());
        assert!(restart_pid(&["--restart".into(), "wrong".into()]).is_err());
    }

    #[test]
    #[ignore = "isolated process used to validate restart waiting"]
    fn restart_parent_peer() {
        std::fs::write(
            std::env::var("RIME_RESTART_SIGNAL").unwrap(),
            std::process::id().to_string(),
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
}
