//! axum web server: guest and admin APIs plus embedded front ends.
//!
//! Two listeners share one [`AppState`]: the local one (admin + guest) and the public one
//! (guest only; the tunnel target). See [`router::build_router`] and [`router::run`].

pub mod admin;
pub mod assets;
pub mod auth;
pub mod client;
pub mod config;
pub mod counting;
pub mod error;
pub mod expiry;
pub mod faces;
pub mod guest;
pub mod guest_mem;
pub mod inflight;
pub mod models_task;
pub mod router;
#[cfg(windows)]
mod startup;
pub mod state;
#[cfg(test)]
pub mod testing;
pub mod uploads;

pub use auth::{AdminSession, GuestSession};
pub use client::ClientInfo;
pub use config::{ServerConfig, Surface};
pub use error::{ApiError, ApiResult, db, now};
pub use guest_mem::GuestMemory;
pub use models_task::ModelsTracker;
pub use router::{build_router, run};
pub use state::AppState;
pub use uploads::UploadGate;
