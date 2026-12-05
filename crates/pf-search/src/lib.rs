//! In-memory per-event face index and cosine search.

mod index;
mod registry;

pub use index::{EventIndex, PhotoMatch};
pub use registry::SearchRegistry;
