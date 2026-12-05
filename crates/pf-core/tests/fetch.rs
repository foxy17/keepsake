use httpmock::prelude::*;
use pf_core::Error;
use pf_core::fetch::download_verified;
use pf_core::models::RemoteFile;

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

    assert_eq!(calls.last(), Some(&(5, Some(5))));
}
