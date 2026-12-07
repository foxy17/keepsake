//! Guest uploads in flight: the server-wide and per-guest slots (`UPLOADS_IN_FLIGHT_MAX`, one
//! per guest). Filled by a later task.

use std::sync::Arc;

/// Admits guest uploads while they are being received.
#[derive(Debug)]
pub struct UploadGate;

impl UploadGate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self)
    }
}
