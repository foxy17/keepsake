//! The analysis of an event's photos: the backfill job ("Analyse photos"), one photo's signals
//! and its preview.

use axum::extract::{Json, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use pf_core::api::{
    BurstFrame, EyeState, FaceAnalysis, PhotoAnalysis, RebuildAction, RebuildCommand, RebuildStatus,
};
use pf_core::types::{EventId, PhotoId};
use pf_store::PhotoAnalysisRow;

use super::{ApiJson, ApiPath, event_op_lock, load_event};
use crate::auth::AdminSession;
use crate::error::{ApiError, ApiResult, db};
use crate::state::AppState;

/// `GET /events/{id}/analysis`: the backfill's progress.
pub(crate) async fn status(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
) -> ApiResult<Json<RebuildStatus>> {
    load_event(&state, id).await?;
    Ok(Json(state.indexer.analysis_status(id)))
}

/// `POST /events/{id}/analysis`: `start` or `cancel` the backfill; returns the new status.
pub(crate) async fn command(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath(id): ApiPath<EventId>,
    ApiJson(cmd): ApiJson<RebuildCommand>,
) -> ApiResult<Json<RebuildStatus>> {
    match cmd.action {
        RebuildAction::Start => {
            state.require_processing()?;
            // Serialized against DELETE: once the event is deleted, this finds no event.
            let _op = event_op_lock(&state, id).await;
            load_event(&state, id).await?;
            state.indexer.analyse(id).map_err(|e| match e {
                pf_core::Error::Invalid(code) if code == "indexing_running" => ApiError::new(
                    StatusCode::CONFLICT,
                    "indexing_running",
                    "Wait for indexing to finish, or pause it, before analysing photos.",
                ),
                pf_core::Error::Invalid(code) if code == "rebuild_running" => ApiError::new(
                    StatusCode::CONFLICT,
                    "rebuild_running",
                    "Thumbnails are being rebuilt. Wait for that to finish, or cancel it.",
                ),
                pf_core::Error::Invalid(code) if code == "models_not_ready" => ApiError::new(
                    StatusCode::CONFLICT,
                    "models_not_ready",
                    "Face models are still loading. Try again in a moment.",
                ),
                other => ApiError::from(other),
            })?;
        }
        RebuildAction::Cancel => {
            load_event(&state, id).await?;
            state.indexer.cancel_analysis(id);
        }
    }
    Ok(Json(state.indexer.analysis_status(id)))
}

/// 409 `analysis_running`, for starts that a running backfill refuses (indexing, rebuild).
pub(crate) fn analysis_running() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "analysis_running",
        "Photos are being analysed. Wait for that to finish, or stop it.",
    )
}

/// `GET /events/{id}/photos/{pid}/analysis`: what the analysis stage found in one photo of this
/// event.
pub(crate) async fn photo(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, pid)): ApiPath<(EventId, PhotoId)>,
) -> ApiResult<Json<PhotoAnalysis>> {
    let event = load_event(&state, id).await?;
    let row = db(&state, move |s| s.photo_analysis(id, pid))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(to_analysis(row, event.features.bg_face_ratio)))
}

/// The DTO of one photo's stored analysis. Size and main subject are measured over the stored
/// boxes at read time, for every face, analysed or not (the analysis stage stores the same
/// value); `main_subject` uses the event's current ratio. Boxes become fractions of the photo.
fn to_analysis(row: PhotoAnalysisRow, bg_face_ratio: f32) -> PhotoAnalysis {
    let (w, h) = (
        row.photo.width.max(1) as f32,
        row.photo.height.max(1) as f32,
    );
    let boxes: Vec<_> = row.faces.iter().map(|f| f.1).collect();
    let sizes = pf_analysis::rel_sizes(&boxes);
    let faces = row
        .faces
        .iter()
        .zip(sizes)
        .map(|((face_id, bbox, det_score, signals), rel_size)| {
            let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
            let extras = signals.map(|s| s.extras).unwrap_or_default();
            FaceAnalysis {
                face_id: *face_id,
                x: bbox.x / w,
                y: bbox.y / h,
                w: bbox.w / w,
                h: bbox.h / h,
                det_score: *det_score,
                analysed: signals.is_some(),
                rel_size,
                main_subject: pf_analysis::is_main(rel_size, bg_face_ratio),
                blur: signals.map_or(0.0, |s| finite(s.blur)),
                roll: signals.map_or(0.0, |s| finite(s.roll)),
                yaw: signals.map_or(0.0, |s| finite(s.yaw)),
                pitch: signals.map_or(0.0, |s| finite(s.pitch)),
                eyes: signals.map_or(EyeState::Unknown, |s| {
                    pf_analysis::eye_state(s.extras.eye_ratio, s.extras.smile, s.yaw, s.pitch)
                }),
                eye_ratio: extras.eye_ratio,
                quality: extras.quality,
                smile: extras.smile,
                score: signals
                    .as_ref()
                    .map(pf_analysis::face_score)
                    .filter(|s| s.is_finite()),
            }
        })
        .collect();
    PhotoAnalysis {
        photo_id: row.photo.id,
        rel_path: row.photo.rel_path,
        analysed: row.signals.is_some(),
        graded: row.signals.is_some_and(|s| s.graded),
        taken_at: row.signals.map(|s| s.taken_at),
        taken_exif: row.signals.is_some_and(|s| s.taken_exif),
        dhash: row.signals.map(|s| format!("{:016x}", s.dhash)),
        score: row.score.filter(|s| s.is_finite()),
        hidden: row.auto_hidden,
        faces,
        burst: row
            .burst
            .into_iter()
            .map(|(photo_id, score, best, hidden)| BurstFrame {
                photo_id,
                score: score.filter(|s| s.is_finite()),
                best,
                hidden,
            })
            .collect(),
    }
}

/// `GET /events/{id}/photos/{pid}/preview`: the cached preview JPEG (only photos of this
/// event). Not stored by the browser: the dashboard shows it once, in the analysis panel.
pub(crate) async fn preview(
    _: AdminSession,
    State(state): State<AppState>,
    ApiPath((id, pid)): ApiPath<(EventId, PhotoId)>,
) -> ApiResult<Response> {
    db(&state, move |s| s.get_photo(id, pid))
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (_, path) = pf_indexer::cache_paths(&state.cache_dir(), id, pid);
    let bytes = match tokio::fs::read(&path).await {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "file_missing",
                "The preview is missing. Rescan the event.",
            ));
        }
        Err(e) => return Err(ApiError::internal(e)),
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant, UNIX_EPOCH};

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use pf_core::config::ANALYSIS_VERSION;
    use pf_core::fake::FakeGrader;
    use pf_core::testing::write_signal_png;
    use pf_core::{AnalyzerSlot, FaceGrader};
    use pf_indexer::{IndexManager, IndexerDeps};
    use serde_json::{Value, json};

    use crate::testing::{SeedPhoto, TestApp, body_bytes, body_json, call, test_app};

    const RED: [u8; 3] = [255, 0, 0];
    const GREEN: [u8; 3] = [0, 255, 0];
    /// 2023-11-14T22:13:43.456Z as a file time.
    const FILE_TIME_MS: u64 = 1_700_000_023_456;

    fn photo(rel_path: &'static str) -> SeedPhoto {
        SeedPhoto {
            rel_path,
            left: RED,
            right: GREEN,
        }
    }

    async fn api(
        app: &TestApp,
        method: &str,
        path: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> Response {
        let mut b = Request::builder()
            .method(method)
            .uri(format!("/admin/api{path}"));
        if let Some(c) = cookie {
            b = b.header(header::COOKIE, c);
        }
        let req = match body {
            Some(v) => b
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(v.to_string())),
            None => b.body(Body::empty()),
        };
        call(&app.local, req.unwrap()).await
    }

    async fn expect(resp: Response, status: StatusCode) -> Value {
        assert_eq!(resp.status(), status);
        body_json(resp).await
    }

    async fn get(app: &TestApp, cookie: &str, path: &str) -> Value {
        expect(
            api(app, "GET", path, Some(cookie), None).await,
            StatusCode::OK,
        )
        .await
    }

    async fn post(app: &TestApp, cookie: &str, path: &str, action: &str) -> Response {
        api(
            app,
            "POST",
            path,
            Some(cookie),
            Some(json!({ "action": action })),
        )
        .await
    }

    /// Polls `GET path` until its `state` is `want` (10 s).
    async fn wait_for(app: &TestApp, cookie: &str, path: &str, want: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let st = get(app, cookie, path).await;
            if st["state"] == want {
                return st;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {want}; last {st}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn refused(app: &TestApp, cookie: &str, path: &str, code: &str, message: &str) {
        let err = expect(post(app, cookie, path, "start").await, StatusCode::CONFLICT).await;
        assert_eq!(err["error"], code, "{path}");
        assert_eq!(err["message"], message, "{path}");
    }

    fn set_mtime(path: &Path, ms: u64) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_millis(ms))
            .unwrap();
    }

    /// Indexes the event through the API and waits for it to finish.
    async fn index(app: &TestApp, cookie: &str, id: i64) {
        let path = format!("/events/{id}/index");
        expect(post(app, cookie, &path, "start").await, StatusCode::OK).await;
        wait_for(app, cookie, &path, "done").await;
    }

    fn photo_id(app: &TestApp, id: i64, rel: &str) -> i64 {
        app.state
            .store
            .list_photo_files(id)
            .unwrap()
            .into_iter()
            .find(|p| p.rel_path == rel)
            .unwrap_or_else(|| panic!("{rel} not indexed"))
            .id
    }

    /// A new indexer over an empty analyzer slot (models not loaded).
    fn without_models(app: &mut TestApp) {
        let slot = AnalyzerSlot::default();
        app.state.analyzer = slot.clone();
        app.state.indexer = IndexManager::new(IndexerDeps {
            store: app.state.store.clone(),
            analyzer: slot,
            registry: app.state.registry.clone(),
            gate: app.state.gate.clone(),
            cache_dir: app.state.cache_dir(),
            threads: 1.into(),
            uploads_dir: app.state.uploads_dir(),
            grader: app.state.grader.clone(),
        });
        app.rebuild_routers();
    }

    const ANALYSING: &str = "Photos are being analysed. Wait for that to finish, or stop it.";

    #[tokio::test]
    async fn analysis_status_and_commands() {
        let mut app = test_app().await;
        let cookie = app.admin_cookie().await;
        let ev = app
            .seed_event("Alpha", "pw", &[photo("a.png"), photo("sub/b.png")])
            .await;
        let id = ev.id;
        let analysis = format!("/events/{id}/analysis");
        let index = format!("/events/{id}/index");
        let rebuild = format!("/events/{id}/rebuild");

        assert_eq!(
            get(&app, &cookie, &analysis).await,
            json!({"state": "idle", "total": 0, "done": 0, "skipped": 0, "message": null})
        );
        for (method, body) in [("GET", None), ("POST", Some(json!({"action": "start"})))] {
            let resp = api(&app, method, &analysis, None, body.clone()).await;
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{method}");
            let resp = api(&app, method, "/events/999/analysis", Some(&cookie), body).await;
            assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{method}");
        }

        let st = expect(
            post(&app, &cookie, &analysis, "start").await,
            StatusCode::OK,
        )
        .await;
        assert!(st["state"] == "running" || st["state"] == "done", "{st}");
        let done = wait_for(&app, &cookie, &analysis, "done").await;
        assert_eq!(
            (done["total"].as_u64(), done["done"].as_u64()),
            (Some(2), Some(2))
        );
        assert_eq!(done["skipped"], 0);
        for rel in ["a.png", "sub/b.png"] {
            let st = app
                .state
                .store
                .analysis_state(photo_id(&app, id, rel))
                .unwrap()
                .unwrap();
            assert_eq!(st.analysis_ver, ANALYSIS_VERSION, "{rel}");
        }

        // Indexing held behind a selfie search: no backfill.
        pf_core::testing::write_color_png(
            app.photo_dir("alpha").join("new.png"),
            120,
            80,
            GREEN,
            RED,
        );
        let selfie = app.state.gate.selfie_guard();
        expect(post(&app, &cookie, &index, "start").await, StatusCode::OK).await;
        refused(
            &app,
            &cookie,
            &analysis,
            "indexing_running",
            "Wait for indexing to finish, or pause it, before analysing photos.",
        )
        .await;
        drop(selfie);
        wait_for(&app, &cookie, &index, "done").await;

        // A rebuild held behind a selfie search: no backfill.
        let selfie = app.state.gate.selfie_guard();
        expect(post(&app, &cookie, &rebuild, "start").await, StatusCode::OK).await;
        refused(
            &app,
            &cookie,
            &analysis,
            "rebuild_running",
            "Thumbnails are being rebuilt. Wait for that to finish, or cancel it.",
        )
        .await;
        expect(
            post(&app, &cookie, &rebuild, "cancel").await,
            StatusCode::OK,
        )
        .await;
        wait_for(&app, &cookie, &rebuild, "cancelled").await;
        drop(selfie);

        // A backfill held behind a selfie search: no indexing, no rebuild; then stopped.
        app.seed_photo(&ev, photo("old.png"), false);
        let selfie = app.state.gate.selfie_guard();
        let st = expect(
            post(&app, &cookie, &analysis, "start").await,
            StatusCode::OK,
        )
        .await;
        assert_eq!(st["state"], "running");
        refused(&app, &cookie, &index, "analysis_running", ANALYSING).await;
        refused(&app, &cookie, &rebuild, "analysis_running", ANALYSING).await;
        let st = expect(
            post(&app, &cookie, &analysis, "cancel").await,
            StatusCode::OK,
        )
        .await;
        assert!(
            st["state"] == "running" || st["state"] == "cancelled",
            "{st}"
        );
        let st = wait_for(&app, &cookie, &analysis, "cancelled").await;
        assert_eq!(
            (st["total"].as_u64(), st["done"].as_u64()),
            (Some(1), Some(0))
        );
        drop(selfie);

        without_models(&mut app);
        refused(
            &app,
            &cookie,
            &analysis,
            "models_not_ready",
            "Face models are still loading. Try again in a moment.",
        )
        .await;
    }

    /// One 200x180 face per frame (the same person), with optional `[blur, eyes, smile]`.
    fn frame(dir: &Path, rel: &str, sig: Option<[u8; 3]>, secs_after: u64) {
        let path = dir.join(rel);
        write_signal_png(&path, 300, 180, RED, RED, sig, None);
        set_mtime(&path, FILE_TIME_MS + secs_after * 1000);
    }

    #[tokio::test]
    async fn photo_analysis_reports_signals_and_the_burst() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let id = app.seed_event("Alpha", "pw", &[]).await.id;
        let other = app.seed_event("Beta", "pw", &[]).await.id;
        *app.state.grader.write().unwrap() = Some(Arc::new(FakeGrader) as Arc<dyn FaceGrader>);
        let dir = app.photo_dir("alpha");
        frame(&dir, "a.png", None, 0);
        // Eyes byte 0: closed.
        frame(&dir, "b.png", Some([100, 0, 128]), 1);
        frame(&dir, "c.png", Some([255, 255, 255]), 2);
        index(&app, &cookie, id).await;
        let [a, b, c] = ["a.png", "b.png", "c.png"].map(|rel| photo_id(&app, id, rel));

        let got = get(&app, &cookie, &format!("/events/{id}/photos/{b}/analysis")).await;
        assert_eq!(got["photo_id"], b);
        assert_eq!(got["rel_path"], "b.png");
        assert_eq!(
            (got["analysed"].as_bool(), got["graded"].as_bool()),
            (Some(true), Some(true))
        );
        assert_eq!(got["taken_at"], (FILE_TIME_MS / 1000 + 1));
        assert_eq!(got["taken_exif"], false);
        let dhash = got["dhash"].as_str().unwrap();
        assert_eq!(dhash.len(), 16);
        assert!(
            dhash
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        );
        assert!(got["score"].is_number());
        assert_eq!(got["hidden"], true, "the blink is hidden");

        let faces = got["faces"].as_array().unwrap();
        assert_eq!(faces.len(), 1);
        let face = &faces[0];
        assert_eq!(face["eyes"], "closed");
        assert_eq!(face["analysed"], true);
        assert_eq!(face["main_subject"], true);
        assert_eq!(face["rel_size"], 1.0);
        assert!(face["score"].is_number());
        assert!(face["eye_ratio"].is_number() && face["smile"].is_number());
        assert_eq!(face["blur"], 100.0);
        for key in ["x", "y", "w", "h"] {
            let v = face[key].as_f64().unwrap();
            assert!((0.0..=1.0).contains(&v), "{key} = {v}");
        }
        assert!((face["w"].as_f64().unwrap() - 2.0 / 3.0).abs() < 1e-4);
        assert_eq!(face["h"], 1.0);

        let burst = got["burst"].as_array().unwrap();
        let ids: Vec<i64> = burst
            .iter()
            .map(|f| f["photo_id"].as_i64().unwrap())
            .collect();
        assert_eq!(ids, vec![a, b, c], "capture order");
        let best: Vec<i64> = burst
            .iter()
            .filter(|f| f["best"] == true)
            .map(|f| f["photo_id"].as_i64().unwrap())
            .collect();
        assert_eq!(best, vec![c]);
        assert_eq!(burst[1]["hidden"], true);
        assert_eq!(burst[0]["hidden"], false);
        assert!(burst.iter().all(|f| f["score"].is_number()));

        let sharp = get(&app, &cookie, &format!("/events/{id}/photos/{c}/analysis")).await;
        assert_eq!(sharp["faces"][0]["eyes"], "open");
        assert_eq!(sharp["burst"], got["burst"]);

        // Another event's photo, and no session.
        let path = format!("/events/{other}/photos/{b}/analysis");
        let resp = api(&app, "GET", &path, Some(&cookie), None).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let path = format!("/events/{id}/photos/{b}/analysis");
        let resp = api(&app, "GET", &path, None, None).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn an_unanalysed_photo_says_so() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let ev = app.seed_event("Alpha", "pw", &[photo("a.png")]).await;
        let pid = photo_id(&app, ev.id, "a.png");

        let got = get(
            &app,
            &cookie,
            &format!("/events/{}/photos/{pid}/analysis", ev.id),
        )
        .await;
        assert_eq!(
            (got["analysed"].as_bool(), got["graded"].as_bool()),
            (Some(false), Some(false))
        );
        assert_eq!(got["taken_at"], Value::Null);
        assert_eq!(got["dhash"], Value::Null);
        assert_eq!(got["score"], Value::Null);
        assert_eq!(got["hidden"], false);
        assert_eq!(got["burst"], json!([]));
        let faces = got["faces"].as_array().unwrap();
        assert_eq!(faces.len(), 2);
        for face in faces {
            assert_eq!(face["analysed"], false);
            assert_eq!(face["eyes"], "unknown");
            assert_eq!(face["score"], Value::Null);
            assert_eq!(face["eye_ratio"], Value::Null);
        }
        // Size and main subject come from the stored boxes, analysed or not.
        assert_eq!(faces[0]["rel_size"], 1.0);
        assert_eq!(faces[1]["rel_size"], 0.5);
        assert_eq!(faces[0]["main_subject"], true);
        assert_eq!(faces[1]["main_subject"], true);
        assert!(faces[0]["face_id"].as_i64().unwrap() < faces[1]["face_id"].as_i64().unwrap());
    }

    #[tokio::test]
    async fn the_admin_preview_is_served() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let ev = app.seed_event("Alpha", "pw", &[photo("a.png")]).await;
        let other = app.seed_event("Beta", "pw", &[]).await.id;
        let pid = photo_id(&app, ev.id, "a.png");

        let path = format!("/events/{}/photos/{pid}/preview", ev.id);
        let resp = api(&app, "GET", &path, Some(&cookie), None).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(resp.headers()[header::CACHE_CONTROL], "private, no-store");
        let bytes = body_bytes(resp).await;
        assert_eq!(&bytes[..2], &[0xFF, 0xD8]);
        let (_, preview) = pf_indexer::cache_paths(&app.state.cache_dir(), ev.id, pid);
        assert_eq!(bytes, std::fs::read(preview).unwrap());

        let path = format!("/events/{other}/photos/{pid}/preview");
        let resp = api(&app, "GET", &path, Some(&cookie), None).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let path = format!("/events/{}/photos/{pid}/preview", ev.id);
        let resp = api(&app, "GET", &path, None, None).await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    /// A 300x200 JPEG with a pattern away from the corners (bright to dark from left to
    /// right, or the other way), and solid blocks in the two top corners for `FakeAnalyzer`:
    /// face A red on the left; face B on the right only when `right` is not red. `taken` is its
    /// EXIF DateTimeOriginal (`YYYY:MM:DD HH:MM:SS`): only photos with EXIF times are linked by
    /// the people in them.
    fn patterned(path: &Path, falling: bool, right: [u8; 3], taken: &str) {
        const BLOCK: u32 = 32;
        let (w, h) = (300u32, 200u32);
        let img = pf_imaging::RgbImage::from_fn(w, h, |x, y| {
            if y < BLOCK && x < BLOCK {
                return RED.into();
            }
            if y < BLOCK && x >= w - BLOCK {
                return right.into();
            }
            let v = u8::try_from(x * 255 / (w - 1)).unwrap();
            let v = if falling { 255 - v } else { v };
            [v, v, v].into()
        });
        let jpeg = pf_imaging::encode_jpeg(&img, 95).unwrap();
        std::fs::write(path, with_exif_time(&jpeg, taken)).unwrap();
    }

    /// `jpeg` with an EXIF APP1 segment after SOI: a little-endian TIFF whose IFD0 holds only
    /// the Exif IFD pointer, and whose Exif IFD holds DateTimeOriginal (0x9003).
    fn with_exif_time(jpeg: &[u8], taken: &str) -> Vec<u8> {
        assert_eq!(taken.len(), 19);
        let mut tiff: Vec<u8> = b"II\x2a\0".to_vec();
        tiff.extend_from_slice(&8u32.to_le_bytes());
        // IFD0 at 8: ExifIFDPointer (0x8769, LONG, 1) -> 26; no IFD1.
        for v in [1u16, 0x8769, 4] {
            tiff.extend_from_slice(&v.to_le_bytes());
        }
        for v in [1u32, 26, 0] {
            tiff.extend_from_slice(&v.to_le_bytes());
        }
        // Exif IFD at 26: DateTimeOriginal (ASCII, 20 bytes with the NUL) at 44.
        for v in [1u16, 0x9003, 2] {
            tiff.extend_from_slice(&v.to_le_bytes());
        }
        for v in [20u32, 44, 0] {
            tiff.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(tiff.len(), 44);
        tiff.extend_from_slice(taken.as_bytes());
        tiff.push(0);
        let len = u16::try_from(2 + 6 + tiff.len()).unwrap();
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(b"Exif\0\0");
        out.extend_from_slice(&tiff);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[tokio::test]
    async fn changing_the_background_ratio_regroups() {
        let app = test_app().await;
        let cookie = app.admin_cookie().await;
        let id = app.seed_event("Alpha", "pw", &[]).await.id;
        let dir = app.photo_dir("alpha");
        // A red face and a green face half its size; a second later, the red face alone.
        patterned(&dir.join("both.jpg"), true, GREEN, "2026:06:14 15:30:00");
        patterned(&dir.join("alone.jpg"), false, RED, "2026:06:14 15:30:01");
        index(&app, &cookie, id).await;
        let pids = ["both.jpg", "alone.jpg"].map(|rel| photo_id(&app, id, rel));
        let burst_of = |pid| {
            app.state
                .store
                .get_photo(id, pid)
                .unwrap()
                .unwrap()
                .burst_id
        };

        // The pictures differ by more than the loosest hash distance: only the people can
        // link them.
        let mut hashes = Vec::new();
        for pid in pids {
            let got = get(
                &app,
                &cookie,
                &format!("/events/{id}/photos/{pid}/analysis"),
            )
            .await;
            hashes.push(u64::from_str_radix(got["dhash"].as_str().unwrap(), 16).unwrap());
        }
        let (h1, h2) = (hashes[0], hashes[1]);
        assert!((h1 ^ h2).count_ones() > 14, "{h1:016x} {h2:016x}");

        // At the default ratio the green face is a main subject: different people.
        assert_eq!(pids.map(burst_of), [None, None]);

        let patch = json!({"features": {"bg_face_ratio": 0.6}});
        let path = format!("/events/{id}");
        expect(
            api(&app, "PATCH", &path, Some(&cookie), Some(patch)).await,
            StatusCode::OK,
        )
        .await;
        // Now it is background: the same person in the same place, a second apart.
        let first = pids.iter().min().copied();
        assert_eq!(pids.map(burst_of), [first, first]);

        let patch = json!({"features": {"bg_face_ratio": 0.33}});
        expect(
            api(&app, "PATCH", &path, Some(&cookie), Some(patch)).await,
            StatusCode::OK,
        )
        .await;
        assert_eq!(pids.map(burst_of), [None, None]);
    }
}
