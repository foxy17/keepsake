use crate::{ServerConfig, state::AppState};
use std::path::Path;
use windows_registry::{CURRENT_USER, Key};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const SETTINGS: &str = r"Software\Keepsake";
const VALUE: &str = "Keepsake";

pub fn available(state: &AppState) -> bool {
    (state.cfg.open_browser || state.cfg.start_in_tray)
        && !state.cfg.gallery_only
        && !state.cfg.fake_analyzer
        && state.ports.as_ref().is_some_and(|ports| !ports.fixed)
}

fn quoted(path: &Path) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or("The startup path is not valid Unicode.")?;
    let trailing = text.len() - text.trim_end_matches('\\').len();
    Ok(format!("\"{text}{}\"", "\\".repeat(trailing)))
}

fn command(exe: &Path, cfg: &ServerConfig) -> Result<String, String> {
    let mut cmd = format!(
        "{} --start-in-tray --data-dir {}",
        quoted(exe)?,
        quoted(&cfg.data_dir)?
    );
    if cfg.models_dir != cfg.data_dir.join("models") {
        let path = std::path::absolute(&cfg.models_dir).map_err(|e| e.to_string())?;
        cmd.push_str(&format!(" --models-dir {}", quoted(&path)?));
    }
    if cfg.bind != std::net::Ipv4Addr::LOCALHOST {
        cmd.push_str(&format!(" --bind {}", cfg.bind));
    }
    if cfg.trust_private_proxy {
        cmd.push_str(" --trust-private-proxy");
    }
    if cmd.encode_utf16().count() > 260 {
        return Err("Windows startup needs a shorter app or data folder path.".into());
    }
    Ok(cmd)
}

fn registered(run: &Key) -> windows_registry::Result<Option<String>> {
    match run.get_string(VALUE) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.code().0 as u32 == 0x80070002 => Ok(None),
        Err(e) => Err(e),
    }
}

fn write(run: &Key, value: Option<&str>) -> windows_registry::Result<()> {
    if let Some(cmd) = value {
        run.set_string(VALUE, cmd)?;
    } else if registered(run)?.is_some() {
        run.remove_value(VALUE)?;
    }
    Ok(())
}

fn launch(cfg: &ServerConfig) -> Result<String, String> {
    command(&std::env::current_exe().map_err(|e| e.to_string())?, cfg)
}

pub fn enabled(cfg: &ServerConfig) -> bool {
    let Ok(cmd) = launch(cfg) else { return false };
    CURRENT_USER
        .open(RUN)
        .and_then(|key| registered(&key))
        .is_ok_and(|entry| entry.as_ref() == Some(&cmd))
}

pub fn set(cfg: &ServerConfig, enabled: bool) -> Result<(), String> {
    let cmd = enabled.then(|| launch(cfg)).transpose()?;
    let run = CURRENT_USER.create(RUN).map_err(|e| e.to_string())?;
    write(&run, cmd.as_deref()).map_err(|e| e.to_string())
}

pub fn initialize(cfg: &ServerConfig) -> Result<(), String> {
    let prefs = CURRENT_USER.create(SETTINGS).map_err(|e| e.to_string())?;
    let run = CURRENT_USER.create(RUN).map_err(|e| e.to_string())?;
    sync(&prefs, &run, &launch(cfg)?).map_err(|e| e.to_string())
}

fn sync(prefs: &Key, run: &Key, cmd: &str) -> windows_registry::Result<()> {
    let first = match prefs.get_u32("StartupConfigured") {
        Ok(_) => false,
        Err(e) if e.code().0 as u32 == 0x80070002 => true,
        Err(e) => return Err(e),
    };
    let existing = registered(run)?;
    // After setup a missing entry means the user turned startup off.
    if (first || existing.is_some()) && existing.as_deref() != Some(cmd) {
        write(run, Some(cmd))?;
    }
    if first {
        prefs.set_u32("StartupConfigured", 1)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_keeps_paths_with_spaces_and_trailing_separators_intact() {
        assert_eq!(
            quoted(Path::new("C:\\Test Folder\\")).unwrap(),
            "\"C:\\Test Folder\\\\\""
        );
    }

    #[tokio::test]
    async fn sign_in_preserves_explicit_proxy_trust() {
        let app = crate::testing::test_app().await;
        let mut cfg = (*app.state.cfg).clone();
        cfg.data_dir = Path::new(r"C:\Sample Data").into();
        cfg.models_dir = cfg.data_dir.join("models");
        cfg.bind = "0.0.0.0".parse().unwrap();
        let exe = Path::new(r"C:\Keepsake.exe");
        cfg.trust_private_proxy = false;
        let direct = command(exe, &cfg).unwrap();
        assert!(!direct.contains("--trust-private-proxy"));
        cfg.trust_private_proxy = true;
        assert_eq!(
            command(exe, &cfg).unwrap(),
            format!("{direct} --trust-private-proxy")
        );
    }

    #[test]
    fn startup_defaults_on_and_respects_opt_out_across_updates() {
        let path = format!(r"Software\KeepsakeTest-{}", rand::random::<u64>());
        let key = CURRENT_USER.create(&path).unwrap();
        assert_eq!(registered(&key).unwrap(), None);
        sync(&key, &key, "first").unwrap();
        assert_eq!(registered(&key).unwrap().as_deref(), Some("first"));
        sync(&key, &key, "updated").unwrap();
        assert_eq!(registered(&key).unwrap().as_deref(), Some("updated"));
        write(&key, None).unwrap();
        sync(&key, &key, "newer").unwrap();
        assert_eq!(registered(&key).unwrap(), None);
        drop(key);
        CURRENT_USER.remove_tree(path).unwrap();
    }
}
