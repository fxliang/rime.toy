//! UI restart budget driven by an explicit clock for deterministic tests.
use std::time::{Duration, Instant};

pub struct RestartPolicy {
    attempts: u32,
    last_start: Instant,
}

impl RestartPolicy {
    pub fn new(now: Instant) -> Self {
        Self {
            attempts: 0,
            last_start: now,
        }
    }

    /// Reserve a restart attempt before spawning, including failed spawns.
    /// Manual restart also permits replacement of a still-running UI.
    pub fn request(&mut self, now: Instant, running: bool, manual: bool) -> bool {
        if running && now.duration_since(self.last_start) >= Duration::from_secs(30) {
            self.attempts = 0;
        }
        if manual {
            self.attempts = 0;
        } else if running
            || now.duration_since(self.last_start) < Duration::from_secs(3)
            || self.attempts >= 3
        {
            return false;
        }
        self.attempts += 1;
        self.last_start = now;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_loop_has_three_attempts_and_minimum_delay_even_when_spawn_fails() {
        let start = Instant::now();
        let mut policy = RestartPolicy::new(start);
        for attempt in 1..=3 {
            let deadline = start + Duration::from_secs(attempt * 3);
            assert!(!policy.request(deadline - Duration::from_millis(1), false, false));
            assert!(policy.request(deadline, false, false));
        }
        assert!(!policy.request(start + Duration::from_secs(300), false, false));
    }

    #[test]
    fn running_ui_is_not_restarted_and_stable_run_restores_budget_at_thirty_seconds() {
        let start = Instant::now();
        let mut policy = RestartPolicy::new(start);
        for seconds in [3, 6, 9] {
            assert!(policy.request(start + Duration::from_secs(seconds), false, false));
        }
        assert!(!policy.request(start + Duration::from_secs(38), true, false));
        assert!(!policy.request(start + Duration::from_secs(38), false, false));
        assert!(!policy.request(start + Duration::from_secs(39), true, false));
        assert!(policy.request(start + Duration::from_secs(40), false, false));
    }

    #[test]
    fn manual_restart_bypasses_cooldown_and_budget_and_replaces_running_ui() {
        let start = Instant::now();
        let mut policy = RestartPolicy::new(start);
        for seconds in [3, 6, 9] {
            assert!(policy.request(start + Duration::from_secs(seconds), false, false));
        }
        assert!(policy.request(start + Duration::from_secs(10), true, true));
        assert!(!policy.request(start + Duration::from_secs(12), false, false));
        assert!(policy.request(start + Duration::from_secs(13), false, false));
        assert!(policy.request(start + Duration::from_secs(16), false, false));
        assert!(!policy.request(start + Duration::from_secs(19), false, false));
    }
}
