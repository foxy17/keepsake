//! Counts guest response bytes into the bandwidth meter.
//!
//! Bodies of known size are counted when the response is produced; streamed bodies (files,
//! zips) are counted chunk by chunk as they are polled, so a client that disconnects mid-zip
//! stops the count.

use std::sync::Arc;
use std::time::Instant;

use axum::body::{Body, HttpBody};
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use futures_util::TryStreamExt;
use pf_services::BandwidthMeter;

use crate::state::AppState;

/// Guest traffic: the guest page and API (`/e/...`) and the guest assets (`/_g/...`).
pub(crate) fn is_guest_path(path: &str) -> bool {
    path.starts_with("/e/") || path.starts_with("/s/") || path.starts_with("/_g/")
}

/// Wraps `body` so every byte that leaves through it is added to `meter`.
pub fn counted(body: Body, meter: Arc<BandwidthMeter>) -> Body {
    if let Some(len) = HttpBody::size_hint(&body).exact() {
        meter.add(len, Instant::now());
        return body;
    }
    Body::from_stream(body.into_data_stream().inspect_ok(move |chunk| {
        meter.add(chunk.len() as u64, Instant::now());
    }))
}

/// Middleware: counts the response bytes of guest paths.
pub async fn count_guest_bytes(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let guest = is_guest_path(req.uri().path());
    let resp = next.run(req).await;
    if !guest {
        return resp;
    }
    let (parts, body) = resp.into_parts();
    Response::from_parts(parts, counted(body, state.meter.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::body_bytes;
    use futures_util::stream;

    #[tokio::test]
    async fn counts_streamed_chunks_as_they_are_read() {
        let meter = BandwidthMeter::new();
        let chunks: Vec<Result<axum::body::Bytes, std::io::Error>> =
            vec![Ok("abc".into()), Ok("defgh".into())];
        let body = counted(Body::from_stream(stream::iter(chunks)), meter.clone());
        assert_eq!(meter.total(), 0, "nothing sent yet");
        let bytes = body_bytes(Response::new(body)).await;
        assert_eq!(bytes.len(), 8);
        assert_eq!(meter.total(), 8);
    }

    #[test]
    fn guest_paths() {
        assert!(is_guest_path("/e/x/api/photos"));
        assert!(is_guest_path("/_g/assets/app.js"));
        assert!(!is_guest_path("/admin/"));
        assert!(!is_guest_path("/e"));
    }
}
