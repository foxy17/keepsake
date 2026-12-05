//! The two front ends, embedded with `rust-embed`: guest (`web/guest/dist`, served at `/_g/`
//! and `/e/{slug}/`) and admin (`web/admin/dist`, served at `/admin/`). Test builds embed
//! `tests-fixtures/dist` for both so tests do not depend on a web build.

use axum::body::Body;
use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rust_embed::{EmbeddedFile, RustEmbed};

use crate::error::ApiError;

#[cfg(not(test))]
#[derive(RustEmbed)]
#[folder = "../../web/guest/dist"]
struct GuestDist;

#[cfg(not(test))]
#[derive(RustEmbed)]
#[folder = "../../web/admin/dist"]
struct AdminDist;

#[cfg(test)]
#[derive(RustEmbed)]
#[folder = "tests-fixtures/dist"]
struct GuestDist;

#[cfg(test)]
#[derive(RustEmbed)]
#[folder = "tests-fixtures/dist"]
struct AdminDist;

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const NOT_BUILT: &str = "The photofinder web front end has not been built.\n\
Run `npm --prefix web install` once, then `npm --prefix web run build`, and rebuild photofinder.\n";

/// Hashed build output under `assets/` never changes; everything else is revalidated.
fn cache_control(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        IMMUTABLE
    } else {
        "no-cache"
    }
}

/// Relative, no `..`, no backslashes, not empty.
fn safe_asset_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && !path.starts_with('/')
        && path
            .split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

fn file_response(path: &str, file: EmbeddedFile) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let content_type = if mime.type_() == mime_guess::mime::TEXT
        || mime.essence_str() == "application/javascript"
    {
        format!("{}; charset=utf-8", mime.essence_str())
    } else {
        mime.essence_str().to_string()
    };
    let mut resp = Body::from(file.data).into_response();
    let headers = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&content_type) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control(path)),
    );
    resp
}

/// `index.html`, or 503 with a build hint when the front end was not built.
fn index_response(file: Option<EmbeddedFile>) -> Response {
    match file {
        Some(f) => file_response("index.html", f),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            NOT_BUILT,
        )
            .into_response(),
    }
}

fn asset_response(path: &str, file: Option<EmbeddedFile>) -> Response {
    match file {
        Some(f) if safe_asset_path(path) => file_response(path, f),
        _ => ApiError::not_found().into_response(),
    }
}

/// `GET /e/{slug}/`: the guest page, for any slug (the page asks the API about the event).
pub async fn guest_index() -> Response {
    index_response(GuestDist::get("index.html"))
}

/// `GET /_g/{*path}`.
pub async fn guest_asset(Path(path): Path<String>) -> Response {
    let file = safe_asset_path(&path)
        .then(|| GuestDist::get(&path))
        .flatten();
    asset_response(&path, file)
}

/// `GET /admin/`.
pub async fn admin_index() -> Response {
    index_response(AdminDist::get("index.html"))
}

/// `GET /admin/assets/{*path}`.
pub async fn admin_asset(Path(path): Path<String>) -> Response {
    let path = format!("assets/{path}");
    let file = safe_asset_path(&path)
        .then(|| AdminDist::get(&path))
        .flatten();
    asset_response(&path, file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::body_bytes;

    #[tokio::test]
    async fn missing_index_is_503_with_build_hint() {
        let resp = index_response(None);
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            resp.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/plain")
        );
        let body = body_bytes(resp).await;
        assert!(String::from_utf8_lossy(&body).contains("npm --prefix web run build"));
    }

    #[test]
    fn cache_policy_by_path() {
        assert_eq!(cache_control("index.html"), "no-cache");
        assert_eq!(
            cache_control("assets/index-abc123.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(cache_control("favicon.svg"), "no-cache");
    }

    #[test]
    fn rejects_traversal() {
        assert!(safe_asset_path("assets/app.js"));
        assert!(!safe_asset_path("../Cargo.toml"));
        assert!(!safe_asset_path("assets/../../x"));
        assert!(!safe_asset_path("assets\\..\\x"));
        assert!(!safe_asset_path(""));
    }
}
