//! `GET /uploads` and `POST /uploads`: a guest adds photos to the event. Not built yet; both
//! answer 501 after the session check.

use axum::extract::Json;
use axum::http::StatusCode;
use pf_core::api::{GuestUploads, UploadReceipt};

use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult};

fn not_built() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        "Not built yet.",
    )
}

/// `GET /uploads`: whether this guest may add photos, and how many are left.
pub(super) async fn info(_: GuestSession) -> ApiResult<Json<GuestUploads>> {
    Err(not_built())
}

/// `POST /uploads`: one photo, as a multipart part named `photo`.
pub(super) async fn receive(_: GuestSession) -> ApiResult<(StatusCode, Json<UploadReceipt>)> {
    Err(not_built())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};

    use crate::testing::{SeedPhoto, body_json, call, test_app};

    #[tokio::test]
    async fn upload_routes_need_a_session() {
        let app = test_app().await;
        let photo = SeedPhoto {
            rel_path: "a.png",
            left: [255, 0, 0],
            right: [255, 0, 0],
        };
        let ev = app.seed_event("Alpha", "pw", &[photo]).await;
        let uri = format!("/e/{}/api/uploads", ev.slug);
        let boundary = "x-boundary";
        let form = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"photo\"; \
             filename=\"a.jpg\"\r\nContent-Type: image/jpeg\r\n\r\nnot really\r\n--{boundary}--\r\n"
        );
        for router in [&app.local, &app.public] {
            let get = Request::get(&uri).body(Body::empty()).unwrap();
            let post = Request::post(&uri)
                .header(
                    header::CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(form.clone()))
                .unwrap();
            for req in [get, post] {
                let what = format!("{} {}", req.method(), req.uri());
                let resp = call(router, req).await;
                assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{what}");
                assert_eq!(body_json(resp).await["error"], "unauthorized", "{what}");
            }
        }
    }
}
