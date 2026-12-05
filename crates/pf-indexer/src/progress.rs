//! Per-event progress counters and the processing rate.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use pf_core::api::{IndexState, IndexStatus};

/// The rate is measured over this trailing window.
pub(crate) const RATE_WINDOW: Duration = Duration::from_secs(30);

/// What a run has reported so far. `faces` and `errors` are not kept here: the status reads
/// them from the database.
#[derive(Debug)]
pub(crate) struct Progress {
    pub state: IndexState,
    pub total: u32,
    pub done: u32,
    pub message: Option<String>,
    /// When processing (the `Running` phase) began.
    started: Instant,
    /// Completion times within the last [`RATE_WINDOW`].
    recent: VecDeque<Instant>,
}

impl Progress {
    pub fn scanning(now: Instant) -> Self {
        Self {
            state: IndexState::Scanning,
            total: 0,
            done: 0,
            message: None,
            started: now,
            recent: VecDeque::new(),
        }
    }

    /// Scan finished: `done` files of `total` are already accounted for.
    pub fn running(&mut self, total: u32, done: u32, now: Instant) {
        self.state = IndexState::Running;
        self.total = total;
        self.done = done.min(total);
        self.started = now;
        self.recent.clear();
    }

    /// One more file accounted for (indexed or failed).
    pub fn file_done(&mut self, now: Instant) {
        self.done = (self.done + 1).min(self.total);
        self.recent.push_back(now);
        self.trim(now);
    }

    pub fn finish(&mut self, state: IndexState, message: Option<String>) {
        self.state = state;
        self.message = message;
        self.recent.clear();
    }

    /// Photos per second over the last 30 s (or since the run started, if sooner; at least 1 s).
    pub fn rate(&self, now: Instant) -> f32 {
        let window = RATE_WINDOW.min(now.saturating_duration_since(self.started));
        let window = window.max(Duration::from_secs(1));
        let cutoff = now.checked_sub(RATE_WINDOW);
        let n = self
            .recent
            .iter()
            .filter(|t| cutoff.is_none_or(|c| **t > c))
            .count();
        n as f32 / window.as_secs_f32()
    }

    pub fn snapshot(&self, faces: u32, errors: u32, now: Instant) -> IndexStatus {
        let (photos_per_sec, eta_secs) = if self.state == IndexState::Running {
            let rate = self.rate(now);
            let remaining = self.total.saturating_sub(self.done);
            let eta = (rate > 0.0).then(|| (remaining as f32 / rate).ceil() as u32);
            (rate, eta)
        } else {
            (0.0, None)
        };
        IndexStatus {
            state: self.state,
            total: self.total,
            done: self.done,
            faces,
            errors,
            photos_per_sec,
            eta_secs,
            message: self.message.clone(),
        }
    }

    fn trim(&mut self, now: Instant) {
        if let Some(cutoff) = now.checked_sub(RATE_WINDOW) {
            while self.recent.front().is_some_and(|t| *t <= cutoff) {
                self.recent.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_and_eta_use_the_trailing_window() {
        let t0 = Instant::now();
        let mut p = Progress::scanning(t0);
        p.running(100, 10, t0);
        // 20 photos in the first 10 s -> 2/s, 70 left -> 35 s.
        for i in 1..=20 {
            p.file_done(t0 + Duration::from_millis(500 * i));
        }
        let s = p.snapshot(5, 1, t0 + Duration::from_secs(10));
        assert_eq!((s.total, s.done, s.faces, s.errors), (100, 30, 5, 1));
        assert!(
            (s.photos_per_sec - 2.0).abs() < 1e-4,
            "{}",
            s.photos_per_sec
        );
        assert_eq!(s.eta_secs, Some(35));

        // 50 s later nothing new happened: everything fell out of the window.
        let s = p.snapshot(5, 1, t0 + Duration::from_secs(60));
        assert_eq!(s.photos_per_sec, 0.0);
        assert_eq!(s.eta_secs, None);
    }

    #[test]
    fn no_rate_unless_running() {
        let t0 = Instant::now();
        let mut p = Progress::scanning(t0);
        p.running(2, 0, t0);
        p.file_done(t0);
        p.finish(IndexState::Paused, None);
        let s = p.snapshot(0, 0, t0 + Duration::from_secs(1));
        assert_eq!(s.state, IndexState::Paused);
        assert_eq!((s.photos_per_sec, s.eta_secs), (0.0, None));
        assert_eq!(s.done, 1);
    }
}
