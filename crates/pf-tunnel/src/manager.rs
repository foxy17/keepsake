//! The `cloudflared` quick-tunnel process manager.

use std::future::{Future, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::task::Poll;
use std::time::Duration;

use pf_core::models::RemoteFile;
use pf_core::{Error, Result};
use regex::Regex;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStderr, Command};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use crate::locate::{
    cloudflared_download, cloudflared_on_path, install_cloudflared_cancellable,
    unsupported_platform_message,
};

/// How long `start` waits for the tunnel URL once the process is running.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// After `stop` cancels a download, how long `start` waits for it to wind down (and delete its
/// partial file) before returning anyway. The download stops after its next chunk.
const CANCEL_GRACE: Duration = Duration::from_secs(1);
/// What `start` returns when `stop` cancelled it.
const START_CANCELLED: &str = "tunnel start cancelled";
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
    /// The real `cloudflared`, found on `PATH` or in (downloaded to) `bin_dir`. With `remote`
    /// set, `PATH` is skipped and that file is downloaded instead of the pinned build.
    Cloudflared {
        bin_dir: PathBuf,
        remote: Option<RemoteFile>,
    },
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

/// What came of getting the `cloudflared` executable.
enum Fetch {
    Cancelled,
    Failed(String),
}

/// Tells a blocking download to stop; set when dropped, so a `start` future that is dropped
/// mid-download (e.g. at shutdown) stops it too.
struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Drop for CancelFlag {
    fn drop(&mut self) {
        self.set();
    }
}

pub struct TunnelManager {
    launch: Launch,
    shared: Arc<Shared>,
    /// Serializes `start` and `stop`; holds the running process, if any.
    process: tokio::sync::Mutex<Option<Process>>,
    /// Bumped by every `stop`. A `start` that sees it change gives up and leaves `Stopped`.
    cancel: watch::Sender<u64>,
    /// Held by the blocking download, so a download still winding down after a cancel never
    /// shares `bin_dir` with the next one.
    install_lock: Arc<Mutex<()>>,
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
            cancel: watch::Sender::new(0),
            install_lock: Arc::new(Mutex::new(())),
            start_timeout_ms: AtomicU64::new(START_TIMEOUT.as_millis() as u64),
        })
    }

    /// Runs the real `cloudflared`: `PATH` first, then `bin_dir`, downloading into `bin_dir`
    /// when neither has it.
    pub fn new(bin_dir: PathBuf) -> Arc<Self> {
        Self::with_launch(Launch::Cloudflared {
            bin_dir,
            remote: None,
        })
    }

    /// Like [`TunnelManager::new`], but ignores `PATH` and downloads `remote` into `bin_dir`
    /// instead of the pinned build. For tests of the download path.
    #[doc(hidden)]
    pub fn with_download(bin_dir: PathBuf, remote: RemoteFile) -> Arc<Self> {
        Self::with_launch(Launch::Cloudflared {
            bin_dir,
            remote: Some(remote),
        })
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
    ///
    /// A `stop` called after this began cancels it at once, whether it is waiting for another
    /// `start`, downloading `cloudflared` or waiting for the URL: the download is abandoned
    /// (its partial file deleted), any child is killed, the state ends `Stopped` and this
    /// returns an error.
    pub fn start(
        self: &Arc<Self>,
        local_port: u16,
    ) -> impl Future<Output = Result<()>> + Send + 'static {
        // Subscribe before spawning so Stop also cancels a start waiting to be polled.
        let cancel = self.cancel.subscribe();
        let manager = self.clone();
        async move { manager.start_inner(local_port, cancel).await }
    }

    async fn start_inner(&self, local_port: u16, mut cancel: watch::Receiver<u64>) -> Result<()> {
        let mut slot = tokio::select! {
            slot = self.process.lock() => slot,
            _ = cancel.changed() => return Err(Error::Net(START_CANCELLED.to_string())),
        };
        if cancel.has_changed().unwrap_or(true) {
            return Err(self.cancelled());
        }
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
            Launch::Cloudflared { bin_dir, remote } => {
                match self.ensure_cloudflared(bin_dir, *remote, &mut cancel).await {
                    Ok(program) => (program, &[]),
                    Err(Fetch::Cancelled) => return Err(self.cancelled()),
                    Err(Fetch::Failed(message)) => return Err(self.fail(message)),
                }
            }
        };
        if cancel.has_changed().unwrap_or(true) {
            return Err(self.cancelled());
        }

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
        // Clones inside, so no (non-`Send`) watch guard outlives the poll.
        let wait = async move {
            rx.wait_for(|s| matches!(s, TunnelState::Running { .. } | TunnelState::Error { .. }))
                .await
                .map(|s| s.clone())
        };
        let settled = tokio::select! {
            settled = tokio::time::timeout(timeout, wait) => settled,
            _ = cancel.changed() => {
                if let Some(process) = slot.take() {
                    process.shutdown().await;
                }
                return Err(self.cancelled());
            }
        };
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

    /// Cancels a `start` in progress, kills the child (if any) and resets to `Stopped`.
    pub async fn stop(&self) {
        // Every `start` that began before this sees the bump and gives up; one that began
        // after it queues behind this on the lock and runs normally once it is done.
        self.cancel.send_modify(|n| *n = n.wrapping_add(1));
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

    /// Resets to `Stopped` after `stop` cancelled a `start`, and returns the matching error.
    fn cancelled(&self) -> Error {
        tracing::info!("tunnel start cancelled");
        *self.shared.pid() = None;
        self.shared.set(TunnelState::Stopped);
        Error::Net(START_CANCELLED.to_string())
    }

    /// `cloudflared` from `PATH`, else the pinned build (or `remote`, which skips `PATH`) in
    /// `bin_dir`, downloaded and verified if missing or not that build. Failure messages are
    /// user-facing. A change on `cancel` abandons the download.
    async fn ensure_cloudflared(
        &self,
        bin_dir: &Path,
        remote: Option<RemoteFile>,
        cancel: &mut watch::Receiver<u64>,
    ) -> std::result::Result<PathBuf, Fetch> {
        let remote = match remote {
            Some(remote) => remote,
            None => {
                if let Some(found) = cloudflared_on_path() {
                    return Ok(found);
                }
                cloudflared_download().ok_or_else(|| {
                    Fetch::Failed(unsupported_platform_message(
                        std::env::consts::OS,
                        std::env::consts::ARCH,
                    ))
                })?
            }
        };
        let flag = CancelFlag(Arc::new(AtomicBool::new(false)));
        let stopped = Arc::clone(&flag.0);
        let bin_dir = bin_dir.to_path_buf();
        let shared = Arc::clone(&self.shared);
        let install_lock = Arc::clone(&self.install_lock);
        let mut job = tokio::task::spawn_blocking(move || {
            let _one_at_a_time = install_lock.lock().unwrap_or_else(|e| e.into_inner());
            let is_stopped = || stopped.load(Ordering::SeqCst);
            install_cloudflared_cancellable(
                &bin_dir,
                &remote,
                &mut || {
                    // Checked under the state lock: once cancelled, a late `Downloading`
                    // must not overwrite the `Stopped` that `stop` sets.
                    shared.state.send_if_modified(|s| {
                        if is_stopped() {
                            false
                        } else {
                            *s = TunnelState::Downloading;
                            true
                        }
                    });
                },
                &is_stopped,
            )
        });
        tokio::select! {
            joined = &mut job => joined
                .map_err(|e| Fetch::Failed(format!("could not get cloudflared: download task failed: {e}")))?
                .map_err(|e| Fetch::Failed(format!("could not get cloudflared: {e}"))),
            _ = cancel.changed() => {
                flag.set();
                if tokio::time::timeout(CANCEL_GRACE, job).await.is_err() {
                    tracing::info!("cancelled cloudflared download is still winding down");
                }
                Err(Fetch::Cancelled)
            }
        }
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
