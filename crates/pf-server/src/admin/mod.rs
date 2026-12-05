//! Admin API, mounted at `/admin/api` (on the public listener only while `expose_admin` is on).
//! Owned by Task 17.

use axum::Router;

use crate::state::AppState;

/// Every row of the Admin HTTP table. Empty until Task 17.
pub fn router() -> Router<AppState> {
    Router::new()
}
