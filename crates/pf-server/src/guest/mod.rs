//! Guest API, mounted at `/e/{slug}/api` on both listeners. Owned by Task 16.

use axum::Router;

use crate::state::AppState;

/// Every row of the Guest HTTP table. Empty until Task 16.
pub fn router() -> Router<AppState> {
    Router::new()
}
