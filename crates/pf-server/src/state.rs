//! Shared application state handed to every handler.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::FromRef;
use axum_extra::extract::cookie::Key;
use pf_core::api::SelfieStatus;
use pf_core::config::{SELFIE_QUEUE_CAP, SELFIE_WORKERS};
use pf_core::{AnalyzerSlot, GraderSlot, InferenceGate};
use pf_indexer::{IndexManager, IndexerDeps};
use pf_search::SearchRegistry;
use pf_services::{BandwidthMeter, JobQueue, Presence, RateLimiter};
use pf_store::Store;
use pf_tunnel::TunnelManager;

use crate::config::ServerConfig;
use crate::guest_mem::GuestMemory;
use crate::inflight::InFlight;
use crate::models_task::ModelsTracker;
use crate::uploads::UploadGate;

#[derive(Clone)]
pub struct AppState {
    /// Startup configuration. Use the live ports after a dashboard change.
    pub cfg: Arc<ServerConfig>,
    pub(crate) ports: Option<Arc<crate::router::LivePorts>>,
    pub store: Store,
    pub analyzer: AnalyzerSlot,
    pub registry: Arc<SearchRegistry>,
    pub gate: Arc<InferenceGate>,
    pub indexer: Arc<IndexManager>,
    pub tunnel: Arc<TunnelManager>,
    pub limiter: Arc<RateLimiter>,
    pub presence: Arc<Presence>,
    pub meter: Arc<BandwidthMeter>,
    pub selfie_jobs: Arc<JobQueue<SelfieStatus>>,
    pub guest_mem: Arc<GuestMemory>,
    pub(crate) drive: Arc<crate::admin::drive::Drive>,
    pub(crate) listing: Arc<tokio::sync::Mutex<()>>,
    /// Guest requests in flight on the public listener (tunnel budget mode).
    pub inflight: Arc<InFlight>,
    pub models: Arc<ModelsTracker>,
    /// The extra models (eyes, quality, smile): empty until they are switched on and loaded.
    pub grader: GraderSlot,
    /// Download and load progress of the extra models.
    pub extras: Arc<ModelsTracker>,
    /// Guest uploads being received.
    pub upload_gate: Arc<UploadGate>,
    pub cookie_key: Key,
}

impl AppState {
    pub(crate) fn require_processing(&self) -> crate::error::ApiResult<()> {
        if self.cfg.gallery_only {
            return Err(crate::error::ApiError::new(
                axum::http::StatusCode::CONFLICT,
                "gallery_only",
                "Photo processing is unavailable in gallery-only mode.",
            ));
        }
        Ok(())
    }

    /// Wires up every service. The analyzer and grader slots start empty (the models task fills
    /// them); thumbnails and previews are cached under `<data_dir>/cache`, guest uploads kept
    /// under `<data_dir>/uploads`.
    pub fn new(
        cfg: ServerConfig,
        store: Store,
        cookie_key: Key,
        tunnel: Arc<TunnelManager>,
        index_threads: usize,
    ) -> Self {
        let analyzer = AnalyzerSlot::default();
        let grader = GraderSlot::default();
        let registry = SearchRegistry::new();
        let gate = InferenceGate::new();
        let indexer = IndexManager::new(IndexerDeps {
            store: store.clone(),
            analyzer: analyzer.clone(),
            registry: registry.clone(),
            gate: gate.clone(),
            cache_dir: cfg.data_dir.join("cache"),
            threads: index_threads.max(1).into(),
            uploads_dir: cfg.data_dir.join("uploads"),
            grader: grader.clone(),
        });
        Self {
            cfg: Arc::new(cfg),
            ports: None,
            store,
            analyzer,
            registry,
            gate,
            indexer,
            tunnel,
            limiter: RateLimiter::new(),
            presence: Presence::new(),
            meter: BandwidthMeter::new(),
            selfie_jobs: JobQueue::new(SELFIE_WORKERS, SELFIE_QUEUE_CAP),
            guest_mem: GuestMemory::new(),
            drive: Arc::default(),
            listing: Arc::default(),
            inflight: InFlight::new(),
            models: Arc::new(ModelsTracker::default()),
            grader,
            extras: Arc::new(ModelsTracker::default()),
            upload_gate: UploadGate::new(),
            cookie_key,
        }
    }

    pub(crate) fn guest_port(&self) -> u16 {
        match &self.ports {
            Some(ports) if !ports.fixed => ports.dashboard() + 1,
            _ => self.cfg.public_port,
        }
    }

    pub(crate) fn start_expiry(&self) {
        let guests = Arc::downgrade(&self.guest_mem);
        let presence = Arc::downgrade(&self.presence);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                let (Some(guests), Some(presence)) = (guests.upgrade(), presence.upgrade()) else {
                    break;
                };
                let now = std::time::Instant::now();
                guests.expire(now);
                presence.expire(now);
            }
        });
    }

    /// `<data_dir>/cache`: thumbnails and previews (`pf_indexer::cache_paths`).
    pub fn cache_dir(&self) -> PathBuf {
        self.cfg.data_dir.join("cache")
    }

    /// `<data_dir>/uploads`: guest uploads (`pf_core::sources`).
    pub fn uploads_dir(&self) -> PathBuf {
        self.cfg.data_dir.join("uploads")
    }
}

impl FromRef<AppState> for Key {
    fn from_ref(state: &AppState) -> Key {
        state.cookie_key.clone()
    }
}
