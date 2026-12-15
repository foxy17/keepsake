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
        passwordless: None,
        gallery_only: None,
        status: EventStatus::Open,
        require_contact: false,
        allow_all_photos: true,
        highlights: None,
        download_mode: DownloadMode::Originals,
        session: None,
        derivative_rev: None,
        expires_at: None,
        expired: None,
        downloads_closed: None,
        uploads_open: None,
        guest_family: None,
        cleanup: None,
        link_ok: None,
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
        passwordless: None,
        gallery_only: None,
        status: EventStatus::Open,
        require_contact: false,
        allow_all_photos: true,
        highlights: None,
        download_mode: DownloadMode::Originals,
        session: None,
        derivative_rev: Some(1),
        expires_at: None,
        expired: None,
        downloads_closed: None,
        uploads_open: None,
        guest_family: None,
        cleanup: None,
        link_ok: None,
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

// ---------------------------------------------------------------- phase 2

#[test]
fn scope_has_five_values() {
    for (text, scope) in [
        ("mine", Scope::Mine),
        ("all", Scope::All),
        ("highlights", Scope::Highlights),
        ("family", Scope::Family),
        ("family_album", Scope::FamilyAlbum),
        ("together", Scope::Together),
        ("link", Scope::Link),
    ] {
        let parsed: Scope = serde_json::from_value(json!(text)).unwrap();
        assert_eq!(parsed, scope, "{text}");
        assert_eq!(json(&scope), json!(text));
    }
    let q: PhotosQuery =
        serde_json::from_str(r#"{"scope":"family","offset":0,"show_hidden":true}"#).unwrap();
    assert_eq!((q.scope, q.show_hidden), (Scope::Family, Some(true)));
}

#[test]
fn collapsed_items_serialise_without_empty_fields() {
    let plain = PhotoItem {
        id: 3,
        width: 30,
        height: 20,
        score: None,
        similar: None,
        hidden: None,
    };
    assert_eq!(
        json(&plain),
        json!({"id":3,"width":30,"height":20,"score":null})
    );
    let lead = PhotoItem {
        id: 2,
        score: Some(0.5),
        similar: Some(vec![plain.clone()]),
        ..plain.clone()
    };
    assert_eq!(
        json(&lead),
        json!({"id":2,"width":30,"height":20,"score":0.5,
               "similar":[{"id":3,"width":30,"height":20,"score":null}]})
    );
    let shown = PhotoItem {
        hidden: Some(true),
        ..plain.clone()
    };
    assert_eq!(json(&shown)["hidden"], json!(true));
    let back: PhotoItem = serde_json::from_value(json(&lead)).unwrap();
    assert_eq!(back, lead);

    let page = PhotoPage {
        items: vec![],
        total: 0,
        next_offset: None,
        hidden_count: None,
        family_album: None,
        all_count: None,
    };
    assert_eq!(
        json(&page),
        json!({"items":[],"total":0,"next_offset":null})
    );
    let page = PhotoPage {
        hidden_count: Some(2),
        all_count: Some(9),
        ..page
    };
    assert_eq!(
        (
            json(&page)["hidden_count"].clone(),
            json(&page)["all_count"].clone()
        ),
        (json!(2), json!(9))
    );
}

#[test]
fn new_guest_fields_are_omitted_when_absent() {
    let info = GuestSessionInfo {
        name: "Asha".into(),
        has_selfie: true,
        family_count: None,
        link_label: None,
    };
    assert_eq!(json(&info), json!({"name":"Asha","has_selfie":true}));
    let event = EventPublic {
        slug: "party".into(),
        name: "Party".into(),
        has_cover: false,
        theme: Theme::Ledger,
        passwordless: None,
        gallery_only: None,
        status: EventStatus::Open,
        require_contact: false,
        allow_all_photos: true,
        highlights: None,
        download_mode: DownloadMode::Originals,
        session: None,
        derivative_rev: None,
        expires_at: None,
        expired: None,
        downloads_closed: None,
        uploads_open: None,
        guest_family: None,
        cleanup: None,
        link_ok: None,
    };
    let v = json(&event);
    for key in ["guest_family", "cleanup", "link_ok"] {
        assert!(v.get(key).is_none(), "{key} in {v}");
    }
    let enter: EnterRequest =
        serde_json::from_str(r#"{"name":"A","contact":null,"password":"pw"}"#).unwrap();
    assert_eq!(enter.link, None);
    let enter: EnterRequest =
        serde_json::from_str(r#"{"name":"A","contact":null,"password":"pw","link":"tok"}"#)
            .unwrap();
    assert_eq!(enter.link.as_deref(), Some("tok"));
    let not_me: NotMeRequest = serde_json::from_str(r#"{"photo_id":4,"not_me":true}"#).unwrap();
    assert_eq!((not_me.photo_id, not_me.not_me), (4, true));
    assert_eq!(
        json(&FamilyInfo { count: 1, max: 6 }),
        json!({"count":1,"max":6})
    );
}

#[test]
fn split_request_json() {
    let r: SplitRequest = serde_json::from_str(r#"{"face_ids":[1],"to":"new"}"#).unwrap();
    assert_eq!(
        (r.face_ids, r.to, r.person_id),
        (vec![1], SplitTo::New, None)
    );
    let r: SplitRequest =
        serde_json::from_str(r#"{"face_ids":[1,2],"to":"person","person_id":7}"#).unwrap();
    assert_eq!((r.to, r.person_id), (SplitTo::Person, Some(7)));
    assert_eq!(json(&SplitTo::Nobody), json!("nobody"));
    assert_eq!(
        json(&SplitResult { person_id: None }),
        json!({"person_id":null})
    );
}

#[test]
fn person_patch_tells_null_from_absent() {
    let p: PersonPatch = serde_json::from_str(r#"{"name":null}"#).unwrap();
    assert_eq!(p.name, Some(None));
    let p: PersonPatch = serde_json::from_str("{}").unwrap();
    assert_eq!(p, PersonPatch::default());
    let p: PersonPatch = serde_json::from_str(r#"{"name":"Nani","hidden":true}"#).unwrap();
    assert_eq!(
        (p.name, p.hidden, p.is_couple),
        (Some(Some("Nani".into())), Some(true), None)
    );
    // An absent name must not serialise as `null`, or it would read back as "clear the name".
    let p = PersonPatch {
        hidden: Some(false),
        ..Default::default()
    };
    assert!(json(&p).get("name").is_none(), "{}", json(&p));
    let back: PersonPatch = serde_json::from_value(json(&p)).unwrap();
    assert_eq!(back, p);

    let f: FamilyPatch = serde_json::from_str(r#"{"name":null}"#).unwrap();
    assert_eq!((f.name, f.status), (Some(None), None));
    let f: FamilyPatch = serde_json::from_str(r#"{"status":"accepted"}"#).unwrap();
    assert_eq!((&f.name, f.status), (&None, Some(FamilyStatus::Accepted)));
    assert!(json(&f).get("name").is_none(), "{}", json(&f));
}

#[test]
fn people_contract_json() {
    assert_eq!(json(&FamilyStatus::Dismissed), json!("dismissed"));
    assert_eq!(json(&PersonGroupFilter::WithOthers), json!("with_others"));
    assert_eq!(json(&PersonGroupFilter::Any), json!("any"));
    assert_eq!(json(&LinkKind::Family), json!("family"));
    let c: LinkCreate = serde_json::from_str(r#"{"kind":"person","target_id":3}"#).unwrap();
    assert_eq!((c.kind, c.target_id), (LinkKind::Person, 3));
    let m: MergeRequest = serde_json::from_str(r#"{"into":1,"from":[2,3]}"#).unwrap();
    assert_eq!((m.into, m.from), (1, vec![2, 3]));
    let d: DistinctRequest = serde_json::from_str(r#"{"a":1,"b":2}"#).unwrap();
    assert_eq!((d.a, d.b), (1, 2));
    let u: UnhideRequest = serde_json::from_str(r#"{"photo_ids":[5],"unhidden":true}"#).unwrap();
    assert_eq!((u.photo_ids, u.unhidden), (vec![5], true));
    let person = PersonSummary {
        id: 1,
        name: None,
        photo_count: 2,
        face_count: 3,
        hidden: false,
        is_couple: false,
        pinned: false,
        cover_face_id: Some(9),
    };
    let list = PeopleList {
        people: vec![person],
        suggestions: vec![MergeSuggestion {
            a: 1,
            b: 2,
            score: 0.5,
        }],
        families: vec![FamilySummary {
            selfie_access: None,
            id: 4,
            name: None,
            status: FamilyStatus::Suggested,
            person_ids: vec![1, 2],
        }],
        regrouping: false,
        ungrouped_faces: 7,
    };
    let back: PeopleList = serde_json::from_value(json(&list)).unwrap();
    assert_eq!(back, list);
    let link = ShareLink {
        id: 1,
        kind: LinkKind::Person,
        target_id: 1,
        label: "Photos picked for you".into(),
        path: "/e/party/?k=abc".into(),
        created_at: 5,
        revoked: false,
        visits: 0,
    };
    assert_eq!(json(&link)["path"], json!("/e/party/?k=abc"));
    let page = PersonFacePage {
        items: vec![PersonFace {
            face_id: 1,
            photo_id: 2,
        }],
        total: 1,
        next_offset: None,
    };
    let back: PersonFacePage = serde_json::from_value(json(&page)).unwrap();
    assert_eq!(back, page);
    assert_eq!(json(&UnhideResult { changed: 2 }), json!({"changed":2}));
    let photo = AdminPhoto {
        id: 1,
        rel_path: "a.jpg".into(),
        face_count: 0,
        excluded: false,
        burst_id: None,
        hidden: None,
        unhidden: None,
        all_hidden: None,
    };
    assert!(json(&photo).get("unhidden").is_none(), "{}", json(&photo));
}

#[test]
fn people_thresholds_are_ordered() {
    let (s, n, l) = (
        Strictness::Strict.idx(),
        Strictness::Normal.idx(),
        Strictness::Loose.idx(),
    );
    assert!(PEOPLE_COS[s] > PEOPLE_COS[n] && PEOPLE_COS[n] > PEOPLE_COS[l]);
    for c in PEOPLE_COS {
        assert!((0.35..=0.55).contains(&c), "{c}");
    }
    const { assert!(ATTACH_MIN_DET < SEED_MIN_DET) };
    const { assert!(PIN_REATTACH_MIN > PEOPLE_COS[0]) };
    const { assert!(PEOPLE_MIN_CORE >= 2 && PEOPLE_KNN >= PEOPLE_MIN_CORE) };
    const { assert!(GROUP_MIN_FACES >= 3 && FAMILY_MEMBERS_MAX == 6) };
    const { assert!(LINK_TOKEN_BYTES >= 16) };
    assert_eq!(PEOPLE_COS, [0.50, 0.45, 0.40]);
    assert_eq!(
        (
            SEED_MIN_DET,
            SEED_MIN_FACE_PX,
            SEED_MAX_YAW,
            SEED_MIN_BLUR,
            SEED_MIN_QUALITY
        ),
        (0.70, 80.0, 0.25, 40.0, 0.35)
    );
    assert_eq!((ATTACH_MIN_DET, ATTACH_MIN_EYE_PX), (0.50, 10.0));
    assert_eq!(
        (MERGE_SUGGEST_BELOW, PIN_REATTACH_MIN, PIN_FACES_PER_ACTION),
        (0.08, 0.60, 20)
    );
    assert_eq!((FAMILY_MAX_PEOPLE_IN_PHOTO, FAMILY_MIN_WEIGHT), (12, 1.5));
}
