//! Coalesce the file-watcher echo of a successful UI control-plane write.
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct ReloadEcho(Option<(Vec<u8>, Instant)>);

impl ReloadEcho {
    pub(crate) fn record(&mut self, contents: Option<Vec<u8>>, now: Instant) {
        self.0 = contents.map(|contents| (contents, now));
    }

    pub(crate) fn consume(&mut self, contents: Option<&[u8]>, now: Instant) -> bool {
        self.0.take().is_some_and(|(written, at)| {
            now.saturating_duration_since(at) < Duration::from_secs(5)
                && contents == Some(written.as_slice())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_recent_matching_echo_is_consumed_once() {
        let mut echo = ReloadEcho::default();
        let now = Instant::now();
        echo.record(Some(b"web".to_vec()), now);
        assert!(echo.consume(Some(b"web"), now));
        assert!(!echo.consume(Some(b"web"), now));
        echo.record(Some(b"web".to_vec()), now);
        assert!(!echo.consume(Some(b"edited"), now));
        assert!(!echo.consume(Some(b"web"), now));
        echo.record(Some(b"web".to_vec()), now);
        assert!(!echo.consume(None, now));
        echo.record(Some(b"web".to_vec()), now);
        assert!(!echo.consume(Some(b"web"), now + Duration::from_secs(5)));
        echo.record(None, now);
        assert!(!echo.consume(Some(b"web"), now));
    }
}
