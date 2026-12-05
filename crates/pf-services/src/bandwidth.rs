//! Outgoing bandwidth meter.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// `bps` averages over this many seconds.
const AVG_WINDOW_SECS: u64 = 5;
const AVG_WINDOW: Duration = Duration::from_secs(AVG_WINDOW_SECS);
/// Adds closer together than this share one bucket.
const BUCKET: Duration = Duration::from_millis(250);

struct Inner {
    /// (bucket start, bytes), oldest first.
    buckets: VecDeque<(Instant, u64)>,
    total: u64,
}

impl Inner {
    fn prune(&mut self, now: Instant) {
        while let Some(&(t, _)) = self.buckets.front() {
            if now.saturating_duration_since(t) >= AVG_WINDOW {
                self.buckets.pop_front();
            } else {
                break;
            }
        }
    }
}

/// Counts bytes sent: a 5-second moving average and a running total.
pub struct BandwidthMeter {
    inner: Mutex<Inner>,
}

impl BandwidthMeter {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner {
                buckets: VecDeque::new(),
                total: 0,
            }),
        })
    }

    pub fn add(&self, bytes: u64, now: Instant) {
        let mut inner = self.inner.lock();
        inner.total = inner.total.saturating_add(bytes);
        inner.prune(now);
        match inner.buckets.back_mut() {
            Some((t, b)) if now.saturating_duration_since(*t) < BUCKET => {
                *b = b.saturating_add(bytes);
            }
            _ => inner.buckets.push_back((now, bytes)),
        }
    }

    /// Bytes per second, averaged over the last 5 seconds.
    pub fn bps(&self, now: Instant) -> u64 {
        let mut inner = self.inner.lock();
        inner.prune(now);
        let sum: u64 = inner.buckets.iter().map(|&(_, b)| b).sum();
        sum / AVG_WINDOW_SECS
    }

    /// All bytes added since the meter was created.
    pub fn total(&self) -> u64 {
        self.inner.lock().total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bps_averages_last_five_seconds() {
        let m = BandwidthMeter::new();
        let t0 = Instant::now();
        m.add(5_000, t0);
        assert_eq!(m.bps(t0 + Duration::from_secs(1)), 1_000);
        assert_eq!(m.bps(t0 + Duration::from_secs(6)), 0);
    }

    #[test]
    fn many_small_adds_are_summed() {
        let m = BandwidthMeter::new();
        let t0 = Instant::now();
        for i in 0..100u64 {
            m.add(100, t0 + Duration::from_millis(i * 40));
        }
        assert_eq!(m.bps(t0 + Duration::from_secs(4)), 10_000 / 5);
    }

    #[test]
    fn total_counts_everything() {
        let m = BandwidthMeter::new();
        let t0 = Instant::now();
        assert_eq!(m.total(), 0);
        m.add(10, t0);
        m.add(20, t0 + Duration::from_secs(100));
        assert_eq!(m.bps(t0 + Duration::from_secs(200)), 0);
        assert_eq!(m.total(), 30);
    }
}
