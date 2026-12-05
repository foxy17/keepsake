//! Process-wide map from event to its loaded face index.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::RwLock;
use pf_core::types::EventId;

use crate::index::EventIndex;

/// Loaded indexes, one per event. Each index has its own lock so searches on
/// different events never contend.
#[derive(Default)]
pub struct SearchRegistry {
    events: RwLock<HashMap<EventId, Arc<RwLock<EventIndex>>>>,
}

impl SearchRegistry {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn get(&self, event: EventId) -> Option<Arc<RwLock<EventIndex>>> {
        self.events.read().get(&event).cloned()
    }

    /// Stores `index` for `event` unless one is already loaded; returns the stored entry
    /// (the existing one wins, so concurrent loaders all end up sharing one index).
    pub fn insert(&self, event: EventId, index: EventIndex) -> Arc<RwLock<EventIndex>> {
        self.events
            .write()
            .entry(event)
            .or_insert_with(|| Arc::new(RwLock::new(index)))
            .clone()
    }

    pub fn remove(&self, event: EventId) {
        self.events.write().remove(&event);
    }
}
