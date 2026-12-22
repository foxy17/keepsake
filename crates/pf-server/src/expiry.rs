//! Link expiry: whether an event's guest link, downloads and uploads are still open, checked on
//! each request. Expiry never changes `status`, so extending or clearing a time takes effect at
//! once. Locked and Closed are checked first by the callers and keep their meaning.

use axum::http::StatusCode;
use pf_core::api::EventStatus;
use pf_store::EventRow;

use crate::error::ApiError;

/// The guest link has expired: `expires_at` is set and `now` has reached it.
pub fn link_expired(ev: &EventRow, now: i64) -> bool {
    ev.features.expires_at.is_some_and(|t| now >= t)
}

/// The moment downloads close: the earlier of `downloads_until` and `expires_at`.
pub fn downloads_close_at(ev: &EventRow) -> Option<i64> {
    let f = &ev.features;
    match (f.downloads_until, f.expires_at) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Downloads have closed (the link itself may still be open).
pub fn downloads_closed(ev: &EventRow, now: i64) -> bool {
    downloads_close_at(ev).is_some_and(|t| now >= t)
}

/// Uploads are on, the event is Open, and neither `uploads_until` nor `expires_at` has passed.
pub fn uploads_open(ev: &EventRow, now: i64) -> bool {
    let f = &ev.features;
    f.uploads_enabled
        && ev.status == EventStatus::Open
        && !f.uploads_until.is_some_and(|t| now >= t)
        && !link_expired(ev, now)
}

/// 410 `event_expired`: the guest link has stopped working.
pub fn expired_error() -> ApiError {
    ApiError::new(StatusCode::GONE, "event_expired", "This album has closed.")
}

/// 403 `downloads_closed`: the link still works but downloads have closed.
pub fn downloads_closed_error() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "downloads_closed",
        "Downloads for this album have closed.",
    )
}

#[cfg(test)]
mod tests {
    use pf_core::api::{DownloadMode, EventFeatures, Theme};

    use super::*;

    fn event(features: EventFeatures) -> EventRow {
        EventRow {
            id: 1,
            slug: "alpha".into(),
            name: "Alpha".into(),
            photo_dir: String::new(),
            password_hash: String::new(),
            password_version: 1,
            cover_photo_id: None,
            status: EventStatus::Open,
            match_threshold: 0.5,
            allow_all_photos: true,
            download_mode: DownloadMode::Originals,
            entry_fields: Default::default(),
            theme: Theme::Ledger,
            created_at: 0,
            derivative_rev: 0,
            features,
            people_rev: 0,
        }
    }

    fn times(expires_at: Option<i64>, downloads_until: Option<i64>) -> EventRow {
        event(EventFeatures {
            expires_at,
            downloads_until,
            ..Default::default()
        })
    }

    #[test]
    fn expiry_is_inclusive_and_optional() {
        let never = times(None, None);
        assert!(!link_expired(&never, 0));
        assert!(!link_expired(&never, i64::MAX));
        let ev = times(Some(100), None);
        assert!(!link_expired(&ev, 99));
        assert!(link_expired(&ev, 100));
        assert!(link_expired(&ev, 101));
    }

    #[test]
    fn downloads_close_with_the_link_unless_set_earlier() {
        let link_only = times(Some(100), None);
        assert_eq!(downloads_close_at(&link_only), Some(100));
        assert!(!downloads_closed(&link_only, 99));
        assert!(downloads_closed(&link_only, 100));

        let earlier = times(Some(100), Some(50));
        assert_eq!(downloads_close_at(&earlier), Some(50));
        assert!(!downloads_closed(&earlier, 49));
        assert!(downloads_closed(&earlier, 50));
        assert!(!link_expired(&earlier, 50), "the link is still open");

        let later = times(Some(100), Some(150));
        assert_eq!(downloads_close_at(&later), Some(100));
        assert!(!downloads_closed(&later, 99));
        assert!(downloads_closed(&later, 100));

        let downloads_only = times(None, Some(50));
        assert_eq!(downloads_close_at(&downloads_only), Some(50));
        assert!(downloads_closed(&downloads_only, 50));

        let never = times(None, None);
        assert_eq!(downloads_close_at(&never), None);
        assert!(!downloads_closed(&never, i64::MAX));
    }

    #[test]
    fn uploads_follow_their_own_time_then_the_link() {
        let uploads = |enabled, until, expires_at| {
            event(EventFeatures {
                uploads_enabled: enabled,
                uploads_until: until,
                expires_at,
                ..Default::default()
            })
        };
        let off = uploads(false, None, None);
        assert!(!uploads_open(&off, 0));

        let on = uploads(true, None, None);
        assert!(uploads_open(&on, 0));
        assert!(uploads_open(&on, i64::MAX));

        let until = uploads(true, Some(50), None);
        assert!(uploads_open(&until, 49));
        assert!(!uploads_open(&until, 50));

        let link = uploads(true, None, Some(100));
        assert!(uploads_open(&link, 99));
        assert!(!uploads_open(&link, 100));

        let both = uploads(true, Some(150), Some(100));
        assert!(uploads_open(&both, 99));
        assert!(!uploads_open(&both, 100));

        for status in [EventStatus::Locked, EventStatus::Closed] {
            let mut ev = uploads(true, None, None);
            ev.status = status;
            assert!(!uploads_open(&ev, 0), "{status:?}");
        }
    }

    #[test]
    fn errors_carry_their_codes() {
        let e = expired_error();
        assert_eq!(
            (e.status(), e.code(), e.message()),
            (StatusCode::GONE, "event_expired", "This album has closed.")
        );
        let e = downloads_closed_error();
        assert_eq!(
            (e.status(), e.code(), e.message()),
            (
                StatusCode::FORBIDDEN,
                "downloads_closed",
                "Downloads for this album have closed."
            )
        );
    }
}

/// Test helpers: set an event's times through the store, as the admin route does.
#[cfg(test)]
pub(crate) mod test_times {
    use pf_core::api::EventFeaturesPatch;
    use pf_store::{EventRow, EventUpdate};

    use crate::testing::TestApp;

    fn patch(app: &TestApp, ev: &EventRow, features: EventFeaturesPatch) {
        let u = EventUpdate {
            features: Some(features),
            ..Default::default()
        };
        app.state.store.update_event(ev.id, u).unwrap();
    }

    /// Sets (`Some`) or clears (`None`) "Link works until".
    pub(crate) fn set_expiry(app: &TestApp, ev: &EventRow, expires_at: Option<i64>) {
        let features = EventFeaturesPatch {
            expires_at: Some(expires_at),
            ..Default::default()
        };
        patch(app, ev, features);
    }

    /// Sets (`Some`) or clears (`None`) "Downloads close at".
    pub(crate) fn set_downloads_until(app: &TestApp, ev: &EventRow, until: Option<i64>) {
        let features = EventFeaturesPatch {
            downloads_until: Some(until),
            ..Default::default()
        };
        patch(app, ev, features);
    }
}
