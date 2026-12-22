//! Test harness shared by the server's tests (core, guest API, admin API).
//!
//! `test_app()` builds a full `AppState` over an in-memory store with the fake analyzer loaded,
//! a fake tunnel and admin password `admin-pw`; requests go through `call` (tower `oneshot`).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, header};
use axum::response::{IntoResponse, Response};
use axum_extra::extract::cookie::{Cookie, Key, SignedCookieJar};
use http_body_util::BodyExt;
use pf_core::config::{ADMIN_SESSION_DAYS, DEFAULT_PORT};
use pf_core::fake::FakeAnalyzer;
use pf_core::traits::FaceAnalyzer;
use pf_core::types::{AnalyzeOpts, PhotoId};
use pf_store::{EventRow, NewEvent, NewFace, NewGuest, NewPhoto, Store};
use pf_tunnel::TunnelManager;
use tower::ServiceExt;

use crate::auth::{admin_cookie, guest_cookie, hash_password, new_token};
use crate::config::{ServerConfig, Surface, keys};
use crate::error::now;
use crate::models_task::{ModelsJob, load_models};
use crate::router::build_router;
use crate::state::AppState;

/// The socket address every test request appears to come from.
pub const TEST_PEER: ([u8; 4], u16) = ([127, 0, 0, 1], 40_000);
pub const ADMIN_PASSWORD: &str = "admin-pw";
/// What [`TestApp::seed_photo`] writes at a converted photo's `rel_path`: stands in for the
/// HEIC source, which no guest route may ever return.
pub const HEIC_SOURCE: &[u8] = b"HEIC-SOURCE-BYTES";

pub struct TestApp {
    pub state: AppState,
    pub local: Router,
    pub public: Router,
    /// Holds `data/` (the data dir) and `photos/<slug>/` (seeded photo folders).
    pub dir: tempfile::TempDir,
}

/// One seeded photo: a 300x200 PNG whose left two-thirds is `left` and right third `right`
/// (each non-black colour is one `FakeAnalyzer` face).
#[derive(Clone, Copy, Debug)]
pub struct SeedPhoto {
    pub rel_path: &'static str,
    pub left: [u8; 3],
    pub right: [u8; 3],
}

pub async fn test_app() -> TestApp {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).expect("data dir");
    let cfg = ServerConfig {
        models_dir: data_dir.join("models"),
        data_dir,
        bind: [127, 0, 0, 1].into(),
        port: DEFAULT_PORT,
        public_port: DEFAULT_PORT + 1,
        open_browser: false,
        start_in_tray: false,
        gallery_only: false,
        fake_analyzer: true,
        trust_private_proxy: false,
    };
    let store = Store::open_in_memory().expect("store");
    let tunnel = TunnelManager::fake("https://fake-demo.trycloudflare.com");
    let state = AppState::new(cfg, store, Key::generate(), tunnel, 2);
    load_models(ModelsJob {
        slot: state.analyzer.clone(),
        tracker: state.models.clone(),
        models_dir: state.cfg.models_dir.clone(),
        fake: true,
        detector: pf_core::api::DetectorModel::Scrfd10g,
        use_directml: false,
        threads: 1,
    })
    .await;
    let hash = hash_password(ADMIN_PASSWORD.into()).await.expect("hash");
    state
        .store
        .set_setting(keys::ADMIN_PASSWORD_HASH, &hash)
        .expect("admin password");
    let mut app = TestApp {
        local: Router::new(),
        public: Router::new(),
        state,
        dir,
    };
    app.rebuild_routers();
    app
}

/// Sends one request through `router`.
pub async fn call(router: &Router, req: Request<Body>) -> Response {
    router.clone().oneshot(req).await.expect("infallible")
}

pub async fn body_bytes(resp: Response) -> Bytes {
    resp.into_body().collect().await.expect("body").to_bytes()
}

pub async fn body_json(resp: Response) -> serde_json::Value {
    let bytes = body_bytes(resp).await;
    serde_json::from_slice(&bytes)
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(&bytes)))
}

fn mtime_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

impl TestApp {
    /// Rebuilds `local` and `public` from `state`, e.g. after swapping a service in a test
    /// (an empty analyzer slot, a one-worker selfie queue).
    pub fn rebuild_routers(&mut self) {
        let peer = MockConnectInfo(SocketAddr::from(TEST_PEER));
        self.local = build_router(self.state.clone(), Surface::Local).layer(peer);
        self.public = build_router(self.state.clone(), Surface::Public).layer(peer);
    }

    /// `<dir>/photos/<slug>`.
    pub fn photo_dir(&self, slug: &str) -> PathBuf {
        self.dir.path().join("photos").join(slug)
    }

    /// Creates an event (slug = `slugify(name)`) whose folder holds `photos`, indexed with the
    /// fake analyzer: photo + face rows, thumbnail and preview files in the cache.
    pub async fn seed_event(&self, name: &str, password: &str, photos: &[SeedPhoto]) -> EventRow {
        let slug = pf_services::slugify(name);
        let photo_dir = self.photo_dir(&slug);
        std::fs::create_dir_all(&photo_dir).expect("photo dir");
        let password_hash = hash_password(password.into()).await.expect("hash");
        let store = &self.state.store;
        let event = store
            .create_event(NewEvent {
                slug,
                name: name.into(),
                photo_dir: photo_dir.to_string_lossy().into_owned(),
                password_hash,
                created_at: now(),
            })
            .expect("create event");
        for p in photos {
            self.seed_photo(&event, *p, false);
        }
        event
    }

    /// Adds one photo to `event` as [`Self::seed_event`] does and returns its id.
    ///
    /// With `converted` it is left the way the indexer leaves a HEIC: the file at `rel_path`
    /// holds [`HEIC_SOURCE`] (not image data), a real JPEG copy sits at
    /// `pf_indexer::full_copy_path`, and the row has `converted = true`.
    pub fn seed_photo(&self, event: &EventRow, p: SeedPhoto, converted: bool) -> PhotoId {
        let store = &self.state.store;
        let cache = self.state.cache_dir();
        let path = Path::new(&event.photo_dir).join(p.rel_path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("subdir");
        pf_core::testing::write_color_png(&path, 300, 200, p.left, p.right);
        let img = pf_imaging::load_oriented(&path).expect("decode");
        let d = pf_imaging::make_derivatives(&img).expect("derivatives");
        let full = converted.then(|| {
            std::fs::write(&path, HEIC_SOURCE).expect("source");
            // Any real JPEG stands in for the copy; the preview is one.
            d.preview.clone()
        });
        let faces = FakeAnalyzer
            .analyze(&img, &AnalyzeOpts::INDEX)
            .expect("analyze");
        let faces: Vec<NewFace> = faces
            .into_iter()
            .map(|f| NewFace {
                bbox: f.bbox,
                det_score: f.det_score,
                embedding: f.embedding,
                signals: None,
            })
            .collect();
        let (photo_id, _) = store
            .insert_photo(
                NewPhoto {
                    event_id: event.id,
                    rel_path: p.rel_path.into(),
                    file_size: std::fs::metadata(&path).expect("meta").len(),
                    mtime_ms: mtime_ms(&path),
                    width: img.width(),
                    height: img.height(),
                    indexed_at: now(),
                    converted,
                    analysis: None,
                },
                &faces,
            )
            .expect("insert photo");
        let (thumb, preview) = pf_indexer::cache_paths(&cache, event.id, photo_id);
        let mut files = vec![(thumb, d.thumb), (preview, d.preview)];
        if let Some(full) = full {
            files.push((pf_indexer::full_copy_path(&cache, event.id, photo_id), full));
        }
        for (file, bytes) in files {
            std::fs::create_dir_all(file.parent().expect("parent")).expect("cache dir");
            std::fs::write(file, bytes).expect("cache file");
        }
        photo_id
    }

    /// Signs `cookie` with the app key; returns `name=<signed value>` for a `Cookie` header.
    pub fn sign_cookie(&self, cookie: Cookie<'static>) -> String {
        let jar = SignedCookieJar::new(self.state.cookie_key.clone()).add(cookie);
        let resp = (jar, ()).into_response();
        let set = resp.headers()[header::SET_COOKIE]
            .to_str()
            .expect("ascii cookie");
        set.split(';').next().expect("name=value").to_string()
    }

    /// A fresh admin session: `pf_admin=<signed>`.
    pub async fn admin_cookie(&self) -> String {
        let (token, hash) = new_token();
        let t = now();
        self.state
            .store
            .create_admin_session(&hash, t, t + ADMIN_SESSION_DAYS * 86_400)
            .expect("admin session");
        self.sign_cookie(admin_cookie(token, false))
    }

    /// Creates a guest of the `slug` event: `pf_guest=<signed>`.
    pub async fn guest_cookie(&self, slug: &str, name: &str) -> String {
        let event = self
            .state
            .store
            .get_event_by_slug(slug)
            .expect("store")
            .unwrap_or_else(|| panic!("no event {slug}"));
        let (token, hash) = new_token();
        self.state
            .store
            .create_guest(NewGuest {
                event_id: event.id,
                name: name.into(),
                contact: Default::default(),
                token_hash: hash,
                password_version: event.password_version,
                ip: Some("127.0.0.1".into()),
                country: None,
                user_agent: None,
                now: now(),
                link_id: None,
            })
            .expect("guest");
        self.sign_cookie(guest_cookie(slug, token, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn seed_event_creates_rows_and_cache() {
        let app = test_app().await;
        let ev = app
            .seed_event(
                "Asha & Rohan",
                "secret",
                &[
                    SeedPhoto {
                        rel_path: "r1.png",
                        left: [255, 0, 0],
                        right: [255, 0, 0],
                    },
                    SeedPhoto {
                        rel_path: "sub dir/rg.png",
                        left: [255, 0, 0],
                        right: [0, 255, 0],
                    },
                ],
            )
            .await;
        assert_eq!(ev.slug, "asha-rohan");
        let counts = app.state.store.event_counts(ev.id).unwrap();
        assert_eq!((counts.photos, counts.faces), (2, 3));
        assert!(crate::auth::verify_password("secret".into(), ev.password_hash.clone()).await);
        for p in app.state.store.list_photos(ev.id, 0, 10).unwrap() {
            assert_eq!((p.width, p.height), (300, 200));
            assert!(
                std::path::Path::new(&ev.photo_dir)
                    .join(&p.rel_path)
                    .is_file()
            );
            let (thumb, preview) =
                pf_indexer::cache_paths(&app.state.cfg.data_dir.join("cache"), ev.id, p.id);
            assert!(thumb.is_file(), "{}", thumb.display());
            assert!(preview.is_file(), "{}", preview.display());
        }
        // The admin password is set and the fake analyzer is loaded.
        let hash = app
            .state
            .store
            .get_setting("admin_password_hash")
            .unwrap()
            .unwrap();
        assert!(crate::auth::verify_password("admin-pw".into(), hash).await);
        assert!(app.state.analyzer.get().is_some());

        // A converted photo: HEIC stand-in at the source, a real JPEG copy in the cache.
        let rel_path = "sub dir/IMG_1.HEIC";
        let seed = SeedPhoto {
            rel_path,
            left: [0, 0, 255],
            right: [0, 0, 255],
        };
        let id = app.seed_photo(&ev, seed, true);
        let row = app.state.store.get_photo(ev.id, id).unwrap().unwrap();
        assert!(row.converted);
        let source = Path::new(&ev.photo_dir).join(rel_path);
        assert_eq!(std::fs::read(source).unwrap(), HEIC_SOURCE);
        let copy = std::fs::read(pf_indexer::full_copy_path(
            &app.state.cache_dir(),
            ev.id,
            id,
        ));
        assert!(pf_imaging::decode_oriented(&copy.unwrap(), u64::MAX).is_ok());
        assert_eq!(
            app.state.models.status().state,
            pf_core::api::ModelsState::Ready
        );
    }
}
