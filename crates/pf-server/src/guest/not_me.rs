//! `POST /not-me`: a guest takes a photo out of their own matches, or puts it back. Stored per
//! guest as photo ids (nothing biometric). Not built yet; answers 501 after the session check.

use axum::http::StatusCode;

use crate::auth::GuestSession;
use crate::error::{ApiError, ApiResult};

fn not_built() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "not_implemented",
        "Not built yet.",
    )
}

/// `POST /not-me` (`NotMeRequest`): 204.
pub(super) async fn set(_: GuestSession) -> ApiResult<StatusCode> {
    Err(not_built())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};

    use crate::testing::{SeedPhoto, body_json, call, test_app};

    #[tokio::test]
    async fn people_routes_need_a_session() {
        let app = test_app().await;
        let photo = SeedPhoto {
            rel_path: "a.png",
            left: [255, 0, 0],
            right: [255, 0, 0],
        };
        let ev = app.seed_event("Alpha", "pw", &[photo]).await;
        let base = format!("/e/{}/api", ev.slug);
        for router in [&app.local, &app.public] {
            let requests = [
                Request::get(format!("{base}/family"))
                    .body(Body::empty())
                    .unwrap(),
                Request::post(format!("{base}/family/clear"))
                    .body(Body::empty())
                    .unwrap(),
                Request::post(format!("{base}/not-me"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"photo_id":1,"not_me":true}"#))
                    .unwrap(),
            ];
            for req in requests {
                let what = format!("{} {}", req.method(), req.uri());
                let resp = call(router, req).await;
                assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{what}");
                assert_eq!(body_json(resp).await["error"], "unauthorized", "{what}");
            }
        }
    }
}
