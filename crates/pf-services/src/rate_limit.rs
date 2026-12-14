//! Sliding-window rate limiter keyed by string.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// How often (at most) stale keys are swept out of the map.
const SWEEP_EVERY: Duration = Duration::from_secs(60);

struct Bucket {
    /// Times of counted hits, oldest first.
    hits: VecDeque<Instant>,
    /// Window of the most recent call, used to decide when the key is stale.
    window: Duration,
}

impl Bucket {
    fn prune(&mut self, window: Duration, now: Instant) {
        self.window = window;
        while let Some(&t) = self.hits.front() {
            if now.saturating_duration_since(t) >= window {
                self.hits.pop_front();
            } else {
                break;
            }
        }
    }

    /// `Some(retry_after_secs)` when `limit` hits are already inside the window.
    fn over(&self, limit: u32, window: Duration, now: Instant) -> Option<u32> {
        if self.hits.len() < limit as usize {
            return None;
        }
        // A slot frees up when the hit `limit` places from the newest expires.
        // (`limit == 0` never frees up; report a full window.)
        let expires = match self.hits.len().checked_sub(limit as usize) {
            Some(i) if limit > 0 => self.hits[i] + window,
            _ => now + window,
        };
        let wait = expires.saturating_duration_since(now);
        let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
        Some(secs.clamp(1, u64::from(u32::MAX)) as u32)
    }
}

struct Inner {
    keys: HashMap<String, Bucket>,
    last_sweep: Option<Instant>,
}

impl Inner {
    fn sweep(&mut self, now: Instant) {
        if let Some(last) = self.last_sweep
            && now.saturating_duration_since(last) < SWEEP_EVERY
        {
            return;
        }
        self.last_sweep = Some(now);
        self.keys.retain(|_, b| {
            b.hits
                .back()
                .is_some_and(|&t| now.saturating_duration_since(t) < b.window)
        });
    }
}

/// Sliding-window limiter: at most `limit` counted hits per key in any `window`.
///
/// Only accepted hits are counted: a call to [`RateLimiter::hit`] that is refused does not
/// push the window further out, so a blocked client gets in again `window` after its
/// oldest counted hit.
pub struct RateLimiter {
    inner: Mutex<Inner>,
}

impl RateLimiter {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner {
                keys: HashMap::new(),
                last_sweep: None,
            }),
        })
    }

    /// Counts this call against `key`. `Err(retry_after_secs)` once the key is over `limit`.
    pub fn hit(&self, key: &str, limit: u32, window: Duration, now: Instant) -> Result<(), u32> {
        let mut inner = self.inner.lock();
        inner.sweep(now);
        let bucket = inner.keys.entry(key.to_owned()).or_insert_with(|| Bucket {
            hits: VecDeque::new(),
            window,
        });
        bucket.prune(window, now);
        if let Some(retry) = bucket.over(limit, window, now) {
            return Err(retry);
        }
        bucket.hits.push_back(now);
        Ok(())
    }

    /// `Some(retry_after_secs)` when `key` is over `limit`; does not count this call.
    pub fn blocked(&self, key: &str, limit: u32, window: Duration, now: Instant) -> Option<u32> {
        let mut inner = self.inner.lock();
        let bucket = inner.keys.get_mut(key)?;
        bucket.prune(window, now);
        bucket.over(limit, window, now)
    }

    pub fn clear(&self, key: &str) {
        self.inner.lock().keys.remove(key);
    }

    #[cfg(test)]
    fn key_count(&self) -> usize {
        self.inner.lock().keys.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn allows_up_to_limit_then_blocks_with_retry_after() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for _ in 0..3 {
            assert_eq!(rl.hit("k", 3, MIN, t0), Ok(()));
        }
        let r = rl.hit("k", 3, MIN, t0).unwrap_err();
        assert!(r > 0 && r <= 60, "retry_after {r}");
        assert_eq!(rl.blocked("k", 3, MIN, t0), Some(r));
    }

    #[test]
    fn retry_after_shrinks_as_the_window_slides() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        rl.hit("k", 1, MIN, t0).unwrap();
        assert_eq!(
            rl.blocked("k", 1, MIN, t0 + Duration::from_secs(20)),
            Some(40)
        );
    }

    #[test]
    fn window_slides() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for _ in 0..3 {
            rl.hit("k", 3, MIN, t0).unwrap();
        }
        assert!(rl.hit("k", 3, MIN, t0).is_err());
        let later = t0 + Duration::from_secs(61);
        assert_eq!(rl.blocked("k", 3, MIN, later), None);
        assert_eq!(rl.hit("k", 3, MIN, later), Ok(()));
    }

    #[test]
    fn blocked_does_not_count() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for _ in 0..100 {
            assert_eq!(rl.blocked("k", 3, MIN, t0), None);
        }
        for _ in 0..3 {
            assert_eq!(rl.hit("k", 3, MIN, t0), Ok(()));
        }
    }

    #[test]
    fn keys_are_independent() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for _ in 0..3 {
            rl.hit("a", 3, MIN, t0).unwrap();
        }
        assert!(rl.hit("a", 3, MIN, t0).is_err());
        assert!(rl.blocked("a", 3, MIN, t0).is_some());
        assert_eq!(rl.blocked("b", 3, MIN, t0), None);
        assert_eq!(rl.hit("b", 3, MIN, t0), Ok(()));
    }

    #[test]
    fn zero_limit_always_blocks() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        assert_eq!(rl.hit("k", 0, MIN, t0), Err(60));
        assert_eq!(rl.hit("k", 0, MIN, t0), Err(60));
    }

    #[test]
    fn stale_keys_are_swept() {
        let rl = RateLimiter::new();
        let t0 = Instant::now();
        for i in 0..50 {
            rl.hit(&format!("k{i}"), 3, MIN, t0).unwrap();
        }
        rl.hit("fresh", 3, MIN, t0 + Duration::from_secs(3600))
            .unwrap();
        assert_eq!(rl.key_count(), 1);
    }
}
