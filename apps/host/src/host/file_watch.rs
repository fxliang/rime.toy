//! Polling file watcher that never runs application callbacks on its worker.
//! The UI/deployer thread drains events explicitly; shutdown is interruptible.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{io, sync::mpsc::TryRecvError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChanged(pub PathBuf);

enum Command {
    Stop,
}

pub struct FileWatcher {
    events: Receiver<FileChanged>,
    commands: Sender<Command>,
    worker: Option<JoinHandle<()>>,
}

impl FileWatcher {
    pub fn new(paths: impl IntoIterator<Item = PathBuf>, interval: Duration) -> io::Result<Self> {
        let paths: Vec<_> = paths.into_iter().collect();
        let initial: HashMap<PathBuf, Option<Snapshot>> = paths
            .iter()
            .map(|path| (path.clone(), snapshot(path)))
            .collect();
        let (event_tx, events) = mpsc::channel();
        let (commands, command_rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("rime-toy-file-watch".into())
            .spawn(move || {
                let mut snapshots = initial;
                loop {
                    match command_rx.recv_timeout(interval) {
                        Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                    for (path, old) in &mut snapshots {
                        let new = snapshot(path);
                        if new != *old {
                            *old = new;
                            // Receiver disappearing is a normal shutdown condition.
                            if event_tx.send(FileChanged(path.clone())).is_err() {
                                return;
                            }
                        }
                    }
                }
            })?;
        Ok(Self {
            events,
            commands,
            worker: Some(worker),
        })
    }

    pub fn try_recv(&self) -> Result<Option<FileChanged>, TryRecvError> {
        match self.events.try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(error @ TryRecvError::Disconnected) => Err(error),
        }
    }

    pub fn replace_paths(
        &mut self,
        paths: impl IntoIterator<Item = PathBuf>,
        interval: Duration,
    ) -> io::Result<()> {
        *self = Self::new(paths, interval)?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    modified: Option<std::time::SystemTime>,
    len: u64,
}

fn snapshot(path: &Path) -> Option<Snapshot> {
    let metadata = std::fs::metadata(path).ok()?;
    Some(Snapshot {
        modified: metadata.modified().ok(),
        len: metadata.len(),
    })
}

impl Drop for FileWatcher {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn replacing_watch_list_observes_new_paths_and_drops_old_queue() {
        let dir = std::env::temp_dir().join(format!(
            "rime-watch-replace-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let old = dir.join("old.toml");
        let new = dir.join("new.toml");
        fs::write(&old, "").unwrap();
        fs::write(&new, "").unwrap();
        let mut watcher = FileWatcher::new([old.clone()], Duration::from_millis(10)).unwrap();
        watcher
            .replace_paths([new.clone()], Duration::from_millis(10))
            .unwrap();
        fs::write(&old, "old changed").unwrap();
        fs::write(&new, "new changed").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(change) = watcher.try_recv().unwrap() {
                assert_eq!(change.0, new);
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "new path was not watched"
            );
            thread::sleep(Duration::from_millis(5));
        }
        drop(watcher);
        fs::remove_file(old).unwrap();
        fs::remove_file(new).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn emits_changes_and_stops_without_waiting_for_poll_period() {
        let dir = std::env::temp_dir().join(format!("rime-toy-watch-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("watched.txt");
        fs::write(&file, "before").unwrap();
        let watcher = FileWatcher::new([file.clone()], Duration::from_millis(20)).unwrap();
        fs::write(&file, "after with changed length").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let changed = loop {
            if let Ok(Some(event)) = watcher.try_recv() {
                break Some(event);
            }
            if std::time::Instant::now() >= deadline {
                break None;
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(changed, Some(FileChanged(file)));
        drop(watcher);
        let _ = fs::remove_dir_all(dir);
    }
}
