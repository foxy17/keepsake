//! `photofinder`: self-hosted selfie photo finder. Starts the server (dashboard + guest pages);
//! `photofinder eval folder|lfw` measures matching accuracy and speed instead, and
//! `photofinder formats` shows which photo formats the build can read.

mod reset_password;
mod send;
mod transfer;

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use clap::builder::BoolishValueParser;
use clap::{Parser, Subcommand};
use pf_server::ServerConfig;
use tracing_subscriber::filter::Targets;

#[derive(Parser, Debug)]
#[command(
    name = "Keepsake",
    version,
    about = pf_core::config::APP_TAGLINE
)]
struct Cli {
    /// Data folder (database, models, thumbnails). Windows defaults to %LOCALAPPDATA%\Keepsake unless upgrading in place.
    #[arg(long, global = true, env = "PHOTOFINDER_DATA_DIR", value_name = "DIR")]
    data_dir: Option<PathBuf>,

    /// Face model folder. Default: `<data dir>/models`.
    #[arg(
        long,
        global = true,
        env = "PHOTOFINDER_MODELS_DIR",
        value_name = "DIR"
    )]
    models_dir: Option<PathBuf>,

    /// Dashboard port; guests use port + 1. Default: the saved setting, else 8470.
    #[arg(long, env = "PHOTOFINDER_PORT", value_name = "N",
          value_parser = clap::value_parser!(u16).range(1..65535))]
    port: Option<u16>,

    /// Address to listen on.
    #[arg(
        long,
        env = "PHOTOFINDER_BIND",
        value_name = "IP",
        default_value = "127.0.0.1"
    )]
    bind: IpAddr,

    /// Do not open the dashboard in a browser.
    #[arg(long)]
    no_open: bool,

    #[cfg(windows)]
    #[arg(long, hide = true, conflicts_with_all = ["no_open", "gallery_only"])]
    start_in_tray: bool,

    /// Serve pre-indexed galleries headlessly without loading models, indexing or selfie search.
    #[arg(long, env = "PHOTOFINDER_GALLERY_ONLY",
          value_parser = BoolishValueParser::new(), default_value_t = false,
          num_args = 0, default_missing_value = "true")]
    gallery_only: bool,

    /// Use a fake face analyzer instead of the real models (tests and demos).
    #[arg(long, hide = true, env = "PHOTOFINDER_FAKE_ANALYZER",
          value_parser = BoolishValueParser::new(), default_value_t = false,
          num_args = 0, default_missing_value = "true")]
    fake_analyzer: bool,

    /// On the guest port, also take the visitor's address from forwarded headers sent by a
    /// private-network address (a reverse proxy on the Docker host or the LAN), not only from
    /// this machine.
    #[arg(long, env = "PHOTOFINDER_TRUST_PRIVATE_PROXY",
          value_parser = BoolishValueParser::new(), default_value_t = false,
          num_args = 0, default_missing_value = "true")]
    trust_private_proxy: bool,

    /// Without a subcommand the server starts.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Measure matching accuracy and speed (your labelled photos, or LFW)
    #[command(subcommand)]
    Eval(pf_eval::EvalCmd),
    /// Show which photo formats this build can read (exit code 1 if HEIC is built in but
    /// no HEVC decoder was found)
    Formats,
    /// With Keepsake stopped, copy all indexed events into a new private Docker data/photos folder.
    ExportVps { destination: PathBuf },
    /// Send all indexed events to a Keepsake server over SSH. Run the same command again to
    /// continue after an interruption.
    Send {
        /// The server, as you would give it to ssh.
        #[arg(value_name = "USER@HOST", value_parser = send::parse_host)]
        host: String,
        /// Export folder on this computer. If it does not exist, it is created from the library
        /// first; quit Keepsake before that. It holds a private copy of every photo.
        folder: PathBuf,
        /// SSH port of the server. Default: the one ssh uses.
        #[arg(short = 'p', value_name = "SSH_PORT",
              value_parser = clap::value_parser!(u16).range(1..))]
        ssh_port: Option<u16>,
        /// Replace the library the server already has.
        #[arg(long)]
        replace: bool,
    },
    /// Set a new dashboard password, read as one line from standard input, and sign out every
    /// dashboard session. Keepsake may be running.
    ResetPassword,
}

/// The `HEIC: ...` line of `photofinder formats` and of the startup log, and whether HEIC
/// support is as expected (false only when libheif is built in but has no HEVC decoder).
fn heic_status(compiled: bool, available: bool, info: Option<&str>) -> (String, bool) {
    match (compiled, available) {
        (false, _) => ("HEIC: no (not included in this build)".into(), true),
        (true, false) => ("HEIC: no (no HEVC decoder found)".into(), false),
        (true, true) => (format!("HEIC: yes ({})", info.unwrap_or("libheif")), true),
    }
}

fn current_heic_status() -> (String, bool) {
    heic_status(
        pf_imaging::heic_compiled(),
        pf_imaging::heic_available(),
        pf_imaging::heic_info().as_deref(),
    )
}

/// `photofinder formats`: prints the readable formats; `false` = HEIC decoder missing.
fn print_formats() -> bool {
    let (heic, ok) = current_heic_status();
    println!("JPEG, PNG: yes");
    println!("{heic}");
    ok
}

impl Cli {
    fn data_dir(&self, exe_dir: &Path) -> PathBuf {
        self.data_dir.clone().unwrap_or_else(|| {
            let local = exe_dir.join("data");
            #[cfg(windows)]
            if matches!(local.join("photofinder.db").try_exists(), Ok(false))
                && let Some(base) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())
            {
                return PathBuf::from(base).join("Keepsake");
            }
            local
        })
    }

    fn models_dir(&self, exe_dir: &Path) -> PathBuf {
        self.models_dir
            .clone()
            .unwrap_or_else(|| self.data_dir(exe_dir).join("models"))
    }

    fn server_config(self, exe_dir: &Path) -> ServerConfig {
        #[cfg(windows)]
        let start_in_tray = self.start_in_tray;
        #[cfg(not(windows))]
        let start_in_tray = false;
        ServerConfig {
            data_dir: self.data_dir(exe_dir),
            models_dir: self.models_dir(exe_dir),
            bind: self.bind,
            // 0 = not given: the server uses the saved setting or the default.
            port: self.port.unwrap_or(0),
            public_port: 0,
            open_browser: !self.no_open && !self.gallery_only && !start_in_tray,
            start_in_tray,
            gallery_only: self.gallery_only,
            fake_analyzer: self.fake_analyzer,
            trust_private_proxy: self.trust_private_proxy,
        }
    }
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `info`, except ONNX Runtime (`ort`) only from `error`: its info lines, and on the CPU a
/// shape warning on every inference, would flood the owner's window. DirectML problems are
/// still reported, by `pf_inference`.
const DEFAULT_LOG: &str = "info,ort=error";

/// The log filter: `RUST_LOG` (a `target=level,...` list) when it parses, else [`DEFAULT_LOG`].
fn log_filter(rust_log: Option<&str>) -> Targets {
    rust_log
        .and_then(|s| s.parse::<Targets>().ok())
        .unwrap_or_else(|| DEFAULT_LOG.parse().expect("valid default filter"))
}

fn main() -> anyhow::Result<()> {
    use tracing_subscriber::prelude::*;
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_target(false))
        .with(log_filter(std::env::var("RUST_LOG").ok().as_deref()))
        .init();
    let mut cli = Cli::parse();
    let exe = exe_dir();
    match cli.command.take() {
        Some(Command::Eval(cmd)) => pf_eval::main(cmd, &cli.models_dir(&exe))?,
        Some(Command::ExportVps { destination }) => {
            transfer::export(&cli.data_dir(&exe), &destination)?
        }
        Some(Command::Send {
            host,
            folder,
            ssh_port,
            replace,
        }) => {
            let ssh = send::Ssh::new(host, ssh_port);
            send::send(&cli.data_dir(&exe), &folder, &ssh, replace)?
        }
        Some(Command::ResetPassword) => reset_password::run(&cli.data_dir(&exe))?,
        Some(Command::Formats) => {
            if !print_formats() {
                std::process::exit(1);
            }
        }
        None => {
            let (heic, ok) = current_heic_status();
            if ok {
                tracing::info!("{heic}");
            } else {
                tracing::warn!("{heic}");
            }
            let cfg = cli.server_config(&exe);
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(pf_server::run(cfg))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> ServerConfig {
        let mut all = vec!["photofinder"];
        all.extend_from_slice(args);
        Cli::try_parse_from(all)
            .unwrap()
            .server_config(Path::new("/opt/pf"))
    }

    #[test]
    fn defaults() {
        let c = parse(&[]);
        #[cfg(not(windows))]
        assert_eq!(c.data_dir, Path::new("/opt/pf").join("data"));
        #[cfg(windows)]
        {
            let dir = tempfile::tempdir().unwrap();
            let cli = Cli::try_parse_from(["Keepsake"]).unwrap();
            assert_eq!(
                cli.data_dir(dir.path()),
                PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Keepsake")
            );
            let legacy = dir.path().join("data");
            std::fs::create_dir(&legacy).unwrap();
            std::fs::write(legacy.join("photofinder.db"), []).unwrap();
            assert_eq!(cli.data_dir(dir.path()), legacy);
        }
        assert_eq!(c.models_dir, c.data_dir.join("models"));
        assert_eq!(c.bind, IpAddr::from([127, 0, 0, 1]));
        assert_eq!((c.port, c.public_port), (0, 0));
        assert!(c.open_browser);
        assert!(!c.fake_analyzer);
        assert!(!c.trust_private_proxy);
    }

    #[cfg(windows)]
    #[test]
    fn sign_in_launch_uses_the_tray_without_opening_a_browser() {
        let cfg = parse(&["--start-in-tray"]);
        assert!(cfg.start_in_tray);
        assert!(!cfg.open_browser);
        assert!(!parse(&["--no-open"]).start_in_tray);
    }

    #[test]
    fn gallery_only_is_headless() {
        let c = parse(&["--gallery-only"]);
        assert!(c.gallery_only);
        assert!(!c.open_browser);
    }

    #[test]
    fn flags() {
        let c = parse(&[
            "--data-dir",
            "D:/ev",
            "--port",
            "9000",
            "--bind",
            "0.0.0.0",
            "--no-open",
            "--fake-analyzer",
            "--trust-private-proxy",
        ]);
        assert_eq!(c.data_dir, PathBuf::from("D:/ev"));
        assert_eq!(c.models_dir, PathBuf::from("D:/ev").join("models"));
        assert_eq!(c.port, 9000);
        assert_eq!(c.bind, IpAddr::from([0, 0, 0, 0]));
        assert!(!c.open_browser);
        assert!(c.fake_analyzer);
        assert!(c.trust_private_proxy);

        let c = parse(&["--models-dir", "M:/models"]);
        assert_eq!(c.models_dir, PathBuf::from("M:/models"));
    }

    #[test]
    fn rejects_bad_port() {
        assert!(Cli::try_parse_from(["photofinder", "--port", "65535"]).is_err());
        assert!(Cli::try_parse_from(["photofinder", "--port", "0"]).is_err());
        assert!(Cli::try_parse_from(["photofinder", "--port", "x"]).is_err());
    }

    #[test]
    fn data_dir_is_global() {
        use clap::CommandFactory;
        let cmd = Cli::command();
        let arg = cmd
            .get_arguments()
            .find(|a| a.get_id() == "data_dir")
            .unwrap();
        assert!(arg.is_global_set());
        let arg = cmd
            .get_arguments()
            .find(|a| a.get_id() == "models_dir")
            .unwrap();
        assert!(arg.is_global_set());
        cmd.debug_assert();
    }
}

#[cfg(test)]
mod eval_and_logging_tests {
    use super::*;
    use tracing_subscriber::filter::LevelFilter;

    #[test]
    fn no_subcommand_starts_the_server() {
        let cli = Cli::try_parse_from(["photofinder", "--no-open"]).unwrap();
        assert!(cli.command.is_none());
    }

    #[test]
    fn eval_subcommand_parses_with_global_models_dir() {
        let cli = Cli::try_parse_from([
            "photofinder",
            "eval",
            "folder",
            "--models-dir",
            "M:/models",
            "--photos",
            "P:/photos",
            "--labels",
            "P:/labels.json",
            "--provider",
            "cpu",
        ])
        .unwrap();
        assert_eq!(
            cli.models_dir(Path::new("/opt/pf")),
            PathBuf::from("M:/models")
        );
        match cli.command {
            Some(Command::Eval(pf_eval::EvalCmd::Folder {
                photos, provider, ..
            })) => {
                assert_eq!(photos, PathBuf::from("P:/photos"));
                assert_eq!(provider, pf_eval::ProviderArg::Cpu);
            }
            other => panic!("unexpected {other:?}"),
        }

        let cli = Cli::try_parse_from([
            "photofinder",
            "eval",
            "lfw",
            "--lfw-dir",
            "L:/lfw",
            "--pairs",
            "L:/pairs.txt",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Eval(pf_eval::EvalCmd::Lfw { .. }))
        ));
        // Without --models-dir the eval uses the same folder the server downloads into.
        assert_eq!(
            cli.models_dir(Path::new("/opt/pf")),
            cli.data_dir(Path::new("/opt/pf")).join("models")
        );
    }

    #[test]
    fn formats_subcommand_parses() {
        let cli = Cli::try_parse_from(["photofinder", "formats"]).unwrap();
        assert!(matches!(cli.command, Some(Command::Formats)));
        assert!(Cli::try_parse_from(["photofinder", "formats", "extra"]).is_err());
    }

    #[test]
    fn heic_status_lines() {
        assert_eq!(
            heic_status(true, true, Some("libheif 1.23.5, decoder libde265")),
            (
                "HEIC: yes (libheif 1.23.5, decoder libde265)".to_string(),
                true
            )
        );
        assert_eq!(
            heic_status(false, false, None),
            ("HEIC: no (not included in this build)".to_string(), true)
        );
        assert_eq!(
            heic_status(true, false, Some("libheif 1.23.5, no HEVC decoder")),
            ("HEIC: no (no HEVC decoder found)".to_string(), false)
        );
    }

    #[test]
    fn default_log_filter_quiets_onnx_runtime() {
        let info = LevelFilter::INFO.into_level().unwrap();
        let warn = LevelFilter::WARN.into_level().unwrap();
        let f = log_filter(None);
        assert!(!f.would_enable("ort", &info));
        assert!(!f.would_enable("ort::session", &info));
        // ONNX Runtime warns on every CPU inference (declared vs actual output shapes), which
        // would print a line per photo; only its errors get through.
        assert!(!f.would_enable("ort", &warn));
        assert!(f.would_enable("ort", &LevelFilter::ERROR.into_level().unwrap()));
        assert!(f.would_enable("pf_inference::engine", &warn));
        assert!(f.would_enable("pf_server::router", &info));
        assert!(f.would_enable("photofinder", &info));
        assert!(!f.would_enable("pf_server", &LevelFilter::DEBUG.into_level().unwrap()));

        // RUST_LOG overrides; garbage falls back to the default.
        let f = log_filter(Some("debug"));
        assert!(f.would_enable("ort", &LevelFilter::DEBUG.into_level().unwrap()));
        let f = log_filter(Some("=!=bad"));
        assert!(!f.would_enable("ort", &info));
    }
}
