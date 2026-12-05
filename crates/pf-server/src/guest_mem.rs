//! Per-guest state that lives only in process memory: the selfie embedding and the set of
//! photos the guest may open. Nothing here is ever written to disk; a restart forgets it all.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use pf_core::types::{GuestId, PhotoId};

#[derive(Default)]
struct Entry {
    selfie: Option<Arc<Vec<f32>>>,
    allowed: Option<Arc<HashSet<PhotoId>>>,
}

/// Selfie embeddings and allowed-photo sets, keyed by guest.
#[derive(Default)]
pub struct GuestMemory {
    guests: Mutex<HashMap<GuestId, Entry>>,
}

impl GuestMemory {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<GuestId, Entry>> {
        self.guests.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Replaces the guest's selfie embedding.
    pub fn set_selfie(&self, g: GuestId, embedding: Vec<f32>) {
        self.lock().entry(g).or_default().selfie = Some(Arc::new(embedding));
    }

    pub fn selfie(&self, g: GuestId) -> Option<Arc<Vec<f32>>> {
        self.lock().get(&g).and_then(|e| e.selfie.clone())
    }

    /// Replaces the set of photos the guest may open (used when "All photos" is off).
    pub fn set_allowed(&self, g: GuestId, ids: HashSet<PhotoId>) {
        self.lock().entry(g).or_default().allowed = Some(Arc::new(ids));
    }

    /// False when the guest has no allowed set yet.
    pub fn allowed(&self, g: GuestId, photo: PhotoId) -> bool {
        self.lock()
            .get(&g)
            .and_then(|e| e.allowed.as_ref())
            .is_some_and(|ids| ids.contains(&photo))
    }

    /// Drops everything held for the guest (revoked session).
    pub fn forget(&self, g: GuestId) {
        self.lock().remove(&g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_memory_is_per_guest() {
        let mem = GuestMemory::default();
        mem.set_selfie(1, vec![1.0, 0.0]);
        mem.set_allowed(1, HashSet::from([10, 11]));
        mem.set_selfie(2, vec![0.0, 1.0]);

        assert_eq!(*mem.selfie(1).unwrap(), vec![1.0, 0.0]);
        assert_eq!(*mem.selfie(2).unwrap(), vec![0.0, 1.0]);
        assert!(mem.selfie(3).is_none());
        assert!(mem.allowed(1, 10) && mem.allowed(1, 11));
        assert!(!mem.allowed(1, 12));
        assert!(!mem.allowed(2, 10), "guest 2 has no allowed set");

        // Replacing is per guest.
        mem.set_selfie(1, vec![0.5, 0.5]);
        mem.set_allowed(1, HashSet::from([12]));
        assert_eq!(*mem.selfie(1).unwrap(), vec![0.5, 0.5]);
        assert!(mem.allowed(1, 12) && !mem.allowed(1, 10));
        assert_eq!(*mem.selfie(2).unwrap(), vec![0.0, 1.0]);

        mem.forget(1);
        assert!(mem.selfie(1).is_none());
        assert!(!mem.allowed(1, 12));
        assert!(mem.selfie(2).is_some());
    }
}
