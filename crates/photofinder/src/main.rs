//! `photofinder`: self-hosted selfie photo finder. Starts the server (dashboard + guest pages).

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use clap::Parser;
use clap::builder::BoolishValueParser;
use pf_server::ServerConfig;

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
}

impl Cli {
    fn server_config(self, exe_dir: &Path) -> ServerConfig {
        let data_dir = self.data_dir.unwrap_or_else(|| exe_dir.join("data"));
        let models_dir = self.models_dir.unwrap_or_else(|| data_dir.join("models"));
        ServerConfig {
            data_dir,
            models_dir,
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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::INFO)
        .with_target(false)
        .init();
    let cfg = Cli::parse().server_config(&exe_dir());
    pf_server::run(cfg).await?;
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
