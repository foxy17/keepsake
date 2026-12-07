//! Grouping an event's faces into people and people into families, with no I/O. The thresholds
//! live in `pf_core::config`. Filled by later tasks; everything public is re-exported at the
//! crate root.

pub mod cluster;
pub mod families;
pub mod knn;
pub mod pins;
pub mod suggest;

// The modules are filled by later tasks; their re-exports are already in place.
#[allow(unused_imports)]
pub use cluster::*;
#[allow(unused_imports)]
pub use families::*;
#[allow(unused_imports)]
pub use knn::*;
#[allow(unused_imports)]
pub use pins::*;
#[allow(unused_imports)]
pub use suggest::*;

/// A person's id: `persons.id` in the store.
pub type PersonKey = i64;
