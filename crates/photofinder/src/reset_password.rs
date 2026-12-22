//! `Keepsake reset-password`: recovery that works on the database file, so it also works where
//! the dashboard's own loopback-only reset cannot (a container, or a stopped server).

use std::io::{self, BufRead, IsTerminal};
use std::path::Path;

use anyhow::{Context, Result, anyhow, ensure};
use pf_server::admin::{MIN_ADMIN_PASSWORD, hash_new_password};
use pf_server::config::keys;
use pf_store::Store;

pub fn run(data: &Path) -> Result<()> {
    let database = data.join("photofinder.db");
    ensure!(
        database.is_file(),
        "No Keepsake database at {}. Check --data-dir.",
        database.display()
    );
    if io::stdin().is_terminal() {
        eprintln!("New dashboard password, at least {MIN_ADMIN_PASSWORD} characters (visible):");
    }
    let password = read_password(&mut io::stdin().lock())?;
    let hash = tokio::runtime::Builder::new_current_thread()
        .build()?
        .block_on(hash_new_password(password))
        .map_err(|e| anyhow!("{}", e.message()))?;
    Store::reset_admin_password(&database, keys::ADMIN_PASSWORD_HASH, &hash)
        .with_context(|| format!("Cannot change the password in {}", database.display()))?;
    println!("Dashboard password changed. Everyone was signed out of the dashboard.");
    Ok(())
}

/// The first line without its line ending; spaces belong to the password.
fn read_password(input: &mut impl BufRead) -> Result<String> {
    let mut line = Vec::new();
    input.read_until(b'\n', &mut line)?;
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    }
    String::from_utf8(line).context("The password is not valid UTF-8 text")
}

#[test]
fn only_the_line_ending_is_removed() -> Result<()> {
    for (input, want) in [
        ("secret123\n", "secret123"),
        ("secret123\r\n", "secret123"),
        ("secret123", "secret123"),
        (" caf\u{e9} \t\r\r\nnext line\n", " caf\u{e9} \t\r"),
        ("", ""),
    ] {
        assert_eq!(read_password(&mut input.as_bytes())?, want, "{input:?}");
    }
    assert!(read_password(&mut &b"\xff\xfe\n"[..]).is_err());
    Ok(())
}
