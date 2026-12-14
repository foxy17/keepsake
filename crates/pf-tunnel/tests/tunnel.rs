use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pf_tunnel::{TunnelManager, TunnelState, parse_quick_tunnel_url};

const FAKE_URL: &str = "https://quiet-river-demo.trycloudflare.com";

fn fake(mode: &str) -> Arc<TunnelManager> {
    TunnelManager::with_command(
        PathBuf::from(env!("CARGO_BIN_EXE_fake-cloudflared")),
        vec!["--fake-mode".to_string(), mode.to_string()],
    )
}

/// Whether a process with this id is still running.
fn process_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .expect("run tasklist");
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

async fn wait_until_dead(pid: u32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if !process_alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[test]
fn parses_banner_url() {
    assert_eq!(
        parse_quick_tunnel_url(
            "2026-12-06T10:00:00Z INF |  https://quiet-river-demo.trycloudflare.com   |"
        )
        .as_deref(),
        Some("https://quiet-river-demo.trycloudflare.com")
    );
}

#[test]
fn ignores_api_host_and_other_lines() {
    assert_eq!(
        parse_quick_tunnel_url("ERR ... https://api.trycloudflare.com/tunnel: timeout"),
        None
    );
    assert_eq!(
        parse_quick_tunnel_url("INF Requesting new quick Tunnel on trycloudflare.com..."),
        None
    );
}

#[tokio::test]
async fn start_reaches_running_with_url() {
    let tunnel = fake("ok");
    assert_eq!(tunnel.state(), TunnelState::Stopped);
    tunnel.start(8471).await.expect("start");
    assert_eq!(
        tunnel.state(),
        TunnelState::Running {
            url: FAKE_URL.to_string()
        }
    );
    tunnel.stop().await;
}

#[tokio::test]
async fn start_twice_is_noop() {
    let tunnel = fake("ok");
    tunnel.start(8471).await.expect("first start");
    let pid = tunnel.child_pid().expect("child pid");
    tunnel.start(8471).await.expect("second start");
    assert_eq!(tunnel.child_pid(), Some(pid), "no second process");
    assert_eq!(
        tunnel.state(),
        TunnelState::Running {
            url: FAKE_URL.to_string()
        }
    );
    tunnel.stop().await;
}

#[tokio::test]
async fn stop_kills_child_and_resets() {
    let tunnel = fake("ok");
    tunnel.start(8471).await.expect("start");
    let pid = tunnel.child_pid().expect("child pid");
    assert!(process_alive(pid));
    tunnel.stop().await;
    assert_eq!(tunnel.state(), TunnelState::Stopped);
    assert_eq!(tunnel.child_pid(), None);
    assert!(wait_until_dead(pid).await, "child {pid} still running");
}

#[tokio::test]
async fn early_exit_is_error_state() {
    let tunnel = fake("exit");
    let result = tunnel.start(8471).await;
    assert!(result.is_err(), "start should fail");
    match tunnel.state() {
        TunnelState::Error { message } => {
            assert!(message.contains("failed to request"), "message: {message}")
        }
        other => panic!("expected Error, got {other:?}"),
    }
}

#[tokio::test]
async fn unexpected_death_becomes_error() {
    let tunnel = fake("die_later");
    tunnel.start(8471).await.expect("start");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if matches!(tunnel.state(), TunnelState::Error { .. }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "state still {:?} after 2 s",
            tunnel.state()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn start_times_out_without_url() {
    let tunnel = fake("silent");
    tunnel.set_start_timeout(Duration::from_millis(500));
    let began = Instant::now();
    let result = tunnel.start(8471).await;
    assert!(result.is_err(), "start should time out");
    assert!(began.elapsed() < Duration::from_secs(5));
    match tunnel.state() {
        TunnelState::Error { message } => {
            assert!(message.contains("timed out"), "message: {message}")
        }
        other => panic!("expected Error, got {other:?}"),
    }
    assert_eq!(tunnel.child_pid(), None);
}

#[tokio::test]
async fn drop_kills_child() {
    let tunnel = fake("ok");
    tunnel.start(8471).await.expect("start");
    let pid = tunnel.child_pid().expect("child pid");
    assert!(process_alive(pid));
    drop(tunnel);
    assert!(wait_until_dead(pid).await, "child {pid} still running");
}

/// Polls `cond` every 20 ms for up to 5 s.
async fn wait_for(what: &str, cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Starts `tunnel` in the background, as the admin handler does.
fn spawn_start(tunnel: &Arc<TunnelManager>) -> tokio::task::JoinHandle<pf_core::Result<()>> {
    tokio::spawn(tunnel.start(8471))
}

#[tokio::test]
async fn stop_before_the_start_task_runs_keeps_the_gallery_private() {
    let tunnel = fake("ok");
    let pending = tunnel.start(8471);
    tunnel.stop().await;
    assert!(pending.await.is_err());
    assert_eq!(tunnel.state(), TunnelState::Stopped);
    assert!(tunnel.child_pid().is_none());
}

#[tokio::test]
async fn stop_cancels_a_start_waiting_for_the_url() {
    let tunnel = fake("silent"); // never prints a URL; start would wait 30 s
    let start = spawn_start(&tunnel);
    wait_for("the child", || {
        tunnel.child_pid().is_some() && tunnel.state() == TunnelState::Starting
    })
    .await;
    let pid = tunnel.child_pid().unwrap();

    let began = Instant::now();
    tunnel.stop().await;
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "stop took {:?}",
        began.elapsed()
    );
    assert_eq!(tunnel.state(), TunnelState::Stopped);
    assert_eq!(tunnel.child_pid(), None);
    let result = tokio::time::timeout(Duration::from_secs(1), start)
        .await
        .expect("start returned")
        .unwrap();
    assert!(result.is_err(), "a cancelled start is not a success");
    assert_eq!(tunnel.state(), TunnelState::Stopped, "not Error");
    assert!(wait_until_dead(pid).await, "child {pid} still running");
}

#[tokio::test]
async fn start_after_a_cancelled_start_works() {
    let tunnel = fake("slow"); // prints the URL after 2 s
    let first = spawn_start(&tunnel);
    wait_for("the first child", || tunnel.child_pid().is_some()).await;
    let first_pid = tunnel.child_pid().unwrap();
    tunnel.stop().await;
    assert!(first.await.unwrap().is_err());
    assert_eq!(tunnel.state(), TunnelState::Stopped);

    tunnel.start(8471).await.expect("second start");
    assert_eq!(
        tunnel.state(),
        TunnelState::Running {
            url: FAKE_URL.to_string()
        }
    );
    let pid = tunnel.child_pid().expect("child pid");
    assert_ne!(pid, first_pid);
    assert!(
        wait_until_dead(first_pid).await,
        "first child still running"
    );
    tunnel.stop().await;
    assert!(wait_until_dead(pid).await, "child {pid} still running");
}

/// Serves a download that promises `size` bytes, then sends 1 KiB every 10 ms until the
/// client hangs up. Returns its URL.
fn trickle_server(size: u64) -> &'static str {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut sock) = conn else { return };
            std::thread::spawn(move || {
                let mut req = [0u8; 4096];
                let _ = sock.read(&mut req);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n");
                if sock.write_all(head.as_bytes()).is_err() {
                    return;
                }
                let chunk = [b'x'; 1024];
                while sock.write_all(&chunk).is_ok() {
                    std::thread::sleep(Duration::from_millis(10));
                }
            });
        }
    });
    Box::leak(format!("http://{addr}/cloudflared").into_boxed_str())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_cancels_a_download_and_deletes_the_partial_file() {
    let bin_dir = tempfile::tempdir().unwrap();
    let remote = pf_core::models::RemoteFile {
        name: "cloudflared-test.download",
        url: trickle_server(50_000_000),
        sha256: Some("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"),
        size: Some(50_000_000),
    };
    let tunnel = TunnelManager::with_download(bin_dir.path().to_path_buf(), remote);
    let start = spawn_start(&tunnel);
    wait_for("Downloading", || tunnel.state() == TunnelState::Downloading).await;
    let part = bin_dir.path().join("cloudflared-test.download.part");
    wait_for("the partial file", || part.exists()).await;

    let began = Instant::now();
    tunnel.stop().await;
    assert!(
        began.elapsed() < Duration::from_millis(1500),
        "stop took {:?}",
        began.elapsed()
    );
    assert_eq!(tunnel.state(), TunnelState::Stopped);
    let result = tokio::time::timeout(Duration::from_secs(1), start)
        .await
        .expect("start returned")
        .unwrap();
    assert!(result.is_err(), "a cancelled start is not a success");

    let left: Vec<_> = std::fs::read_dir(bin_dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "nothing is left behind: {left:?}");
    // The abandoned download must not flip the state back afterwards.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(tunnel.state(), TunnelState::Stopped);
}

/// Wherever a stop lands relative to a start, the reported state matches reality: `Stopped`
/// means no child, `Running` means a live one.
#[tokio::test]
async fn stop_racing_a_start_leaves_a_consistent_state() {
    for delay_ms in [0, 20, 80, 110, 150, 300] {
        let tunnel = fake("ok"); // URL after 100 ms
        let start = spawn_start(&tunnel);
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        let pid_before_stop = tunnel.child_pid();
        tunnel.stop().await;
        let _ = start.await.unwrap();
        match tunnel.state() {
            TunnelState::Stopped => assert_eq!(tunnel.child_pid(), None, "delay {delay_ms}"),
            TunnelState::Running { .. } => {
                let pid = tunnel.child_pid().expect("a running tunnel has a child");
                assert!(process_alive(pid), "delay {delay_ms}: child {pid} is gone");
            }
            other => panic!("delay {delay_ms}: unexpected state {other:?}"),
        }
        if let Some(pid) = pid_before_stop {
            assert!(wait_until_dead(pid).await, "delay {delay_ms}: child {pid}");
        }
        tunnel.stop().await;
    }
}

#[cfg(feature = "testing")]
#[tokio::test]
async fn fake_manager_runs_without_a_process() {
    let tunnel = TunnelManager::fake("https://fake.trycloudflare.com");
    tunnel.start(8471).await.expect("start");
    assert_eq!(
        tunnel.state(),
        TunnelState::Running {
            url: "https://fake.trycloudflare.com".to_string()
        }
    );
    assert_eq!(tunnel.child_pid(), None);
    tunnel.stop().await;
    assert_eq!(tunnel.state(), TunnelState::Stopped);
}

#[tokio::test]
#[ignore = "needs internet"]
async fn real_tunnel_serves_local_port() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\npf-ok",
                    )
                    .await;
                let _ = sock.shutdown().await;
            });
        }
    });

    let bin_dir = tempfile::tempdir().expect("tempdir");
    let tunnel = TunnelManager::new(bin_dir.path().to_path_buf());
    tunnel.start(port).await.expect("start real tunnel");
    let url = match tunnel.state() {
        TunnelState::Running { url } => url,
        other => panic!("expected Running, got {other:?}"),
    };

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("client");
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut last: String;
    loop {
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                let body = resp.text().await.expect("body");
                if body == "pf-ok" {
                    break;
                }
                last = format!("body {body:?}");
            }
            Ok(resp) => last = format!("status {}", resp.status()),
            Err(e) => last = format!("error {e}"),
        }
        assert!(
            Instant::now() < deadline,
            "{url} not serving after 60 s: {last}"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    tunnel.stop().await;
    assert_eq!(tunnel.state(), TunnelState::Stopped);
}

/// Set for the copy of this test binary that `killing_the_parent_kills_the_child` starts.
const HELPER_ENV: &str = "PF_TUNNEL_PARENT_HELPER";

/// Runs only inside the helper process: starts a tunnel, prints the child's id, then waits to
/// be killed.
#[tokio::test]
#[ignore = "helper process for killing_the_parent_kills_the_child"]
async fn parent_helper() {
    use std::io::Write;
    if std::env::var_os(HELPER_ENV).is_none() {
        return;
    }
    let tunnel = fake("ok");
    tunnel.start(8471).await.expect("start");
    println!("CHILD_PID={}", tunnel.child_pid().expect("child pid"));
    std::io::stdout().flush().unwrap();
    tokio::time::sleep(Duration::from_secs(120)).await;
}

/// Closing the console window or killing photofinder runs no destructors, so `kill_on_drop`
/// never fires. cloudflared must die with the process anyway, or the old public link stays up.
#[test]
fn killing_the_parent_kills_the_child() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let mut parent = Command::new(std::env::current_exe().unwrap())
        .args(["parent_helper", "--exact", "--ignored", "--nocapture"])
        .env(HELPER_ENV, "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start helper");
    let pid = BufReader::new(parent.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .find_map(|l| {
            l.strip_prefix("CHILD_PID=")
                .map(|p| p.trim().parse::<u32>().unwrap())
        })
        .expect("helper printed the child pid");
    assert!(process_alive(pid), "child {pid} is running");

    parent.kill().expect("kill helper"); // TerminateProcess / SIGKILL: no cleanup runs
    parent.wait().unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    while process_alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    let survived = process_alive(pid);
    if survived {
        // Do not leave the orphan behind for the next run.
        #[cfg(windows)]
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .status();
        #[cfg(not(windows))]
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
    assert!(!survived, "child {pid} outlived its killed parent");
}
