use httpmock::prelude::*;
use pf_core::Error;
use pf_core::fetch::{download_verified, download_verified_with_read_timeout};
use pf_core::models::RemoteFile;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

// sha256(b"hello")
const HELLO_SHA: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn remote(server: &MockServer, sha256: Option<&'static str>, size: Option<u64>) -> RemoteFile {
    RemoteFile {
        name: "x.bin",
        url: leak(server.url("/x.bin")),
        sha256,
        size,
    }
}

fn no_progress() -> impl FnMut(u64, Option<u64>) {
    |_, _| {}
}

#[test]
fn downloads_and_verifies_hash() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(GET).path("/x.bin");
        then.status(200).body("hello");
    });
    let dir = tempfile::tempdir().unwrap();
    let file = remote(&server, Some(HELLO_SHA), Some(5));

    let path = download_verified(&file, dir.path(), &mut no_progress()).unwrap();

    assert_eq!(path, dir.path().join("x.bin"));
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    assert!(!dir.path().join("x.bin.part").exists());
    assert_eq!(mock.calls(), 1);
}

#[test]
fn wrong_hash_is_error_and_leaves_nothing() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/x.bin");
        then.status(200).body("hello");
    });
    let dir = tempfile::tempdir().unwrap();
    let wrong = "0000000000000000000000000000000000000000000000000000000000000000";
    let file = remote(&server, Some(wrong), None);

    let err = download_verified(&file, dir.path(), &mut no_progress()).unwrap_err();

    assert!(matches!(err, Error::Net(_)), "got {err:?}");
    assert!(!dir.path().join("x.bin").exists());
    assert!(!dir.path().join("x.bin.part").exists());
}

#[test]
fn resumes_partial_file() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(GET).path("/x.bin").header("Range", "bytes=3-");
        then.status(206)
            .header("Content-Range", "bytes 3-4/5")
            .body("lo");
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.bin.part"), b"hel").unwrap();
    let file = remote(&server, Some(HELLO_SHA), Some(5));

    let path = download_verified(&file, dir.path(), &mut no_progress()).unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    assert!(!dir.path().join("x.bin.part").exists());
    assert_eq!(mock.calls(), 1);
}

#[test]
fn skips_when_present_with_expected_size() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(GET).path("/x.bin");
        then.status(200).body("hello");
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.bin"), b"howdy").unwrap();
    let file = remote(&server, Some(HELLO_SHA), Some(5));

    let path = download_verified(&file, dir.path(), &mut no_progress()).unwrap();

    assert_eq!(path, dir.path().join("x.bin"));
    assert_eq!(std::fs::read(&path).unwrap(), b"howdy");
    assert_eq!(mock.calls(), 0);
}

/// Checks the shape of a progress trace: starts at `first`, never goes backwards, always knows
/// the total, has no repeated calls, and ends at `(total, Some(total))`.
fn assert_progress_trace(calls: &[(u64, Option<u64>)], first: (u64, Option<u64>), total: u64) {
    assert_eq!(calls.first(), Some(&first), "trace {calls:?}");
    assert_eq!(calls.last(), Some(&(total, Some(total))), "trace {calls:?}");
    assert!(
        calls.iter().all(|&(_, t)| t == Some(total)),
        "trace {calls:?}"
    );
    assert!(
        calls.windows(2).all(|w| w[0].0 <= w[1].0),
        "trace {calls:?}"
    );
    assert!(calls.windows(2).all(|w| w[0] != w[1]), "trace {calls:?}");
}

#[test]
fn reports_progress() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/x.bin");
        then.status(200).body("hello");
    });
    let dir = tempfile::tempdir().unwrap();
    let file = remote(&server, Some(HELLO_SHA), None);
    let mut calls = Vec::new();

    download_verified(&file, dir.path(), &mut |done, total| {
        calls.push((done, total))
    })
    .unwrap();

    assert_progress_trace(&calls, (0, Some(5)), 5);
}

#[test]
fn reports_progress_when_resuming() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/x.bin").header("Range", "bytes=3-");
        then.status(206)
            .header("Content-Range", "bytes 3-4/5")
            .body("lo");
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.bin.part"), b"hel").unwrap();
    let file = remote(&server, Some(HELLO_SHA), None);
    let mut calls = Vec::new();

    download_verified(&file, dir.path(), &mut |done, total| {
        calls.push((done, total))
    })
    .unwrap();

    assert_progress_trace(&calls, (3, Some(5)), 5);
}

#[test]
fn stalled_response_times_out_and_keeps_part() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/x.bin").header("Range", "bytes=3-");
        then.status(206)
            .header("Content-Range", "bytes 3-4/5")
            .delay(Duration::from_secs(5))
            .body("lo");
    });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.bin.part"), b"hel").unwrap();
    let file = remote(&server, Some(HELLO_SHA), Some(5));

    let started = Instant::now();
    let err = download_verified_with_read_timeout(
        &file,
        dir.path(),
        Duration::from_millis(300),
        &mut no_progress(),
    )
    .unwrap_err();

    assert!(matches!(err, Error::Net(_)), "got {err:?}");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(
        std::fs::read(dir.path().join("x.bin.part")).unwrap(),
        b"hel"
    );
    assert!(!dir.path().join("x.bin").exists());
}

#[test]
fn stall_mid_body_times_out_and_keeps_received_bytes() {
    // A server that sends the headers and 3 of 5 body bytes, then goes silent.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut byte = [0u8; 1];
        while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
            request.push(byte[0]);
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhel")
            .unwrap();
        stream.flush().unwrap();
        std::thread::sleep(Duration::from_secs(5));
    });
    let dir = tempfile::tempdir().unwrap();
    let file = RemoteFile {
        name: "x.bin",
        url: leak(format!("http://{addr}/x.bin")),
        sha256: Some(HELLO_SHA),
        size: Some(5),
    };

    let started = Instant::now();
    let err = download_verified_with_read_timeout(
        &file,
        dir.path(),
        Duration::from_millis(300),
        &mut no_progress(),
    )
    .unwrap_err();

    assert!(matches!(err, Error::Net(_)), "got {err:?}");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(
        std::fs::read(dir.path().join("x.bin.part")).unwrap(),
        b"hel"
    );
    assert!(!dir.path().join("x.bin").exists());
}
