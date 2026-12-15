//! The two front ends, embedded with `rust-embed`: guest (`web/guest/dist`, served at `/_g/`
//! and `/e/{slug}/`) and admin (`web/admin/dist`, served at `/admin/`). Test builds embed
//! `tests-fixtures/dist` for both so tests do not depend on a web build.

use axum::body::Body;
use axum::extract::{OriginalUri, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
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

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub async fn guest_index(
    State(state): State<crate::state::AppState>,
    Path(slug): Path<String>,
    OriginalUri(uri): OriginalUri,
    client: crate::client::ClientInfo,
    headers: HeaderMap,
) -> Response {
    let mut file = GuestDist::get("index.html");
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<axum::http::uri::Authority>().ok());
    let folder = uri.path().starts_with("/s/");
    if let (Some(html), Some(host)) = (&mut file, host)
        && !host.as_str().contains('@')
        && let Ok((name, event, photo)) = crate::guest::public_cover(&state, slug, folder).await
        && let (_, preview) = pf_indexer::cache_paths(&state.cache_dir(), event, photo)
        && tokio::fs::metadata(preview)
            .await
            .is_ok_and(|m| m.is_file() && m.len() > 0)
    {
        let scheme = if client.https { "https" } else { "http" };
        let path = uri.path().trim_end_matches('/');
        let image = if folder { "banner.jpg" } else { "cover" };
        let image = escape(&format!("{scheme}://{host}{path}/api/{image}?v={photo}"));
        let name = escape(&name);
        let tags = format!(
            r#"<meta property="og:type" content="website">
<meta property="og:title" content="{name}">
<meta property="og:description" content="Open the photo gallery on Keepsake.">
<meta property="og:image" content="{image}">
<meta property="og:image:type" content="image/jpeg">
<meta property="og:image:alt" content="{name} event cover">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="{name}">
<meta name="twitter:image" content="{image}">"#
        );
        let page = String::from_utf8_lossy(&html.data);
        html.data = page
            .replacen("</head>", &format!("{tags}</head>"), 1)
            .into_bytes()
            .into();
    }
    index_response(file)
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
    async fn link_previews_use_only_the_public_banner_and_follow_revocation() {
        use crate::testing::{SeedPhoto, call, test_app};
        use axum::http::Request;
        use pf_core::api::{EventStatus, ShareFolderChange};
        use pf_store::EventUpdate;

        let app = test_app().await;
        let ev = app.seed_event("Album", "private", &[]).await;
        let photo = |rel_path| {
            app.seed_photo(
                &ev,
                SeedPhoto {
                    rel_path,
                    left: [255, 0, 0],
                    right: [0, 255, 0],
                },
                false,
            )
        };
        let cover = photo("cover.png");
        let other = photo("other.png");
        let store = &app.state.store;
        let get = |path: &str| {
            call(
                &app.public,
                Request::get(path)
                    .header(header::HOST, "photos.example.org")
                    .header("x-forwarded-proto", "https")
                    .body(Body::empty())
                    .unwrap(),
            )
        };
        let page = |path: &str| {
            let response = get(path);
            async move {
                let response = response.await;
                assert_eq!(response.status(), StatusCode::OK);
                assert!(!response.headers().contains_key(header::SET_COOKIE));
                String::from_utf8(body_bytes(response).await.to_vec()).unwrap()
            }
        };
        assert!(!page("/e/album/").await.contains("og:image"));
        store
            .update_event(
                ev.id,
                EventUpdate {
                    name: Some(r#"Sam & Lee"><script>"#.into()),
                    cover_photo_id: Some(Some(cover)),
                    ..Default::default()
                },
            )
            .unwrap();
        let folder = store
            .edit_share_folder(
                ev.id,
                ShareFolderChange::Create {
                    name: "Private group".into(),
                    ids: vec![other],
                },
                "invite",
            )
            .unwrap();
        for (path, image) in [
            ("/e/album/", "/e/album/api/cover"),
            ("/e/album/?k=personal-token", "/e/album/api/cover"),
            ("/s/invite", "/s/invite/api/banner.jpg"),
            ("/s/invite/", "/s/invite/api/banner.jpg"),
        ] {
            let html = page(path).await;
            assert!(html.contains("Sam &amp; Lee&quot;&gt;&lt;script&gt;"));
            assert!(!html.contains("personal-token") && !html.contains("Private group"));
            assert!(html.contains(&format!(
                r#"property="og:image" content="https://photos.example.org{image}?v={cover}""#
            )));
            assert!(html.contains("summary_large_image"));
            let response = get(image).await;
            assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
            assert_eq!(
                body_bytes(response).await,
                body_bytes(get("/e/album/api/cover").await).await
            );
        }
        store
            .edit_share_folder(ev.id, ShareFolderChange::Revoke { id: folder[0].id }, "")
            .unwrap();
        assert!(!page("/s/invite/").await.contains("og:image"));
        assert_eq!(
            get("/s/invite/api/banner.jpg").await.status(),
            StatusCode::NOT_FOUND
        );
        store
            .update_event(
                ev.id,
                EventUpdate {
                    status: Some(EventStatus::Closed),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(!page("/e/album/").await.contains("og:image"));
    }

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
