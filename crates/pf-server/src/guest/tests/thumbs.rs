//! `GET /thumbs`: many thumbnails in one response. A batch never holds anything the single
//! thumbnail route would refuse, and a refused id looks the same whatever the reason.

use pf_core::config::{THUMB_BATCH_CONTENT_TYPE, THUMB_BATCH_MAGIC, THUMB_BATCH_MAX};

use super::*;

const NO_STORE: &str = "private, no-store";

async fn batch(router: &Router, slug: &str, cookie: Option<&str>, query: &str) -> Response {
    get(router, &format!("/e/{slug}/api/thumbs?{query}"), cookie).await
}

async fn batch_ids(app: &TestApp, cookie: &str, ids: &[i64]) -> Response {
    let resp = batch(
        &app.local,
        "alpha",
        Some(cookie),
        &format!("ids={}", ids_csv(ids)),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK, "thumbs for {ids:?}");
    resp
}

/// `(photo id, bytes)` of every record, in order; checks the magic, the count and that nothing
/// trails the last record.
fn parse_batch(bytes: &[u8]) -> Vec<(i64, Vec<u8>)> {
    assert!(bytes.len() >= 6, "batch too short: {} bytes", bytes.len());
    assert_eq!(bytes[..4], THUMB_BATCH_MAGIC, "magic");
    let count = usize::from(u16_at_be(bytes, 4));
    let mut at = 6;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let id = u64::from_be_bytes(bytes[at..at + 8].try_into().unwrap());
        let len = u32::from_be_bytes(bytes[at + 8..at + 12].try_into().unwrap()) as usize;
        at += 12;
        out.push((i64::try_from(id).unwrap(), bytes[at..at + len].to_vec()));
        at += len;
    }
    assert_eq!(at, bytes.len(), "bytes after the last of {count} records");
    out
}

fn u16_at_be(b: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([b[i], b[i + 1]])
}

async fn records(app: &TestApp, cookie: &str, ids: &[i64]) -> Vec<(i64, Vec<u8>)> {
    parse_batch(&body_bytes(batch_ids(app, cookie, ids).await).await)
}

fn thumb_file(fx: &Fx, ev: &EventRow, id: i64) -> std::path::PathBuf {
    pf_indexer::cache_paths(&fx.app.state.cache_dir(), ev.id, id).0
}

fn cache_control(resp: &Response) -> &str {
    resp.headers()[header::CACHE_CONTROL].to_str().unwrap()
}

/// Marks (or unmarks) the photos at `rels` of event alpha as not shared.
fn exclude(fx: &Fx, rels: &[&str], on: bool) {
    let ids: Vec<i64> = rels.iter().map(|r| fx.id(&fx.a, r)).collect();
    fx.app
        .state
        .store
        .set_photos_excluded(fx.a.id, &ids, on, 0)
        .unwrap();
}

fn allow_all(fx: &Fx, on: bool) {
    fx.update(
        &fx.a,
        EventUpdate {
            allow_all_photos: Some(on),
            ..Default::default()
        },
    );
}

/// The ids of `records` that carry bytes.
fn present(records: &[(i64, Vec<u8>)]) -> Vec<i64> {
    records
        .iter()
        .filter(|(_, b)| !b.is_empty())
        .map(|(id, _)| *id)
        .collect()
}

#[tokio::test]
async fn batch_returns_thumbnails_in_request_order() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let (r1, rg) = (fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "rg.png"));

    let resp = batch_ids(&fx.app, &cookie, &[rg, r1]).await;
    assert_eq!(
        resp.headers()[header::CONTENT_TYPE],
        THUMB_BATCH_CONTENT_TYPE
    );
    assert_eq!(THUMB_BATCH_CONTENT_TYPE, "application/vnd.keepsake.thumbs");
    let length: usize = resp.headers()[header::CONTENT_LENGTH]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let body = body_bytes(resp).await;
    assert_eq!(length, body.len());
    let got = parse_batch(&body);
    let want = vec![
        (rg, std::fs::read(thumb_file(&fx, &fx.a, rg)).unwrap()),
        (r1, std::fs::read(thumb_file(&fx, &fx.a, r1)).unwrap()),
    ];
    assert!(want.iter().all(|(_, b)| !b.is_empty()));
    assert_eq!(got, want);

    // A repeated id is sent once, where it first appears.
    let resp = batch(
        &fx.app.local,
        "alpha",
        Some(&cookie),
        &format!("ids={r1},{r1},{rg}"),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let ids: Vec<i64> = parse_batch(&body_bytes(resp).await)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(ids, vec![r1, rg]);

    // The revision parameter changes nothing.
    let resp = batch(
        &fx.app.local,
        "alpha",
        Some(&cookie),
        &format!("ids={rg},{r1}&v=3"),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_bytes(resp).await, body);
}

#[tokio::test]
async fn batch_requires_a_live_session() {
    let fx = fixture().await;
    let r1 = fx.id(&fx.a, "r1.png");
    let beta = fx.cookie(&fx.b, "Bea").await;
    let revoked = fx.cookie(&fx.a, "Revoked").await;
    let stale = fx.cookie(&fx.a, "Stale").await;

    /// The batch and the single route answer `cookie` with `status` and the same JSON body.
    async fn refused_alike(fx: &Fx, cookie: Option<&str>, r1: i64, status: StatusCode, code: &str) {
        let many = batch(&fx.app.public, "alpha", cookie, &format!("ids={r1}")).await;
        let one = get(
            &fx.app.public,
            &format!("/e/alpha/api/photos/{r1}/thumb"),
            cookie,
        )
        .await;
        assert_eq!((many.status(), one.status()), (status, status), "{code}");
        let many = body_json(many).await;
        assert_eq!(many["error"], code);
        assert_eq!(many, body_json(one).await, "{code}");
    }

    refused_alike(&fx, None, r1, StatusCode::UNAUTHORIZED, "unauthorized").await;
    refused_alike(
        &fx,
        Some(&beta),
        r1,
        StatusCode::UNAUTHORIZED,
        "unauthorized",
    )
    .await;

    let guest = fx
        .app
        .state
        .store
        .list_guests(Some(fx.a.id))
        .unwrap()
        .into_iter()
        .find(|g| g.guest.name == "Revoked")
        .unwrap()
        .guest
        .id;
    fx.app
        .state
        .store
        .revoke_guest(guest, crate::error::now())
        .unwrap();
    refused_alike(
        &fx,
        Some(&revoked),
        r1,
        StatusCode::UNAUTHORIZED,
        "signed_out",
    )
    .await;

    fx.update(
        &fx.a,
        EventUpdate {
            password_hash: Some(crate::auth::hash_password("new-pw".into()).await.unwrap()),
            ..Default::default()
        },
    );
    refused_alike(
        &fx,
        Some(&stale),
        r1,
        StatusCode::UNAUTHORIZED,
        "password_changed",
    )
    .await;

    // A guest who entered after the password change, then the event closes.
    let fresh = set_cookie(&enter(&fx.app.local, "alpha", "Fresh", "new-pw").await);
    fx.update(
        &fx.a,
        EventUpdate {
            status: Some(EventStatus::Closed),
            ..Default::default()
        },
    );
    refused_alike(&fx, Some(&fresh), r1, StatusCode::FORBIDDEN, "event_closed").await;
}

#[tokio::test]
async fn refused_ids_are_absent_and_indistinguishable() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let (r1, r2) = (fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "r2.png"));
    let b1 = fx.id(&fx.b, "b1.png");
    exclude(&fx, &["r2.png"], true);
    let log_before = fx.log(&fx.a).len();

    let resp = batch_ids(&fx.app, &cookie, &[r1, r2, 999_999, b1]).await;
    assert_eq!(cache_control(&resp), NO_STORE);
    let got = parse_batch(&body_bytes(resp).await);
    assert_eq!(
        got,
        vec![
            (r1, std::fs::read(thumb_file(&fx, &fx.a, r1)).unwrap()),
            (r2, Vec::new()),
            (999_999, Vec::new()),
            (b1, Vec::new()),
        ]
    );

    let log = fx.log(&fx.a);
    assert_eq!(log.len(), log_before, "a batch writes no log row");
    assert!(
        log.iter()
            .all(|row| !row.detail.to_string().contains(&r2.to_string())),
        "a log row names r2"
    );
}

#[tokio::test]
async fn batch_follows_the_allowed_set() {
    let fx = fixture().await;
    allow_all(&fx, false);
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let rels = ["r1.png", "r2.png", "rg.png", "g1.png", "k.png"];
    let ids: Vec<i64> = rels.iter().map(|r| fx.id(&fx.a, r)).collect();
    let [r1, r2, rg, ..] = ids[..] else {
        unreachable!()
    };

    // Before a selfie nothing opens.
    let got = records(&fx.app, &cookie, &ids).await;
    assert_eq!(got.len(), ids.len());
    assert!(present(&got).is_empty());

    selfie(&fx.app, &cookie, RED, RED).await;
    let got = records(&fx.app, &cookie, &ids).await;
    assert_eq!(present(&got), vec![r1, r2, rg]);

    // Excluding a photo removes it at once, though the allowed set still holds it.
    exclude(&fx, &["r2.png"], true);
    let guest = fx.app.state.store.list_guests(Some(fx.a.id)).unwrap()[0]
        .guest
        .id;
    assert!(fx.app.state.guest_mem.allowed(guest, r2));
    let got = records(&fx.app, &cookie, &ids).await;
    assert_eq!(present(&got), vec![r1, rg]);
}

#[tokio::test]
async fn batch_agrees_with_the_single_route_for_every_id() {
    for allow in [true, false] {
        let fx = fixture().await;
        allow_all(&fx, allow);
        let mut guests = Vec::new();
        for (name, face) in [("None", None), ("Red", Some(RED)), ("Green", Some(GREEN))] {
            let cookie = fx.cookie(&fx.a, name).await;
            if let Some(c) = face {
                selfie(&fx.app, &cookie, c, c).await;
            }
            guests.push((name, cookie));
        }
        exclude(&fx, &["r2.png"], true);

        let mut ids: Vec<i64> = ["r1.png", "r2.png", "rg.png", "g1.png", "k.png"]
            .iter()
            .map(|r| fx.id(&fx.a, r))
            .collect();
        ids.push(fx.id(&fx.b, "b1.png"));
        ids.push(999_999);

        for (name, cookie) in &guests {
            let got = records(&fx.app, cookie, &ids).await;
            assert_eq!(
                got.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
                ids,
                "{name}"
            );
            let mut served = 0;
            for (id, bytes) in got {
                let one = get(
                    &fx.app.local,
                    &format!("/e/alpha/api/photos/{id}/thumb"),
                    Some(cookie),
                )
                .await;
                let ok = one.status() == StatusCode::OK;
                let ctx = format!("allow_all {allow}, guest {name}, id {id}");
                assert_eq!(!bytes.is_empty(), ok, "{ctx}");
                if ok {
                    served += 1;
                    assert_eq!(bytes, body_bytes(one).await, "{ctx}");
                }
            }
            // Guard against a vacuous pass: someone must see something.
            if allow || *name == "Red" {
                assert!(served > 0, "allow_all {allow}, guest {name}");
            }
        }
    }
}

#[tokio::test]
async fn batch_rejects_bad_requests() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let too_many = ids_csv(&(1..=THUMB_BATCH_MAX as i64 + 1).collect::<Vec<_>>());
    let full = ids_csv(&(1..=THUMB_BATCH_MAX as i64).collect::<Vec<_>>());
    for query in [
        String::new(),
        "ids=".to_string(),
        "ids=1,x".to_string(),
        "ids=1,,2".to_string(),
        "ids=1,".to_string(),
        "ids=-1".to_string(),
        "ids=+1".to_string(),
        "ids=99999999999999999999".to_string(),
        format!("ids={too_many}"),
    ] {
        let resp = batch(&fx.app.local, "alpha", Some(&cookie), &query).await;
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY, "{query}");
        let body = body_json(resp).await;
        assert_eq!(body["error"], "invalid", "{query}");
        assert_eq!(body["message"], "Unrecognised query.", "{query}");
    }
    // No query string at all.
    let resp = get(&fx.app.local, "/e/alpha/api/thumbs", Some(&cookie)).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(resp).await, "invalid");

    // Exactly the maximum is fine, and so are repeats that leave it at the maximum.
    let resp = batch(
        &fx.app.local,
        "alpha",
        Some(&cookie),
        &format!("ids={full}"),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(parse_batch(&body_bytes(resp).await).len(), THUMB_BATCH_MAX);
    let resp = batch(
        &fx.app.local,
        "alpha",
        Some(&cookie),
        &format!("ids={full},1,2"),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn repeated_ids_are_capped() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let r1 = fx.id(&fx.a, "r1.png");
    let repeated = |n: usize| format!("ids={}", ids_csv(&vec![r1; n]));

    // Up to four tokens per allowed id, repeats included: one record.
    let resp = batch(
        &fx.app.local,
        "alpha",
        Some(&cookie),
        &repeated(4 * THUMB_BATCH_MAX),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(present(&parse_batch(&body_bytes(resp).await)), vec![r1]);

    // One more is refused like too many distinct ids.
    let resp = batch(
        &fx.app.local,
        "alpha",
        Some(&cookie),
        &repeated(4 * THUMB_BATCH_MAX + 1),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body = body_json(resp).await;
    assert_eq!(body["error"], "invalid");
    assert_eq!(body["message"], "Unrecognised query.");
}

#[tokio::test]
async fn complete_batch_is_immutable() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let ids: Vec<i64> = ["r1.png", "r2.png", "rg.png", "g1.png", "k.png"]
        .iter()
        .map(|r| fx.id(&fx.a, r))
        .collect();
    let resp = batch_ids(&fx.app, &cookie, &ids).await;
    assert_eq!(cache_control(&resp), IMMUTABLE);
    assert_eq!(present(&parse_batch(&body_bytes(resp).await)), ids);
}

#[tokio::test]
async fn missing_file_is_absent() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let (r1, rg) = (fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "rg.png"));
    std::fs::remove_file(thumb_file(&fx, &fx.a, r1)).unwrap();
    let resp = batch_ids(&fx.app, &cookie, &[r1, rg]).await;
    assert_eq!(cache_control(&resp), NO_STORE);
    let got = parse_batch(&body_bytes(resp).await);
    assert_eq!(got[0], (r1, Vec::new()));
    assert_eq!(present(&got), vec![rg]);
}

#[tokio::test]
async fn oversized_or_non_file_thumbnail_is_absent() {
    let fx = fixture().await;
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let (r1, rg) = (fx.id(&fx.a, "r1.png"), fx.id(&fx.a, "rg.png"));
    std::fs::write(thumb_file(&fx, &fx.a, r1), vec![0u8; (1 << 20) + 1]).unwrap();
    let rg_path = thumb_file(&fx, &fx.a, rg);
    std::fs::remove_file(&rg_path).unwrap();
    std::fs::create_dir(&rg_path).unwrap();
    let got = records(&fx.app, &cookie, &[r1, rg]).await;
    assert_eq!(got, vec![(r1, Vec::new()), (rg, Vec::new())]);
}

#[tokio::test]
async fn batch_is_served_in_view_only_mode_and_counted() {
    let fx = fixture().await;
    fx.update(
        &fx.a,
        EventUpdate {
            download_mode: Some(DownloadMode::None),
            ..Default::default()
        },
    );
    let cookie = fx.cookie(&fx.a, "Asha").await;
    let ids: Vec<i64> = ["r1.png", "rg.png"]
        .iter()
        .map(|r| fx.id(&fx.a, r))
        .collect();
    let log_before = fx.log(&fx.a).len();
    let meter_before = fx.app.state.meter.total();
    let resp = batch(
        &fx.app.public,
        "alpha",
        Some(&cookie),
        &format!("ids={}", ids_csv(&ids)),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_bytes(resp).await;
    assert_eq!(present(&parse_batch(&body)), ids);
    assert_eq!(fx.app.state.meter.total(), meter_before + body.len() as u64);
    assert_eq!(fx.log(&fx.a).len(), log_before);
}
