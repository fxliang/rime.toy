//! Deferred engine-data changes; changes during maintenance form the next batch.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Pending(BTreeMap<PathBuf, Instant>);
impl Pending {
    pub fn changed(&mut self, path: PathBuf, now: Instant) {
        self.0.insert(path, now);
    }
    pub fn ready(&mut self, watched: &[PathBuf], busy: bool, enabled: bool, now: Instant) -> bool {
        self.0.retain(|path, _| watched.contains(path));
        !busy
            && enabled
            && !self.0.is_empty()
            && self
                .0
                .values()
                .all(|last| now.saturating_duration_since(*last) >= Duration::from_millis(300))
    }
    pub fn started(&mut self) {
        self.0.clear();
    }
}

pub(super) fn is_engine_file(path: &Path, host: &Path, ui: &Path) -> bool {
    path != host && path != ui
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_coalesce_defer_during_maintenance_and_removing_watch_cancels_pending() {
        let mut pending = Pending::default();
        let now = Instant::now();
        let path = PathBuf::from("schema.yaml");
        pending.changed(path.clone(), now);
        assert!(!pending.ready(&[path.clone()], false, true, now));
        let later = now + Duration::from_secs(1);
        assert!(!pending.ready(&[path.clone()], true, true, later));
        assert!(!pending.ready(&[path.clone()], false, false, later));
        assert!(pending.ready(&[path.clone()], false, true, later));
        pending.started();
        assert!(!pending.ready(&[path.clone()], false, true, later));
        pending.changed(path.clone(), later);
        assert!(!pending.ready(&[], false, true, later + Duration::from_secs(1)));
        assert!(!pending.ready(&[path], false, true, later + Duration::from_secs(1)));
        assert!(!is_engine_file(
            Path::new("host.toml"),
            Path::new("host.toml"),
            Path::new("ui.toml")
        ));
    }
}
