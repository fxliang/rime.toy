//! Named-object ownership used by the host's single-instance gate.
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::PCWSTR;

pub struct SingleInstance(HANDLE);

impl SingleInstance {
    /// Keeps the named object alive, rather than acquiring a thread-owned lock.
    /// The check and creation are atomic across processes.
    pub fn acquire(name: &str) -> windows::core::Result<Option<Self>> {
        let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr()))? };
        let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let instance = Self(handle);
        Ok((!exists).then_some(instance))
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(feature = "librime")]
pub(super) fn deployer_gate() -> std::io::Result<SingleInstance> {
    SingleInstance::acquire("WeaselDeployerExclusiveMutex")
        .map_err(std::io::Error::other)?
        .ok_or_else(|| {
            std::io::Error::other("another Rime/Weasel deployer owns WeaselDeployerExclusiveMutex")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestChild;

    #[test]
    fn duplicate_process_is_rejected_and_normal_exit_releases_instance() {
        let name = format!("Local\\rime.toy.test.instance.{}", std::process::id());
        let owner = SingleInstance::acquire(&name).unwrap().unwrap();
        let mut duplicate = TestChild::spawn(
            "host::instance::tests::instance_peer",
            &[
                ("RIME_TEST_INSTANCE", name.as_str()),
                ("RIME_TEST_EXPECT_OWNER", "no"),
            ],
        );
        duplicate.wait_success();
        drop(owner);
        let mut successor = TestChild::spawn(
            "host::instance::tests::instance_peer",
            &[
                ("RIME_TEST_INSTANCE", name.as_str()),
                ("RIME_TEST_EXPECT_OWNER", "yes"),
            ],
        );
        successor.wait_success();
        assert!(SingleInstance::acquire(&name).unwrap().is_some());
    }

    #[test]
    fn terminating_owner_releases_instance() {
        let signal = crate::test_support::SignalFile::new("mutex-owner");
        let name = format!(
            "Local\\rime.toy.test.aborted-instance.{}",
            std::process::id()
        );
        let mut owner = TestChild::spawn(
            "host::instance::tests::instance_peer",
            &[
                ("RIME_TEST_INSTANCE", &name),
                ("RIME_TEST_EXPECT_OWNER", "yes"),
                ("RIME_TEST_READY", signal.path().to_str().unwrap()),
            ],
        );
        signal.wait_read();
        assert!(SingleInstance::acquire(&name).unwrap().is_none());
        owner.terminate();
        assert!(SingleInstance::acquire(&name).unwrap().is_some());
    }

    #[test]
    #[ignore = "isolated single-instance subprocess fixture"]
    fn instance_peer() {
        let name = std::env::var("RIME_TEST_INSTANCE").unwrap();
        let instance = SingleInstance::acquire(&name).unwrap();
        assert_eq!(
            instance.is_some(),
            std::env::var("RIME_TEST_EXPECT_OWNER").unwrap() == "yes"
        );
        if let Ok(path) = std::env::var("RIME_TEST_READY") {
            std::fs::write(path, "ready").unwrap();
            std::thread::sleep(std::time::Duration::from_secs(30));
        }
        drop(instance);
    }
}
