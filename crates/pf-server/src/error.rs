//! The API error type: every failure becomes `ApiErrorBody` JSON with a machine code.

use std::borrow::Cow;
use std::fmt;

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pf_core::api::ApiErrorBody;
use pf_store::Store;

use crate::state::AppState;

/// An HTTP error: status, machine code (`"unauthorized"`, `"rate_limited"`, ...), message and an
/// optional retry delay (sent as `retry_after_secs` and a `Retry-After` header).
#[derive(Clone, PartialEq, Eq)]
pub struct ApiError {
    status: StatusCode,
    code: Cow<'static, str>,
    message: String,
    retry_after: Option<u32>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code: Cow::Borrowed(code),
            message: message.into(),
            retry_after: None,
        }
    }

    pub fn retry_after(mut self, secs: u32) -> Self {
        self.retry_after = Some(secs);
        self
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// The retry delay in seconds, if any (sent as `Retry-After`).
    pub fn retry_after_secs(&self) -> Option<u32> {
        self.retry_after
    }

    /// 401 `unauthorized`.
    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Please sign in again.",
        )
    }

    /// 404 `not_found`.
    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "Not found.")
    }

    /// 429 `busy`: turned away to keep the tunnel under its request cap; `retry_after_secs` says
    /// when to try again.
    pub fn busy(message: impl Into<String>, retry_after_secs: u32) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "busy", message).retry_after(retry_after_secs)
    }

    /// 500 `internal`; the cause is logged, not sent to the client.
    pub fn internal(cause: impl fmt::Display) -> Self {
        tracing::error!("internal error: {cause}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Something went wrong on the server.",
        )
    }
}

impl fmt::Debug for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {}: {}",
            self.status.as_u16(),
            self.code,
            self.message
        )
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for ApiError {}

impl From<pf_core::Error> for ApiError {
    fn from(e: pf_core::Error) -> Self {
        match e {
            pf_core::Error::NotFound => Self::not_found(),
            pf_core::Error::Invalid(code) => Self {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                message: code.clone(),
                code: Cow::Owned(code),
                retry_after: None,
            },
            other => Self::internal(other),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ApiErrorBody {
            error: self.code.into_owned(),
            message: self.message,
            retry_after_secs: self.retry_after,
        };
        let mut resp = (self.status, Json(body)).into_response();
        if let Some(secs) = self.retry_after {
            resp.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }
        resp
    }
}

/// Runs a store call on the blocking pool.
pub async fn db<T: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&Store) -> pf_core::Result<T> + Send + 'static,
) -> ApiResult<T> {
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || f(&store))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::from)
}

/// Unix time in seconds.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::body_json;
    use axum::response::IntoResponse;

    #[tokio::test]
    async fn api_error_shape() {
        let resp = ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "Slow down")
            .retry_after(42)
            .into_response();
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(resp.headers()["retry-after"], "42");
        assert_eq!(
            body_json(resp).await,
            serde_json::json!({"error": "rate_limited", "message": "Slow down", "retry_after_secs": 42})
        );

        let resp =
            ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", "Sign in").into_response();
        assert!(resp.headers().get("retry-after").is_none());
        assert_eq!(
            body_json(resp).await,
            serde_json::json!({"error": "unauthorized", "message": "Sign in", "retry_after_secs": null})
        );
    }

    #[tokio::test]
    async fn core_errors_map_to_api_errors() {
        let e = ApiError::from(pf_core::Error::NotFound);
        assert_eq!((e.status(), e.code()), (StatusCode::NOT_FOUND, "not_found"));
        let e = ApiError::from(pf_core::Error::Invalid("slug_taken".into()));
        assert_eq!(
            (e.status(), e.code()),
            (StatusCode::UNPROCESSABLE_ENTITY, "slug_taken")
        );
        let e = ApiError::from(pf_core::Error::Db("disk on fire".into()));
        assert_eq!(
            (e.status(), e.code()),
            (StatusCode::INTERNAL_SERVER_ERROR, "internal")
        );
        let body = body_json(e.into_response()).await;
        assert!(!body["message"].as_str().unwrap().contains("disk on fire"));
    }

    #[tokio::test]
    async fn db_runs_on_the_store() {
        let app = crate::testing::test_app().await;
        let v = db(&app.state, |s| {
            s.set_setting("k", "v")?;
            s.get_setting("k")
        })
        .await
        .unwrap();
        assert_eq!(v.as_deref(), Some("v"));
        let err = db(&app.state, |_| Err::<(), _>(pf_core::Error::NotFound))
            .await
            .unwrap_err();
        assert_eq!(err.status(), StatusCode::NOT_FOUND);
        assert!(now() > 1_700_000_000);
    }
}
