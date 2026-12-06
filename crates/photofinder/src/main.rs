//! `photofinder`: self-hosted selfie photo finder. Starts the server (dashboard + guest pages);
//! `photofinder eval folder|lfw` measures matching accuracy and speed instead.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use clap::builder::BoolishValueParser;
use clap::{Parser, Subcommand};
use pf_server::ServerConfig;
use tracing_subscriber::filter::Targets;

#[derive(Parser, Debug)]
#[command(
    name = "photofinder",
    version,
    about = "Self-hosted selfie photo finder"
)]
struct Cli {
    /// Data folder (database, models, thumbnails). Default: `data` next to the executable.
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

    /// Use a fake face analyzer instead of the real models (tests and demos).
    #[arg(long, hide = true, env = "PHOTOFINDER_FAKE_ANALYZER",
          value_parser = BoolishValueParser::new(), default_value_t = false,
          num_args = 0, default_missing_value = "true")]
    fake_analyzer: bool,

    /// Without a subcommand the server starts.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Measure matching accuracy and speed (your labelled photos, or LFW)
    #[command(subcommand)]
    Eval(pf_eval::EvalCmd),
}

impl Cli {
    fn data_dir(&self, exe_dir: &Path) -> PathBuf {
        self.data_dir
            .clone()
            .unwrap_or_else(|| exe_dir.join("data"))
    }

    fn models_dir(&self, exe_dir: &Path) -> PathBuf {
        self.models_dir
            .clone()
            .unwrap_or_else(|| self.data_dir(exe_dir).join("models"))
    }

    fn server_config(self, exe_dir: &Path) -> ServerConfig {
        ServerConfig {
            data_dir: self.data_dir(exe_dir),
            models_dir: self.models_dir(exe_dir),
            bind: self.bind,
            // 0 = not given: the server uses the saved setting or the default.
            port: self.port.unwrap_or(0),
            public_port: 0,
            open_browser: !self.no_open,
            fake_analyzer: self.fake_analyzer,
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
        None => {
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
        assert_eq!(c.data_dir, Path::new("/opt/pf").join("data"));
        assert_eq!(
            c.models_dir,
            Path::new("/opt/pf").join("data").join("models")
        );
        assert_eq!(c.bind, IpAddr::from([127, 0, 0, 1]));
        assert_eq!((c.port, c.public_port), (0, 0));
        assert!(c.open_browser);
        assert!(!c.fake_analyzer);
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
        ]);
        assert_eq!(c.data_dir, PathBuf::from("D:/ev"));
        assert_eq!(c.models_dir, PathBuf::from("D:/ev").join("models"));
        assert_eq!(c.port, 9000);
        assert_eq!(c.bind, IpAddr::from([0, 0, 0, 0]));
        assert!(!c.open_browser);
        assert!(c.fake_analyzer);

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
            Path::new("/opt/pf").join("data").join("models")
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
