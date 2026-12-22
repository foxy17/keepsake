//! `Keepsake reset-password` as a separate process, also while a server uses the same database.

use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use pf_store::Store;
use reqwest::{Client, StatusCode};
use serde_json::json;

fn keepsake(data: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_Keepsake"));
    command.arg("--data-dir").arg(data);
    command
}

fn reset(data: &Path, input: &str) -> Output {
    let mut child = keepsake(data)
        .arg("reset-password")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The command may refuse and exit before it reads the password.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn failure(data: &Path, input: &str) -> String {
    let output = reset(data, input);
    assert!(!output.status.success());
    String::from_utf8(output.stderr).unwrap()
}

fn success(data: &Path, input: &str) {
    let output = reset(data, input);
    assert!(output.status.success(), "{output:?}");
    let text = [output.stdout, output.stderr].concat();
    assert!(!String::from_utf8(text).unwrap().contains(input.trim()));
}

#[test]
fn refuses_without_changing_anything() {
    let dir = tempfile::tempdir().unwrap();
    let error = failure(dir.path(), "long enough\n");
    assert!(error.contains("No Keepsake database"), "{error}");
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);

    let database = dir.path().join("photofinder.db");
    std::fs::write(&database, []).unwrap();
    let error = failure(dir.path(), "long enough\n");
    assert!(error.contains("not a Keepsake database"), "{error}");
    assert_eq!(database.metadata().unwrap().len(), 0);

    std::fs::remove_file(&database).unwrap();
    let store = Store::open(&database).unwrap();
    let error = failure(dir.path(), "seven77\r\n");
    assert!(error.contains("at least 8 characters"), "{error}");
    assert_eq!(store.get_setting("admin_password_hash").unwrap(), None);
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn changes_the_password_of_a_running_server() {
    let dir = tempfile::tempdir().unwrap();
    // The dashboard port and the guest port after it.
    let port = loop {
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = first.local_addr().unwrap().port();
        if port < 65535 && TcpListener::bind((Ipv4Addr::LOCALHOST, port + 1)).is_ok() {
            break port;
        }
    };
    let _server = Server(
        keepsake(dir.path())
            .args(["--gallery-only", "--port", &port.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let api = format!("http://127.0.0.1:{port}/admin/api");
    let browser = Client::builder().cookie_store(true).build().unwrap();
    let mut waited = 0;
    while browser.get(format!("{api}/state")).send().await.is_err() {
        assert!(waited < 300, "the server did not start");
        waited += 1;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let login = async |client: &Client, password: &str| {
        let request = client.post(format!("{api}/login"));
        let request = request.json(&json!({ "password": password }));
        request.send().await.unwrap().status()
    };
    let signed_in = async || {
        let url = format!("{api}/state");
        let state = browser.get(url).send().await.unwrap();
        let state: serde_json::Value = state.json().await.unwrap();
        state["authenticated"].as_bool().unwrap()
    };

    // The first password, on a database that has none.
    success(dir.path(), "first password\n");
    assert_eq!(
        login(&browser, "first password").await,
        StatusCode::NO_CONTENT
    );
    assert!(signed_in().await);

    success(dir.path(), " caf\u{e9} password \r\n");
    assert!(!signed_in().await);
    assert_eq!(
        login(&browser, "first password").await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        login(&browser, " caf\u{e9} password ").await,
        StatusCode::NO_CONTENT
    );
    assert!(signed_in().await);
}
