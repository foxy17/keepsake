//! The `cloudflared` quick-tunnel process manager.

use std::future::{Future, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::task::Poll;
use std::time::Duration;

use pf_core::{Error, Result};
use regex::Regex;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStderr, Command};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use crate::locate::{
    cloudflared_download, cloudflared_on_path, install_cloudflared, unsupported_platform_message,
};

/// How long `start` waits for the tunnel URL once the process is running.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// After the process exits, how long to keep reading stderr for its last error line.
const STDERR_DRAIN: Duration = Duration::from_secs(2);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq)]
pub enum TunnelState {
    Stopped,
    Downloading,
    Starting,
    Running { url: String },
    Error { message: String },
}

static QUICK_TUNNEL_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"https://([a-z0-9-]+)\.trycloudflare\.com(/?)").expect("valid regex")
});

/// Extracts the public URL from cloudflared's "Your quick Tunnel has been created" banner line.
/// Ignores `api.trycloudflare.com` and any URL with a path.
pub fn parse_quick_tunnel_url(line: &str) -> Option<String> {
    QUICK_TUNNEL_URL
        .captures_iter(line)
        .find(|c| &c[1] != "api" && c[2].is_empty())
        .map(|c| c[0].to_string())
}

enum Launch {
    /// The real `cloudflared`, found on `PATH` or in (downloaded to) `bin_dir`.
    Cloudflared { bin_dir: PathBuf },
    /// An explicit program; `extra_args` go before the `tunnel ...` arguments.
    Command {
        program: PathBuf,
        extra_args: Vec<String>,
    },
    /// No process: `start` goes straight to `Running { url }`.
    #[cfg(feature = "testing")]
    Fake { url: String },
}

/// State shared with the background tasks.
struct Shared {
    state: watch::Sender<TunnelState>,
    pid: Mutex<Option<u32>>,
}

impl Shared {
    fn set(&self, state: TunnelState) {
        self.state.send_replace(state);
    }

    fn pid(&self) -> MutexGuard<'_, Option<u32>> {
        self.pid.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A spawned child and the task watching it.
struct Process {
    stop_tx: oneshot::Sender<()>,
    monitor: JoinHandle<()>,
}

impl Process {
    /// Kills the child (if still running) and waits for the monitor task to finish.
    async fn shutdown(self) {
        let _ = self.stop_tx.send(());
        let _ = self.monitor.await;
    }
}

pub struct TunnelManager {
    launch: Launch,
    shared: Arc<Shared>,
    /// Serializes `start` and `stop`; holds the running process, if any.
    process: tokio::sync::Mutex<Option<Process>>,
    start_timeout_ms: AtomicU64,
}

impl TunnelManager {
    fn with_launch(launch: Launch) -> Arc<Self> {
        Arc::new(Self {
            launch,
            shared: Arc::new(Shared {
                state: watch::Sender::new(TunnelState::Stopped),
                pid: Mutex::new(None),
            }),
            process: tokio::sync::Mutex::new(None),
            start_timeout_ms: AtomicU64::new(START_TIMEOUT.as_millis() as u64),
        })
    }

    /// Runs the real `cloudflared`: `PATH` first, then `bin_dir`, downloading into `bin_dir`
    /// when neither has it.
    pub fn new(bin_dir: PathBuf) -> Arc<Self> {
        Self::with_launch(Launch::Cloudflared { bin_dir })
    }

    /// Runs `program <extra_args...> tunnel --no-autoupdate --url http://127.0.0.1:<port>`.
    pub fn with_command(program: PathBuf, extra_args: Vec<String>) -> Arc<Self> {
        Self::with_launch(Launch::Command {
            program,
            extra_args,
        })
    }

    /// `start()` goes straight to `Running { url }` without a process.
    #[cfg(feature = "testing")]
    pub fn fake(url: &str) -> Arc<Self> {
        Self::with_launch(Launch::Fake {
            url: url.to_string(),
        })
    }

    /// Overrides how long `start` waits for the URL (default 30 s). For tests.
    pub fn set_start_timeout(&self, timeout: Duration) {
        self.start_timeout_ms
            .store(timeout.as_millis() as u64, Ordering::Relaxed);
    }

    pub fn state(&self) -> TunnelState {
        self.shared.state.borrow().clone()
    }

    /// The id of the running `cloudflared` child, if there is one.
    pub fn child_pid(&self) -> Option<u32> {
        *self.shared.pid()
    }

    /// Starts the tunnel to `http://127.0.0.1:<local_port>`. Returns once the state is
    /// `Running` (Ok) or `Error` (Err). A no-op if already `Running`.
    pub async fn start(&self, local_port: u16) -> Result<()> {
        let mut slot = self.process.lock().await;
        if matches!(self.state(), TunnelState::Running { .. }) {
            return Ok(());
        }
        // A previous child that already exited (state Error): reap its monitor.
        if let Some(old) = slot.take() {
            old.shutdown().await;
        }

        let (program, extra_args): (PathBuf, &[String]) = match &self.launch {
            #[cfg(feature = "testing")]
            Launch::Fake { url } => {
                self.shared.set(TunnelState::Running { url: url.clone() });
                return Ok(());
            }
            Launch::Command {
                program,
                extra_args,
            } => (program.clone(), extra_args),
            Launch::Cloudflared { bin_dir } => match self.ensure_cloudflared(bin_dir).await {
                Ok(program) => (program, &[]),
                Err(message) => return Err(self.fail(message)),
            },
        };

        self.shared.set(TunnelState::Starting);
        let mut cmd = Command::new(&program);
        cmd.args(extra_args)
            .args(["tunnel", "--no-autoupdate", "--url"])
            .arg(format!("http://127.0.0.1:{local_port}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        crate::parent_death::prepare(&mut cmd);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                return Err(self.fail(format!("could not run {}: {e}", program.display())));
            }
        };
        crate::parent_death::adopt(&child);
        let stderr = child.stderr.take().expect("stderr is piped");
        *self.shared.pid() = child.id();
        let (stop_tx, stop_rx) = oneshot::channel();
        let monitor = tokio::spawn(monitor(child, stderr, stop_rx, Arc::clone(&self.shared)));
        *slot = Some(Process { stop_tx, monitor });

        let timeout = Duration::from_millis(self.start_timeout_ms.load(Ordering::Relaxed));
        let mut rx = self.shared.state.subscribe();
        let settled = tokio::time::timeout(
            timeout,
            rx.wait_for(|s| matches!(s, TunnelState::Running { .. } | TunnelState::Error { .. })),
        )
        .await
        .map(|r| r.map(|s| s.clone()));
        match settled {
            Ok(Ok(TunnelState::Running { url })) => {
                tracing::info!(%url, "quick tunnel running");
                Ok(())
            }
            Ok(Ok(TunnelState::Error { message })) => Err(Error::Net(message)),
            Ok(_) => Err(self.fail("tunnel state channel closed".to_string())),
            Err(_elapsed) => {
                if let Some(process) = slot.take() {
                    process.shutdown().await;
                }
                Err(self.fail(format!(
                    "timed out after {} ms waiting for the tunnel URL",
                    timeout.as_millis()
                )))
            }
        }
    }

    /// Kills the child (if any) and resets to `Stopped`.
    pub async fn stop(&self) {
        let mut slot = self.process.lock().await;
        if let Some(process) = slot.take() {
            process.shutdown().await;
        }
        *self.shared.pid() = None;
        self.shared.set(TunnelState::Stopped);
    }

    /// Sets `Error { message }` and returns the matching error.
    fn fail(&self, message: String) -> Error {
        tracing::warn!(%message, "tunnel error");
        self.shared.set(TunnelState::Error {
            message: message.clone(),
        });
        Error::Net(message)
    }

    /// `cloudflared` from `PATH`, else the pinned build in `bin_dir` (downloaded and verified
    /// if missing or not the pinned build). Errors are user-facing messages.
    async fn ensure_cloudflared(&self, bin_dir: &Path) -> std::result::Result<PathBuf, String> {
        if let Some(found) = cloudflared_on_path() {
            return Ok(found);
        }
        let Some(remote) = cloudflared_download() else {
            return Err(unsupported_platform_message(
                std::env::consts::OS,
                std::env::consts::ARCH,
            ));
        };
        let bin_dir = bin_dir.to_path_buf();
        let shared = Arc::clone(&self.shared);
        tokio::task::spawn_blocking(move || {
            install_cloudflared(&bin_dir, &remote, &mut || {
                shared.set(TunnelState::Downloading)
            })
        })
        .await
        .map_err(|e| format!("could not get cloudflared: download task failed: {e}"))?
        .map_err(|e| format!("could not get cloudflared: {e}"))
    }
}

impl Drop for TunnelManager {
    fn drop(&mut self) {
        // Dropping the monitor task drops the `Child`, and `kill_on_drop` kills it.
        if let Some(process) = self.process.get_mut().take() {
            process.monitor.abort();
        }
    }
}

/// Owns the child: waits for it to exit (-> `Error`) or for a stop request (-> kill).
async fn monitor(
    mut child: Child,
    stderr: ChildStderr,
    stop_rx: oneshot::Receiver<()>,
    shared: Arc<Shared>,
) {
    let last_err = Arc::new(Mutex::new(None::<String>));
    let mut reader = tokio::spawn(read_stderr(
        stderr,
        Arc::clone(&shared),
        Arc::clone(&last_err),
    ));

    // Wait for whichever comes first. A dropped sender counts as a stop request.
    let exited = {
        let mut wait = pin!(child.wait());
        let mut stop = pin!(stop_rx);
        poll_fn(|cx| {
            if stop.as_mut().poll(cx).is_ready() {
                return Poll::Ready(None);
            }
            wait.as_mut().poll(cx).map(Some)
        })
        .await
    };

    match exited {
        None => {
            if let Err(e) = child.kill().await {
                tracing::warn!(error = %e, "could not kill cloudflared");
            }
            reader.abort();
            let _ = reader.await;
            *shared.pid() = None;
        }
        Some(status) => {
            if tokio::time::timeout(STDERR_DRAIN, &mut reader)
                .await
                .is_err()
            {
                reader.abort();
                let _ = reader.await;
            }
            *shared.pid() = None;
            let status = match status {
                Ok(s) => s.to_string(),
                Err(e) => e.to_string(),
            };
            let last = last_err.lock().unwrap_or_else(|e| e.into_inner()).take();
            let message = match last {
                Some(line) => format!("cloudflared exited ({status}): {line}"),
                None => format!("cloudflared exited ({status})"),
            };
            tracing::warn!(%message, "tunnel process exited");
            shared.set(TunnelState::Error { message });
        }
    }
}

/// Reads stderr until EOF: flips `Starting` to `Running` on the URL line and remembers the
/// last `ERR` line. Keeps draining so cloudflared never blocks on a full pipe.
async fn read_stderr(
    stderr: ChildStderr,
    shared: Arc<Shared>,
    last_err: Arc<Mutex<Option<String>>>,
) {
    let mut reader = BufReader::new(stderr);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&buf);
        let line = text.trim_end();
        tracing::debug!(target: "cloudflared", "{line}");
        if let Some(url) = parse_quick_tunnel_url(line) {
            shared.state.send_if_modified(|s| {
                if *s == TunnelState::Starting {
                    *s = TunnelState::Running { url };
                    true
                } else {
                    false
                }
            });
        }
        if let Some(i) = line.find("ERR ") {
            *last_err.lock().unwrap_or_else(|e| e.into_inner()) = Some(line[i..].to_string());
        }
    }
}
