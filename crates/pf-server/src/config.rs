//! Server configuration (from the command line) and the global settings stored in the database.

use std::net::IpAddr;
use std::path::PathBuf;

use pf_core::api::DetectorModel;
use pf_core::config::DEFAULT_PORT;
use pf_store::Store;

/// What the binary passes to [`crate::router::run`].
///
/// `port == 0` means "not given on the command line": `run` then uses the stored `port` setting,
/// else [`DEFAULT_PORT`]. `public_port == 0` means `port + 1`. After `run` resolves them (and in
/// `AppState`) both are the real listening ports.
#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub data_dir: PathBuf,
    pub models_dir: PathBuf,
    pub bind: IpAddr,
    pub port: u16,
    pub public_port: u16,
    pub open_browser: bool,
    pub start_in_tray: bool,
    pub gallery_only: bool,
    pub fake_analyzer: bool,
    /// Trust forwarded headers on the public listener from a private-network peer, not only
    /// from loopback (see [`crate::client::TrustPrivateProxy`]).
    pub trust_private_proxy: bool,
}

/// Which listener a request arrived on. Handlers read it as `Extension<Surface>`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Surface {
    /// `127.0.0.1:<port>`: admin + guest.
    Local,
    /// `127.0.0.1:<port + 1>`: guest only (admin only when `expose_admin` is on); the tunnel
    /// target, so forwarded headers are trusted here.
    Public,
}

/// Settings keys in the `settings` table.
pub mod keys {
    pub const ADMIN_PASSWORD_HASH: &str = "admin_password_hash";
    pub const COOKIE_KEY: &str = "cookie_key";
    pub const PORT: &str = "port";
    pub const DETECTOR_MODEL: &str = "detector_model";
    pub const INDEX_THREADS: &str = "index_threads";
    pub const USE_DIRECTML: &str = "use_directml";
    pub const EXPOSE_ADMIN: &str = "expose_admin";
    pub const PERMANENT_URL: &str = "permanent_url";
    pub const LAST_SHARED_URL: &str = "last_shared_url";
    pub const EXTRA_MODELS: &str = "extra_models";
}

/// The global settings with defaults filled in. Unparseable stored values fall back to the
/// default so a bad value never stops the app from starting.
///
/// Stored formats: `port` and `index_threads` as decimal, `detector_model` as its serde name
/// (`scrfd_10g` / `scrfd_2_5g`, see [`detector_setting`]), booleans as `true` / `false`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredSettings {
    pub port: u16,
    pub detector_model: DetectorModel,
    pub index_threads: u32,
    pub use_directml: bool,
    pub expose_admin: bool,
    /// The extra photo analysis models (eyes, quality, smile) are switched on. Off when absent.
    pub extra_models: bool,
}

impl StoredSettings {
    pub fn load(store: &Store) -> pf_core::Result<Self> {
        let port = store
            .get_setting(keys::PORT)?
            .and_then(|v| v.trim().parse::<u16>().ok())
            .filter(|p| *p != 0)
            .unwrap_or(DEFAULT_PORT);
        let detector_model = store
            .get_setting(keys::DETECTOR_MODEL)?
            .and_then(|v| serde_json::from_value(serde_json::Value::String(v)).ok())
            .unwrap_or(DetectorModel::Scrfd10g);
        let index_threads = store
            .get_setting(keys::INDEX_THREADS)?
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|n| *n >= 1)
            .unwrap_or_else(default_index_threads);
        // On by default on Windows: Task 19 measured DirectML at 6x the CPU on 24 MP photos with
        // matching embeddings (cos 0.9998); it falls back to the CPU by itself when unavailable.
        let use_directml = parse_bool(store.get_setting(keys::USE_DIRECTML)?, cfg!(windows));
        let expose_admin = parse_bool(store.get_setting(keys::EXPOSE_ADMIN)?, false);
        let extra_models = parse_bool(store.get_setting(keys::EXTRA_MODELS)?, false);
        Ok(Self {
            port,
            detector_model,
            index_threads,
            use_directml,
            expose_admin,
            extra_models,
        })
    }
}

fn parse_bool(v: Option<String>, default: bool) -> bool {
    match v.as_deref().map(str::trim) {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

/// Indexing workers for this machine: [`index_threads_for`] its logical core count.
pub fn default_index_threads() -> u32 {
    index_threads_for(std::thread::available_parallelism().map_or(1, |n| n.get()))
}

/// `clamp(cores / 2, 1, 16)`. Measured in Task 19 (docs/eval-baseline.md) on 24 logical cores
/// with 24 MP photos: 4 / 8 / 12 / 16 workers gave 8.8 / 14.5 / 16.2 / 15.4 photos/s on DirectML
/// (the default provider on Windows), so half the cores; on the CPU provider 12 and 16 were
/// within 8% of each other. The cap bounds memory (each worker holds a decoded photo).
pub fn index_threads_for(cores: usize) -> u32 {
    (cores / 2).clamp(1, 16) as u32
}

/// The stored string for a detector model (its serde name).
pub fn detector_setting(m: DetectorModel) -> &'static str {
    match m {
        DetectorModel::Scrfd10g => "scrfd_10g",
        DetectorModel::Scrfd2_5g => "scrfd_2_5g",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_settings_defaults_and_overrides() {
        let store = Store::open_in_memory().unwrap();
        let s = StoredSettings::load(&store).unwrap();
        assert_eq!(s.port, DEFAULT_PORT);
        assert_eq!(s.detector_model, DetectorModel::Scrfd10g);
        assert_eq!(s.index_threads, default_index_threads());
        assert!((1..=16).contains(&s.index_threads));
        assert_eq!(s.use_directml, cfg!(windows));
        assert!(!s.expose_admin);
        assert!(!s.extra_models);

        store.set_setting("port", "9000").unwrap();
        store.set_setting("detector_model", "scrfd_2_5g").unwrap();
        store.set_setting("index_threads", "3").unwrap();
        store.set_setting("use_directml", "false").unwrap();
        store.set_setting("expose_admin", "true").unwrap();
        store.set_setting("extra_models", "true").unwrap();
        let s = StoredSettings::load(&store).unwrap();
        assert_eq!(s.port, 9000);
        assert_eq!(s.detector_model, DetectorModel::Scrfd2_5g);
        assert_eq!(s.index_threads, 3);
        assert!(!s.use_directml);
        assert!(s.expose_admin);
        assert!(s.extra_models);

        // Garbage falls back to the defaults instead of failing startup.
        store.set_setting("port", "banana").unwrap();
        store.set_setting("detector_model", "huge").unwrap();
        store.set_setting("index_threads", "0").unwrap();
        let s = StoredSettings::load(&store).unwrap();
        assert_eq!(s.port, DEFAULT_PORT);
        assert_eq!(s.detector_model, DetectorModel::Scrfd10g);
        assert_eq!(s.index_threads, default_index_threads());
    }

    #[test]
    fn default_index_threads_is_half_the_cores() {
        // Task 19: 12 threads was fastest on a 24-thread CPU with DirectML (docs/eval-baseline.md).
        assert_eq!(index_threads_for(24), 12);
        assert_eq!(index_threads_for(8), 4);
        assert_eq!(index_threads_for(3), 1);
        assert_eq!(index_threads_for(1), 1);
        assert_eq!(index_threads_for(0), 1);
        assert_eq!(index_threads_for(64), 16);
    }

    #[test]
    fn setting_strings_round_trip() {
        assert_eq!(detector_setting(DetectorModel::Scrfd2_5g), "scrfd_2_5g");
        assert_eq!(detector_setting(DetectorModel::Scrfd10g), "scrfd_10g");
    }
}
