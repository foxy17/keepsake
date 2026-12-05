//! `InferenceGate`: selfie jobs pre-empt indexing.
//!
//! A selfie job holds a `SelfieGuard` while it runs; the indexer calls `wait_idle` before each
//! inference call so it yields to pending selfies.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::Notify;

#[derive(Debug, Default)]
pub struct InferenceGate {
    pending: AtomicUsize,
    idle: Notify,
}

impl InferenceGate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// `pending += 1`; dropping the guard does `pending -= 1` and wakes waiters when it reaches 0.
    pub fn selfie_guard(self: &Arc<Self>) -> SelfieGuard {
        self.pending.fetch_add(1, Ordering::SeqCst);
        SelfieGuard {
            gate: Arc::clone(self),
        }
    }

    pub fn pending(&self) -> usize {
        self.pending.load(Ordering::SeqCst)
    }

    /// Resolves when `pending == 0`.
    pub async fn wait_idle(&self) {
        loop {
            let notified = self.idle.notified();
            tokio::pin!(notified);
            // Register before checking so a wake between the check and the await is not lost.
            notified.as_mut().enable();
            if self.pending() == 0 {
                return;
            }
            notified.await;
        }
    }
}

/// Held by a running selfie job. See [`InferenceGate::selfie_guard`].
#[derive(Debug)]
#[must_use = "the selfie only pre-empts indexing while the guard is alive"]
pub struct SelfieGuard {
    gate: Arc<InferenceGate>,
}

impl Drop for SelfieGuard {
    fn drop(&mut self) {
        if self.gate.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.gate.idle.notify_waiters();
        }
    }
}
