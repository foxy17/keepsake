//! Shared application state handed to every handler.

use std::sync::Arc;

use axum::extract::FromRef;
use axum_extra::extract::cookie::Key;
use pf_core::api::SelfieStatus;
use pf_core::config::{SELFIE_QUEUE_CAP, SELFIE_WORKERS};
use pf_core::{AnalyzerSlot, InferenceGate};
use pf_indexer::{IndexManager, IndexerDeps};
use pf_search::SearchRegistry;
use pf_services::{BandwidthMeter, JobQueue, Presence, RateLimiter};
use pf_store::Store;
use pf_tunnel::TunnelManager;

use crate::config::ServerConfig;
use crate::guest_mem::GuestMemory;
use crate::inflight::InFlight;
use crate::models_task::ModelsTracker;

#[derive(Clone)]
pub struct AppState {
    /// Resolved: `port` / `public_port` are the real listening ports, `data_dir` is absolute.
    pub cfg: Arc<ServerConfig>,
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
    /// Guest requests in flight on the public listener (tunnel budget mode).
    pub inflight: Arc<InFlight>,
    pub models: Arc<ModelsTracker>,
    pub cookie_key: Key,
}

impl AppState {
    /// Wires up every service. The analyzer slot starts empty (the models task fills it);
    /// thumbnails and previews are cached under `<data_dir>/cache`.
    pub fn new(
        cfg: ServerConfig,
        store: Store,
        cookie_key: Key,
        tunnel: Arc<TunnelManager>,
        index_threads: usize,
    ) -> Self {
        let analyzer = AnalyzerSlot::default();
        let registry = SearchRegistry::new();
        let gate = InferenceGate::new();
        let indexer = IndexManager::new(IndexerDeps {
            store: store.clone(),
            analyzer: analyzer.clone(),
            registry: registry.clone(),
            gate: gate.clone(),
            cache_dir: cfg.data_dir.join("cache"),
            threads: index_threads.max(1),
        });
        Self {
            cfg: Arc::new(cfg),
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
            inflight: InFlight::new(),
            models: Arc::new(ModelsTracker::default()),
            cookie_key,
        }
    }

    /// `<data_dir>/cache`: thumbnails and previews (`pf_indexer::cache_paths`).
    pub fn cache_dir(&self) -> std::path::PathBuf {
        self.cfg.data_dir.join("cache")
    }
}

impl FromRef<AppState> for Key {
    fn from_ref(state: &AppState) -> Key {
        state.cookie_key.clone()
    }
}
