//! End to end with the real face models: the whole app over HTTP, as the owner and a guest use it.
//!
//! Needs `assets/models` and `assets/sample-event` (`cargo xtask fetch-assets`). Run with
//! `cargo test -p photofinder --release -- --ignored real_models_end_to_end`.

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pf_server::ServerConfig;
use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};

const GUEST_PASSWORD: &str = "rose-garden";
const BUSH: &str = "George_W_Bush";

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|l| l.local_addr())
        .map(|a: SocketAddr| a.port())
        .expect("free port")
}

/// Two distinct free ports (dashboard, guests).
fn two_free_ports() -> (u16, u16) {
    loop {
        let (a, b) = (free_port(), free_port());
        if a != b {
            return (a, b);
        }
    }
}

fn client() -> Client {
    Client::builder()
        .cookie_store(true)
        .timeout(Duration::from_secs(120))
        .build()
        .expect("client")
}

async fn json_of(resp: Response, want: StatusCode) -> Value {
    let status = resp.status();
    let text = resp.text().await.expect("body");
    assert_eq!(status, want, "body: {text}");
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

/// Polls `url` (GET, JSON) until `done(body)` holds or `limit` passes.
async fn poll(c: &Client, url: &str, limit: Duration, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + limit;
    loop {
        let v = json_of(c.get(url).send().await.expect("poll"), StatusCode::OK).await;
        if done(&v) {
            return v;
        }
        assert!(
            Instant::now() < deadline,
            "timed out polling {url}; last {v}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Every file under `dir`, recursively.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).expect("read_dir").flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}

/// The entries of a stored (method 0) zip, read from its local file headers: `(name, bytes)`.
/// The server writes real sizes in every local header (no data descriptors), so this is enough.
fn stored_zip_entries(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    let u16_at = |i: usize| u16::from_le_bytes([zip[i], zip[i + 1]]) as usize;
    let u32_at = |i: usize| u32::from_le_bytes(zip[i..i + 4].try_into().unwrap()) as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i + 30 <= zip.len() && u32_at(i) == 0x0403_4b50 {
        assert_eq!(u16_at(i + 8), 0, "entries are stored, not compressed");
        assert_eq!(u16_at(i + 6) & 0x08, 0, "no data descriptor");
        let size = u32_at(i + 18);
        let (name_len, extra_len) = (u16_at(i + 26), u16_at(i + 28));
        let name_start = i + 30;
        let data_start = name_start + name_len + extra_len;
        let name = String::from_utf8(zip[name_start..name_start + name_len].to_vec()).unwrap();
        out.push((name, zip[data_start..data_start + size].to_vec()));
        i = data_start + size;
    }
    assert_eq!(
        u32_at(i),
        0x0201_4b50,
        "central directory follows the entries"
    );
    out
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs assets"]
async fn real_models_end_to_end() {
    let assets = pf_core::testing::assets_dir();
    let models_dir = assets.join("models");
    let photos_dir = assets.join("sample-event").join("photos");
    let selfie_path = assets
        .join("sample-event")
        .join("selfies")
        .join(format!("{BUSH}.jpg"));
    assert!(
        photos_dir.is_dir() && models_dir.is_dir(),
        "run `cargo xtask fetch-assets` first"
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let data_dir = tmp.path().join("data");
    let (port, public_port) = two_free_ports();
    let server = tokio::spawn(pf_server::run(ServerConfig {
        data_dir: data_dir.clone(),
        models_dir,
        bind: Ipv4Addr::LOCALHOST.into(),
        port,
        public_port,
        open_browser: false,
        start_in_tray: false,
        gallery_only: false,
        fake_analyzer: false,
        trust_private_proxy: false,
    }));
    let admin_base = format!("http://127.0.0.1:{port}/admin/api");
    let admin = client();
    let state_url = format!("{admin_base}/state");
    let deadline = Instant::now() + Duration::from_secs(30);
    while admin.get(&state_url).send().await.is_err() {
        assert!(Instant::now() < deadline, "server did not start");
        assert!(!server.is_finished(), "server stopped: {:?}", server.await);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // ---- owner: setup, models, event, index
    let resp = admin
        .post(format!("{admin_base}/setup"))
        .json(&json!({"password": "owner-password"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let models = poll(
        &admin,
        &format!("{admin_base}/models"),
        Duration::from_secs(120),
        |m| m["state"] != "loading" && m["state"] != "missing" && m["state"] != "downloading",
    )
    .await;
    assert_eq!(models["state"], "ready", "{models}");
    eprintln!("models ready on {}", models["provider"]);

    let event = json_of(
        admin
            .post(format!("{admin_base}/events"))
            .json(&json!({
                "name": "Sample Engagement",
                "photo_dir": photos_dir.to_string_lossy(),
                "password": GUEST_PASSWORD,
            }))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    let id = event["id"].as_i64().unwrap();
    let slug = event["slug"].as_str().unwrap().to_string();
    assert_eq!(slug, "sample-engagement");

    let started = Instant::now();
    json_of(
        admin
            .post(format!("{admin_base}/events/{id}/index"))
            .json(&json!({"action": "start"}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    let status = poll(
        &admin,
        &format!("{admin_base}/events/{id}/index"),
        Duration::from_secs(600),
        |s| s["state"] == "done" || s["state"] == "error",
    )
    .await;
    eprintln!(
        "indexed in {:.1}s: {status}",
        started.elapsed().as_secs_f32()
    );
    assert_eq!(status["state"], "done", "{status}");
    assert_eq!(
        (&status["total"], &status["done"], &status["errors"]),
        (&json!(293), &json!(293), &json!(0)),
        "{status}"
    );
    let event = json_of(
        admin
            .get(format!("{admin_base}/events/{id}"))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(event["photo_count"], 293);
    assert!(event["face_count"].as_u64().unwrap() >= 293, "{event}");

    // photo id -> rel_path, from the admin photo list (pages of at most 200).
    let mut rel_paths: HashMap<i64, String> = HashMap::new();
    let mut offset = Some(0);
    while let Some(o) = offset {
        let page = json_of(
            admin
                .get(format!(
                    "{admin_base}/events/{id}/photos?offset={o}&limit=200"
                ))
                .send()
                .await
                .unwrap(),
            StatusCode::OK,
        )
        .await;
        for item in page["items"].as_array().unwrap() {
            rel_paths.insert(
                item["id"].as_i64().unwrap(),
                item["rel_path"].as_str().unwrap().replace('\\', "/"),
            );
        }
        offset = page["next_offset"].as_u64();
    }
    assert_eq!(rel_paths.len(), 293);

    // ---- guest on the public port: enter, selfie, matches
    let guest_base = format!("http://127.0.0.1:{public_port}/e/{slug}/api");
    let guest = client();
    let info = json_of(
        guest
            .post(format!("{guest_base}/enter"))
            .json(&json!({"name": "George", "contact": null, "password": GUEST_PASSWORD}))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(info["has_selfie"], false);

    let selfie = std::fs::read(&selfie_path).expect("selfie");
    let searched = Instant::now();
    let form = reqwest::multipart::Form::new().part(
        "selfie",
        reqwest::multipart::Part::bytes(selfie.clone())
            .file_name("selfie.jpg")
            .mime_str("image/jpeg")
            .unwrap(),
    );
    let ticket = json_of(
        guest
            .post(format!("{guest_base}/selfie"))
            .multipart(form)
            .send()
            .await
            .unwrap(),
        StatusCode::ACCEPTED,
    )
    .await;
    let ticket = ticket["ticket"].as_str().unwrap().to_string();
    let done = poll(
        &guest,
        &format!("{guest_base}/selfie/{ticket}"),
        Duration::from_secs(60),
        |s| s["state"] == "done" || s["state"] == "failed",
    )
    .await;
    let ids = json_of(
        guest
            .get(format!("{guest_base}/photo-ids?scope=mine"))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    eprintln!(
        "selfie search end to end: {} ms",
        searched.elapsed().as_millis()
    );
    assert_eq!(done["state"], "done", "{done}");
    let mine: Vec<i64> = ids["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    assert_eq!(done["match_count"], json!(mine.len()));

    let labelled: HashSet<String> = (2..=25).map(|n| format!("{BUSH}_{n:04}.jpg")).collect();
    let (mut bush_hits, mut other_hits) = (0, 0);
    for pid in &mine {
        let rel = &rel_paths[pid];
        if labelled.contains(rel) {
            bush_hits += 1;
        } else {
            eprintln!("non-labelled match: {rel}");
            other_hits += 1;
        }
    }
    eprintln!("George_W_Bush: {bush_hits}/24 found, {other_hits} other photos");
    assert!(bush_hits >= 20, "found {bush_hits} of 24");
    assert!(other_hits <= 2, "{other_hits} false matches");

    // ---- the group photo plus two matches, as one zip with the original bytes
    let group = *rel_paths
        .iter()
        .find(|(_, r)| r.as_str() == "group/t1.jpg")
        .expect("group photo")
        .0;
    let picked: Vec<i64> = std::iter::once(group)
        .chain(mine.iter().copied().filter(|p| *p != group).take(2))
        .collect();
    assert_eq!(picked.len(), 3);
    let ids_field = picked
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let resp = guest
        .post(format!("{guest_base}/zip"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!("ids={ids_field}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()["content-type"], "application/zip");
    let zip = resp.bytes().await.unwrap();
    let entries = stored_zip_entries(&zip);
    assert_eq!(
        entries.len(),
        3,
        "{:?}",
        entries.iter().map(|e| &e.0).collect::<Vec<_>>()
    );
    let mut want: Vec<Vec<u8>> = picked
        .iter()
        .map(|p| std::fs::read(photos_dir.join(&rel_paths[p])).unwrap())
        .collect();
    let mut got: Vec<Vec<u8>> = entries.into_iter().map(|e| e.1).collect();
    want.sort();
    got.sort();
    assert!(
        got == want,
        "zip entries are the original files, byte for byte"
    );

    // ---- privacy: the selfie never reaches the disk (whole file, or any 4 KiB slice of it)
    let probe_at = selfie.len() / 2;
    let slice = &selfie[probe_at..(probe_at + 4096).min(selfie.len())];
    for f in files_under(&data_dir) {
        let Ok(bytes) = std::fs::read(&f) else {
            continue; // e.g. the database file held open
        };
        assert!(bytes != selfie, "selfie stored as {}", f.display());
        assert!(
            !bytes.windows(slice.len()).any(|w| w == slice),
            "selfie bytes inside {}",
            f.display()
        );
    }

    server.abort();
}

#[tokio::test]
async fn changing_ports_keeps_the_session_and_rejects_a_busy_guest_port() {
    fn reserve_pair() -> (TcpListener, TcpListener) {
        loop {
            let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            if let Some(port) = first.local_addr().unwrap().port().checked_add(1)
                && let Ok(second) = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            {
                return (first, second);
            }
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path();
    let old = reserve_pair();
    let port = old.0.local_addr().unwrap().port();
    let (dashboard, guest) = reserve_pair();
    let next = dashboard.local_addr().unwrap().port();
    let db = data.join("photofinder.db");
    pf_store::Store::open(&db)
        .unwrap()
        .set_setting("port", &port.to_string())
        .unwrap();
    drop(old);
    let server = tokio::spawn(pf_server::run(ServerConfig {
        data_dir: data.to_owned(),
        models_dir: data.join("models"),
        bind: Ipv4Addr::LOCALHOST.into(),
        port: 0,
        public_port: 0,
        open_browser: false,
        start_in_tray: false,
        gallery_only: false,
        fake_analyzer: true,
        trust_private_proxy: false,
    }));
    let admin = client();
    let api = |p| format!("http://127.0.0.1:{p}/admin/api");
    let deadline = Instant::now() + Duration::from_secs(10);
    while admin
        .get(format!("{}/state", api(port)))
        .send()
        .await
        .is_err()
    {
        assert!(!server.is_finished() && Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(
        admin
            .post(format!("{}/setup", api(port)))
            .json(&json!({"password":"owner-password"}))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    drop(dashboard);
    let change = || {
        admin
            .patch(format!("{}/settings", api(port)))
            .json(&json!({"port":next}))
            .send()
    };
    assert_eq!(
        change().await.unwrap().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        pf_store::Store::open(&db)
            .unwrap()
            .get_setting("port")
            .unwrap(),
        Some(port.to_string())
    );
    drop(guest);
    let saved = json_of(change().await.unwrap(), StatusCode::OK).await;
    assert_eq!(saved["port"], next);
    let live = json_of(
        admin
            .get(format!("{}/tunnel", api(next)))
            .send()
            .await
            .unwrap(),
        StatusCode::OK,
    )
    .await;
    assert_eq!(live["public_port"], next + 1);
    assert_eq!(
        admin
            .get(format!("{}/state", api(next + 1)))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        pf_store::Store::open(&db)
            .unwrap()
            .get_setting("port")
            .unwrap(),
        Some(next.to_string())
    );
    server.abort();
    let _ = server.await;
}
