use pf_core::api::*;
use pf_core::config::*;
use pf_core::models::{GLINTR100, SCRFD_2_5G, SCRFD_10G, required};
use pf_core::types::AnalyzeOpts;
use serde_json::{Value, json};

fn json<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap()
}

#[test]
fn selfie_status_json() {
    assert_eq!(
        json(&SelfieStatus::Queued { position: 3 }),
        json!({"state":"queued","position":3})
    );
    assert_eq!(
        json(&SelfieStatus::Failed {
            reason: SelfieFailure::NoFace
        }),
        json!({"state":"failed","reason":"no_face"})
    );
    assert_eq!(
        json(&SelfieStatus::Processing),
        json!({"state":"processing"})
    );
    assert_eq!(
        json(&SelfieStatus::Done { match_count: 4 }),
        json!({"state":"done","match_count":4})
    );
}

#[test]
fn enum_wire_names() {
    assert_eq!(json(&DownloadMode::Previews), json!("previews"));
    assert_eq!(json(&DetectorModel::Scrfd2_5g), json!("scrfd_2_5g"));
    assert_eq!(json(&DetectorModel::Scrfd10g), json!("scrfd_10g"));
    assert_eq!(json(&LogKind::EnterFailed), json!("enter_failed"));
    assert_eq!(json(&EventStatus::Locked), json!("locked"));
    assert_eq!(json(&GuestPage::Viewer), json!("viewer"));
    assert_eq!(json(&TunnelPhase::Downloading), json!("downloading"));
    assert_eq!(json(&ModelsState::Ready), json!("ready"));
    assert_eq!(json(&IndexState::Scanning), json!("scanning"));
}

#[test]
fn exclusion_contract_json() {
    assert_eq!(json(&PhotoFilter::Excluded), json!("excluded"));
    let r: ExclusionRequest =
        serde_json::from_str(r#"{"excluded":true,"photo_ids":[3,4]}"#).unwrap();
    assert_eq!(
        (r.excluded, r.photo_ids, r.folder),
        (true, vec![3, 4], None)
    );
    let r: ExclusionRequest =
        serde_json::from_str(r#"{"excluded":false,"folder":"family/day 2"}"#).unwrap();
    assert_eq!(
        (r.photo_ids.len(), r.folder.as_deref()),
        (0, Some("family/day 2"))
    );
    assert_eq!(
        json(&ExclusionResult {
            changed: 2,
            excluded_count: 5,
            cover_cleared: true
        }),
        json!({"changed":2,"excluded_count":5,"cover_cleared":true})
    );
}

#[test]
fn brand_is_the_same_in_rust_and_web() {
    assert_eq!(APP_NAME, "Keepsake");
    assert_eq!(APP_TAGLINE, "Event photos, shared with every guest.");
    let web = include_str!("../../../web/shared/src/brand.ts");
    assert!(web.contains(&format!("APP_NAME = '{APP_NAME}'")), "{web}");
    assert!(
        web.contains(&format!("APP_TAGLINE = '{APP_TAGLINE}'")),
        "{web}"
    );
}

#[test]
fn event_patch_distinguishes_absent_from_null_cover() {
    let p: EventPatch = serde_json::from_str(r#"{"cover_photo_id":null}"#).unwrap();
    assert_eq!(p.cover_photo_id, Some(None));
    let p: EventPatch = serde_json::from_str("{}").unwrap();
    assert_eq!(p.cover_photo_id, None);
    let p: EventPatch = serde_json::from_str(r#"{"cover_photo_id":7}"#).unwrap();
    assert_eq!(p.cover_photo_id, Some(Some(7)));
}

#[test]
fn event_patch_round_trips_without_clearing_cover() {
    // An absent cover must not serialize as `null`, or it would read back as "clear the cover".
    let p = EventPatch {
        name: Some("x".into()),
        ..Default::default()
    };
    let back: EventPatch = serde_json::from_value(json(&p)).unwrap();
    assert_eq!(back.cover_photo_id, None);
    let p = EventPatch {
        cover_photo_id: Some(None),
        ..Default::default()
    };
    assert_eq!(json(&p)["cover_photo_id"], Value::Null);
    let back: EventPatch = serde_json::from_value(json(&p)).unwrap();
    assert_eq!(back.cover_photo_id, Some(None));
}

#[test]
fn option_fields_serialize_as_null() {
    let e = ApiErrorBody {
        error: "not_found".into(),
        message: "Not found".into(),
        retry_after_secs: None,
    };
    assert_eq!(
        json(&e),
        json!({"error":"not_found","message":"Not found","retry_after_secs":null})
    );
}

#[test]
fn analyze_opts_presets() {
    assert_eq!(
        (
            AnalyzeOpts::INDEX.detect_long_edge,
            AnalyzeOpts::INDEX.min_face_px
        ),
        (1920, 40)
    );
    assert_eq!(
        (
            AnalyzeOpts::SELFIE.detect_long_edge,
            AnalyzeOpts::SELFIE.min_face_px
        ),
        (640, 0)
    );
    assert_eq!(AnalyzeOpts::INDEX.det_threshold, DET_THRESHOLD);
    assert_eq!(AnalyzeOpts::SELFIE.det_threshold, DET_THRESHOLD);
}

#[test]
fn measured_match_threshold() {
    // Task 19 (docs/eval-baseline.md): the looser end of the range that gave no wrong photos on
    // the small tests (3000 LFW impostor pairs, a 357-face sample event). That is not a promise
    // for a real event; the owner checks it with `eval folder` on their own photos.
    assert_eq!(DEFAULT_MATCH_THRESHOLD, 0.30);
    // The loosest a guest can go is 0.24, the lowest value with no wrong photos on those tests.
    let loosest = DEFAULT_MATCH_THRESHOLD - f32::from(GUEST_ADJUST_MAX) * GUEST_ADJUST_STEP;
    assert!((loosest - 0.24).abs() < 1e-6, "{loosest}");
}

#[test]
fn model_manifest() {
    assert_eq!(required(DetectorModel::Scrfd10g)[1].name, "glintr100.onnx");
    assert_eq!(required(DetectorModel::Scrfd10g)[0], &SCRFD_10G);
    assert_eq!(required(DetectorModel::Scrfd2_5g)[0], &SCRFD_2_5G);
    assert_eq!(required(DetectorModel::Scrfd2_5g)[1], &GLINTR100);
}

#[test]
fn constants() {
    assert_eq!(EMBED_DIM, 512);
    assert_eq!(DEFAULT_PORT, 8470);
    assert_eq!(SELFIE_MAX_BYTES, 10 * 1024 * 1024);
}

#[test]
fn thumb_batch_contract_is_the_same_in_rust_and_web() {
    let web = include_str!("../../../web/shared/src/wire.ts");
    assert!(
        web.contains(&format!("THUMB_BATCH_MAX = {THUMB_BATCH_MAX};")),
        "{web}"
    );
    assert!(
        web.contains(&format!(
            "THUMB_BATCH_CONTENT_TYPE = '{THUMB_BATCH_CONTENT_TYPE}'"
        )),
        "{web}"
    );
    let magic = std::str::from_utf8(&THUMB_BATCH_MAGIC).unwrap();
    assert!(
        web.contains(&format!("THUMB_BATCH_MAGIC = '{magic}'")),
        "{web}"
    );
    const { assert!(TUNNEL_INFLIGHT_SOFT < TUNNEL_INFLIGHT_CAP && COVER_PHONE_WIDTH > 700) };
}

#[test]
fn optional_fields_are_omitted_when_absent() {
    let live = LiveStatus {
        guests: vec![],
        bandwidth_bps: 0,
        selfie_queue: 0,
        tunnel_load: None,
    };
    assert!(json(&live).get("tunnel_load").is_none(), "{}", json(&live));
    let event = EventPublic {
        slug: "party".into(),
        name: "Party".into(),
        has_cover: false,
        theme: Theme::Ledger,
        status: EventStatus::Open,
        require_contact: false,
        allow_all_photos: true,
        download_mode: DownloadMode::Originals,
        session: None,
        derivative_rev: None,
        expires_at: None,
        expired: None,
        downloads_closed: None,
        uploads_open: None,
    };
    assert!(
        json(&event).get("derivative_rev").is_none(),
        "{}",
        json(&event)
    );
    let live = LiveStatus {
        tunnel_load: Some(TunnelLoad {
            in_flight: 37,
            peak: 112,
            soft_limit: 150,
            cap: 200,
        }),
        ..live
    };
    assert_eq!(
        json(&live)["tunnel_load"],
        json!({"in_flight":37,"peak":112,"soft_limit":150,"cap":200})
    );
}

#[test]
fn rebuild_contract_json() {
    assert_eq!(json(&RebuildState::Cancelled), json!("cancelled"));
    let c: RebuildCommand = serde_json::from_str(r#"{"action":"start"}"#).unwrap();
    assert_eq!(c.action, RebuildAction::Start);
    let s = RebuildStatus {
        state: RebuildState::Running,
        total: 10,
        done: 4,
        skipped: 1,
        message: None,
    };
    let back: RebuildStatus = serde_json::from_value(json(&s)).unwrap();
    assert_eq!(back, s);
}

#[test]
fn feature_defaults_match_the_spec() {
    let d = EventFeatures::default();
    assert_eq!(
        d,
        EventFeatures {
            expires_at: None,
            downloads_until: None,
            people_enabled: true,
            people_strictness: Strictness::Normal,
            bg_face_ratio: 0.33,
            guest_family: true,
            person_links: true,
            cleanup: CleanupMode::Collapse,
            cleanup_strictness: Strictness::Normal,
            uploads_enabled: false,
            upload_max_count: 50,
            upload_max_mb: 40,
            uploads_until: None,
        }
    );
    let text = serde_json::to_string(&d).unwrap();
    for part in [
        r#""cleanup":"collapse""#,
        r#""people_strictness":"normal""#,
        r#""uploads_enabled":false"#,
        r#""upload_max_count":50"#,
        r#""upload_max_mb":40"#,
        r#""bg_face_ratio":0.33"#,
        r#""expires_at":null"#,
        r#""downloads_until":null"#,
        r#""uploads_until":null"#,
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
}

#[test]
fn feature_defaults_are_the_same_in_rust_and_web() {
    let web = include_str!("../../../web/shared/src/features.ts");
    // Through the JSON text, so an f32 prints as written (0.33, not 0.33000001...).
    let text = serde_json::to_string(&EventFeatures::default()).unwrap();
    let fields: serde_json::Map<String, Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(fields.len(), 13);
    for (name, value) in &fields {
        let line = format!("{name}: {value}");
        assert!(web.contains(&line), "{line} in {web}");
    }
}

#[test]
fn feature_patch_tells_null_from_absent() {
    let p: EventFeaturesPatch = serde_json::from_str(r#"{"expires_at":null}"#).unwrap();
    assert_eq!(p.expires_at, Some(None));
    let p: EventFeaturesPatch = serde_json::from_str("{}").unwrap();
    assert_eq!(p.expires_at, None);
    let p: EventFeaturesPatch = serde_json::from_str(r#"{"expires_at":5}"#).unwrap();
    assert_eq!(p.expires_at, Some(Some(5)));
}

#[test]
fn new_optional_fields_are_omitted() {
    let event = EventPublic {
        slug: "party".into(),
        name: "Party".into(),
        has_cover: false,
        theme: Theme::Ledger,
        status: EventStatus::Open,
        require_contact: false,
        allow_all_photos: true,
        download_mode: DownloadMode::Originals,
        session: None,
        derivative_rev: Some(1),
        expires_at: None,
        expired: None,
        downloads_closed: None,
        uploads_open: None,
    };
    let v = json(&event);
    for key in ["expires_at", "expired", "downloads_closed", "uploads_open"] {
        assert!(v.get(key).is_none(), "{key} in {v}");
    }
    let models = ModelsStatus {
        state: ModelsState::Ready,
        files: vec![],
        provider: None,
        error: None,
        extras: None,
    };
    assert!(json(&models).get("extras").is_none(), "{}", json(&models));
}

#[test]
fn strictness_and_limits() {
    assert_eq!(Strictness::Strict.idx(), 0);
    assert_eq!(Strictness::Normal.idx(), 1);
    assert_eq!(Strictness::Loose.idx(), 2);
    const { assert!(UPLOAD_BODY_HARD_MAX < 100_000_000) };
    const { assert!((UPLOAD_MAX_MB_LIMIT as usize) * 1024 * 1024 < UPLOAD_BODY_HARD_MAX) };
    let (s, l) = (Strictness::Strict.idx(), Strictness::Loose.idx());
    assert!(BURST_DHASH_MAX[s] < BURST_DHASH_MAX[1] && BURST_DHASH_MAX[1] < BURST_DHASH_MAX[l]);
    assert!(
        BLUR_SEVERE_BELOW[s] < BLUR_SEVERE_BELOW[1] && BLUR_SEVERE_BELOW[1] < BLUR_SEVERE_BELOW[l]
    );
    assert!(HIDE_MARGIN[s] > HIDE_MARGIN[1] && HIDE_MARGIN[1] > HIDE_MARGIN[l]);
    const { assert!(EYE_CLOSED_BELOW < EYE_OPEN_ABOVE) };
}

#[test]
fn upload_prefix_is_a_hidden_folder() {
    assert!(UPLOAD_PREFIX.starts_with('.'), "{UPLOAD_PREFIX}");
    assert!(UPLOAD_PREFIX.ends_with('/'), "{UPLOAD_PREFIX}");
}

#[test]
fn new_enum_wire_names() {
    assert_eq!(json(&CleanupMode::CollapseHide), json!("collapse_hide"));
    assert_eq!(json(&Strictness::Loose), json!("loose"));
    assert_eq!(json(&EyeState::Unknown), json!("unknown"));
    assert_eq!(json(&PhotoFilter::InBurst), json!("in_burst"));
    assert_eq!(json(&PhotoFilter::Hidden), json!("hidden"));
    assert_eq!(json(&UploadStatus::Rejected), json!("rejected"));
    assert_eq!(json(&LogKind::Upload), json!("upload"));
}
