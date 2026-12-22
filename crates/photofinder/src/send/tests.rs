//! `send` against a fake ssh: this test program again, running [`fake_ssh`].

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};

use super::archive::{self, Progress};
use super::library::Library;
use super::{Ssh, parse_host, send};

const COMMAND: &str = "KEEPSAKE_FAKE_SSH_COMMAND";
const SERVER: &str = "KEEPSAKE_FAKE_SSH_SERVER";
const BEHAVIOR: &str = "KEEPSAKE_FAKE_SSH_BEHAVIOR";

/// Not a test of its own: the server side when started by [`Fixture::send`].
#[test]
fn fake_ssh() {
    let Ok(command) = std::env::var(COMMAND) else {
        return;
    };
    let server = PathBuf::from(std::env::var_os(SERVER).unwrap());
    let behavior = std::env::var(BEHAVIOR).unwrap();
    // The test harness has printed a line by now, like a login script would.
    let code = serve(&command, &server, &behavior).unwrap_or_else(|e| {
        eprintln!("fake server: {e:#}");
        1
    });
    io::stdout().flush().unwrap();
    std::process::exit(code);
}

/// Runs `a && b && c` like the server's shell. Returns the exit code.
fn serve(command: &str, server: &Path, behavior: &str) -> Result<i32> {
    for step in command.split(" && ") {
        if let Some(word) = step.strip_prefix("echo ") {
            println!("{word}");
            continue;
        }
        let verb = step
            .strip_prefix(r#"PATH="$HOME/.local/bin:/usr/local/bin:$PATH" keepsake receive "#)
            .with_context(|| format!("Unexpected command: {step}"))?;
        log(server, verb)?;
        let words: Vec<_> = verb.split(' ').collect();
        let incoming = server.join(words[1]);
        match (words[0], behavior) {
            (_, "not installed") => return Ok(127),
            (_, "unreachable") => return Ok(255),
            ("list", "refuse") if words.get(2) != Some(&"--replace") => {
                println!("This server already has a library.");
                return Ok(1);
            }
            ("list", "protocol 2") => println!("keepsake-receive 2"),
            ("list", _) => {
                let free = if behavior == "small disk" {
                    1 << 30
                } else {
                    1u64 << 40
                };
                println!("Welcome!\r\nkeepsake-receive 1 {free}");
                for (path, size) in tree(&incoming)? {
                    println!("{size}\t{path}");
                }
            }
            ("put", "full disk") => {
                io::stdin().read_exact(&mut [0; 2000])?;
                return Ok(1);
            }
            ("put", _) => {
                let limit = behavior.strip_prefix("drop after ").map(str::parse);
                unpack(
                    io::stdin().take(limit.unwrap_or(Ok(u64::MAX))?),
                    &incoming,
                    server,
                )?;
            }
            ("finish", "bad library") => return Ok(1),
            ("finish", _) => println!("Gallery ready"),
            _ => bail!("Unexpected verb: {verb}"),
        }
    }
    Ok(0)
}

fn log(server: &Path, line: &str) -> Result<()> {
    let mut log = File::options()
        .create(true)
        .append(true)
        .open(server.join("log"))?;
    Ok(writeln!(log, "{line}")?)
}

/// Like GNU tar, leaves a short file behind when the stream ends early.
fn unpack(input: impl Read, target: &Path, server: &Path) -> Result<()> {
    let mut archive = tar::Archive::new(input);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_str().context("name")?.to_owned();
        let output = target.join(&path);
        if entry.header().entry_type().is_dir() {
            ensure!(entry.header().mode()? == 0o700);
            fs::create_dir_all(output)?;
            continue;
        }
        ensure!(entry.header().entry_type().is_file() && entry.header().mode()? == 0o600);
        log(server, &format!("got {path}"))?;
        let mut mtime = None;
        for extension in entry.pax_extensions()?.context("no pax header")? {
            let extension = extension?;
            if extension.key()? == "mtime" {
                let (secs, nanos) = extension.value()?.split_once('.').context("mtime")?;
                mtime = Some(Duration::new(secs.parse()?, nanos.parse()?));
            }
        }
        let mut file = File::create(output)?;
        let size = io::copy(&mut entry, &mut file)?;
        ensure!(size == entry.header().size()?, "Unexpected EOF in archive");
        file.set_modified(UNIX_EPOCH + mtime.context("no mtime")?)?;
    }
    Ok(())
}

/// Path to size of every file below `root`.
fn tree(root: &Path) -> Result<HashMap<String, u64>> {
    let mut files = HashMap::new();
    if root.exists() {
        for entry in walkdir::WalkDir::new(root) {
            let entry = entry?;
            if entry.file_type().is_file() {
                let path = entry.path().strip_prefix(root)?.to_str().context("name")?;
                files.insert(path.replace('\\', "/"), entry.metadata()?.len());
            }
        }
    }
    Ok(files)
}

fn millis(path: &Path) -> Result<u128> {
    Ok(path
        .metadata()?
        .modified()?
        .duration_since(UNIX_EPOCH)?
        .as_millis())
}

/// 170 bytes in one name, within the limit of every file system involved.
fn long_name() -> String {
    format!("{}.jpg", "\u{936}\u{93f}\u{935}".repeat(18))
}

struct Fixture {
    dir: tempfile::TempDir,
    export: PathBuf,
    server: PathBuf,
}

impl Fixture {
    fn new() -> Result<Fixture> {
        let dir = tempfile::tempdir()?;
        let export = dir.path().join("export");
        let server = dir.path().join("server");
        fs::create_dir(&server)?;
        let long = format!(
            "photos/1/{}/{}",
            "deep folder ".repeat(9).trim(),
            long_name()
        );
        for (i, (path, size)) in [
            ("data/photofinder.db", 5000),
            ("data/cache/thumbs/1/1.jpg", 700),
            ("photos/1/caf\u{e9} \u{1f389}.jpg", 40_000),
            ("photos/1/empty.txt", 0),
            ("photos/2/z.jpg", 300_000),
            (&long, 1234),
        ]
        .into_iter()
        .enumerate()
        {
            let path = export.join(path);
            fs::create_dir_all(path.parent().unwrap())?;
            let mut file = File::create(path)?;
            file.write_all(&vec![i as u8 + 1; size])?;
            file.set_modified(UNIX_EPOCH + Duration::from_millis(1_700_000_000_123 + i as u64))?;
        }
        fs::create_dir(export.join("photos/3"))?;
        Ok(Fixture {
            dir,
            export,
            server,
        })
    }

    fn send(&self, behavior: &str, replace: bool) -> Result<()> {
        let (server, behavior) = (self.server.clone(), behavior.to_owned());
        let ssh = Ssh {
            host: "me@server".into(),
            command: Box::new(move |remote| {
                let mut fake = Command::new(std::env::current_exe().unwrap());
                fake.args(["--exact", "send::tests::fake_ssh", "--nocapture"])
                    .env(COMMAND, remote)
                    .env(SERVER, &server)
                    .env(BEHAVIOR, &behavior);
                fake
            }),
        };
        send(
            &self.dir.path().join("library"),
            &self.export,
            &ssh,
            replace,
        )
    }

    fn incoming(&self) -> PathBuf {
        self.server.join(Library::scan(&self.export).unwrap().id)
    }

    /// What the server was asked to do and which files arrived there, since the last call.
    fn log(&self) -> Vec<String> {
        let path = self.server.join("log");
        let log = fs::read_to_string(&path).unwrap_or_default();
        let _ = fs::remove_file(path);
        log.lines().map(str::to_owned).collect()
    }

    fn arrived(&self) -> Vec<String> {
        let got = |l: String| l.strip_prefix("got ").map(str::to_owned);
        self.log().into_iter().filter_map(got).collect()
    }

    fn assert_complete(&self) -> Result<()> {
        let sent = tree(&self.export)?;
        let incoming = self.incoming();
        assert_eq!(tree(&incoming)?, sent);
        for path in sent.keys() {
            let (from, to) = (self.export.join(path), incoming.join(path));
            assert_eq!(fs::read(&from)?, fs::read(&to)?, "{path}");
            assert_eq!(millis(&from)?, millis(&to)?, "{path}");
        }
        Ok(())
    }
}

#[test]
fn first_send_then_nothing_left_to_send() -> Result<()> {
    let f = Fixture::new()?;
    f.send("", false)?;
    f.assert_complete()?;
    assert!(f.incoming().join("photos/3").is_dir(), "empty event");
    let id = Library::scan(&f.export)?.id;
    assert_eq!(id.len(), 32);
    assert!(id.bytes().all(|b| b"0123456789abcdef".contains(&b)));
    let log = f.log();
    assert_eq!(log.len(), 4 + 6);
    assert_eq!(log[..2], [format!("list {id}"), format!("put {id}")]);
    assert_eq!(
        log[7..],
        [
            "got data/photofinder.db".to_owned(),
            format!("list {id}"),
            format!("finish {id}")
        ]
    );
    f.send("", false)?;
    assert_eq!(f.arrived(), [""; 0]);
    f.assert_complete()
}

#[test]
fn an_interrupted_send_continues_with_the_rest() -> Result<()> {
    let f = Fixture::new()?;
    let error = f.send("drop after 100000", false).unwrap_err().to_string();
    assert!(error.contains("Run the same command again"), "{error}");
    let first = f.arrived();
    assert_eq!(first.last().unwrap(), "photos/2/z.jpg", "{first:?}");
    let partial = f.incoming().join("photos/2/z.jpg").metadata()?.len();
    assert!(partial < 300_000, "{partial}");

    f.send("", false)?;
    assert_eq!(f.arrived(), ["photos/2/z.jpg", "data/photofinder.db"]);
    f.assert_complete()
}

#[test]
fn a_file_with_another_size_is_sent_again() -> Result<()> {
    let f = Fixture::new()?;
    f.send("", false)?;
    f.log();
    fs::write(f.incoming().join("photos/1/empty.txt"), b"x")?;
    fs::write(f.incoming().join("data/cache/thumbs/1/1.jpg"), b"short")?;
    f.send("", false)?;
    assert_eq!(
        f.arrived(),
        ["data/cache/thumbs/1/1.jpg", "photos/1/empty.txt"]
    );
    f.assert_complete()
}

#[test]
fn another_export_does_not_reuse_files() -> Result<()> {
    let f = Fixture::new()?;
    f.send("", false)?;
    f.log();
    fs::write(f.export.join("data/photofinder.db"), b"another export")?;
    f.send("", false)?;
    assert_eq!(f.arrived().len(), 6);
    f.assert_complete()
}

#[test]
fn the_server_can_refuse_unless_replacing() -> Result<()> {
    let f = Fixture::new()?;
    let error = f.send("refuse", false).unwrap_err().to_string();
    assert!(error.contains("did not accept"), "{error}");
    assert!(error.contains("already has a library"), "{error}");
    assert_eq!(f.log().len(), 1);
    f.send("refuse", true)?;
    let log = f.log();
    let flagged = log.iter().filter(|l| l.ends_with(" --replace")).count();
    assert_eq!(flagged, 3, "both lists and finish: {log:?}");
    f.assert_complete()
}

#[test]
fn failures_say_what_to_do() -> Result<()> {
    let f = Fixture::new()?;
    for (behavior, want) in [
        ("not installed", "Set it up on the server first"),
        ("unreachable", "could not connect"),
        ("protocol 2", "same Keepsake version"),
        ("small disk", "the server has 1073.7 MB free"),
        ("full disk", "Run the same command again"),
        ("bad library", "Run the same command again"),
    ] {
        let error = format!("{:#}", f.send(behavior, false).unwrap_err());
        assert!(error.contains(want), "{behavior}: {error}");
    }
    Ok(())
}

#[test]
fn a_missing_folder_is_exported_first() -> Result<()> {
    let mut f = Fixture::new()?;
    f.export = f.dir.path().join("new export");
    assert!(f.send("", false).is_err(), "no library to export");
    assert!(!f.export.exists());
    let library = f.dir.path().join("library");
    fs::create_dir(&library)?;
    crate::transfer::seed_library(&library, false)?;
    f.send("", false)?;
    assert!(f.arrived().contains(&"photos/1/party.jpg".to_owned()));
    f.assert_complete()
}

#[test]
fn only_a_finished_export_is_sent() -> Result<()> {
    let f = Fixture::new()?;
    let wal = f.export.join("data/photofinder.db-wal");
    fs::write(&wal, b"x")?;
    assert!(f.send("", false).is_err());
    fs::remove_file(wal)?;
    fs::remove_file(f.export.join("data/photofinder.db"))?;
    let error = f.send("", false).unwrap_err().to_string();
    assert!(error.contains("not a Keepsake export"), "{error}");
    assert!(f.log().is_empty());
    Ok(())
}

#[test]
fn links_are_refused() -> Result<()> {
    let f = Fixture::new()?;
    let outside = f.dir.path().join("outside");
    fs::create_dir(&outside)?;
    fs::write(outside.join("secret"), b"secret")?;
    let link = f.export.join("photos").join("link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, link)?;
    #[cfg(windows)]
    ensure!(
        Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(&outside)
            .output()?
            .status
            .success()
    );
    let error = f.send("", false).unwrap_err().to_string();
    assert!(error.contains("link"), "{error}");
    assert!(f.log().is_empty());
    Ok(())
}

#[test]
fn a_file_changed_after_the_scan_stops_the_archive() -> Result<()> {
    let f = Fixture::new()?;
    let library = Library::scan(&f.export)?;
    let files: Vec<_> = library.files.iter().collect();
    let photo = f.export.join("photos/2/z.jpg");
    for size in [299_999, 300_001] {
        fs::write(&photo, vec![0; size])?;
        let mut out = Vec::new();
        let error = archive::write(&library, &files, &mut out, &mut Progress::new(1));
        let error = format!("{:#}", error.unwrap_err());
        assert!(
            error.contains("photos/2/z.jpg") && error.contains("changed"),
            "{error}"
        );
        assert!(
            !out.ends_with(&[0; 1024]),
            "the archive must stay unfinished"
        );
    }
    Ok(())
}

#[test]
fn times_before_1970_become_zero_like_in_the_index() -> Result<()> {
    let f = Fixture::new()?;
    let photo = File::options()
        .write(true)
        .open(f.export.join("photos/2/z.jpg"))?;
    photo.set_modified(SystemTime::UNIX_EPOCH - Duration::from_millis(1500))?;
    f.send("", false)?;
    assert_eq!(millis(&f.incoming().join("photos/2/z.jpg"))?, 0);
    Ok(())
}

#[test]
fn hosts_cannot_become_ssh_options() {
    for host in ["me@server", "server", "root@2001:db8::1", "me@10.0.0.1"] {
        assert_eq!(parse_host(host).as_deref(), Ok(host));
    }
    for host in [
        "",
        "-oProxyCommand=x",
        "me@-oProxyCommand=x",
        "@server",
        "me@",
        "a b",
    ] {
        assert!(parse_host(host).is_err(), "{host:?}");
    }
}

#[test]
fn ssh_arguments() {
    let args = |port| -> Vec<String> {
        let command = (Ssh::new("me@server".into(), port).command)("remote words");
        assert_eq!(command.get_program(), "ssh");
        let args = command.get_args();
        args.map(|a| a.to_str().unwrap().to_owned()).collect()
    };
    let common = ["-T", "-o", "ServerAliveInterval=15"];
    let target = ["--", "me@server", "remote words"];
    assert_eq!(args(None), [&common[..], &target].concat());
    assert_eq!(
        args(Some(2222)),
        [&common[..], &["-p", "2222"], &target].concat()
    );
}
