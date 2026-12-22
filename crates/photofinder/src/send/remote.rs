//! Runs `keepsake receive` on the server through the `ssh` program. ssh asks for passwords and
//! host keys on the terminal itself, and the server's error messages go straight there too.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, ErrorKind};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};

use anyhow::{Context, Result, anyhow, bail, ensure};

use super::RETRY;

/// Each listing starts with this, the protocol number and the free space in bytes.
const HEADER: &str = "keepsake-receive ";
const PROTOCOL: &str = "1";
/// Ends the first listing, while the connection stays open for the files.
const LISTED: &str = "keepsake-listed";
/// What ssh itself exits with when it fails, and a shell when a program does not exist.
const SSH_FAILED: i32 = 255;
const NOT_FOUND: i32 = 127;

/// `user@host` or a host name from the ssh configuration; nothing ssh could take as an option.
pub fn parse_host(value: &str) -> Result<String, String> {
    let invalid = |part: &str| part.is_empty() || part.starts_with('-');
    if value.split('@').any(invalid)
        || value.contains(|c: char| c.is_whitespace() || c.is_control())
    {
        return Err("use the form user@server".into());
    }
    Ok(value.to_owned())
}

pub struct Ssh {
    pub host: String,
    /// The process that runs a command line on the server. Tests replace it.
    pub command: Box<dyn Fn(&str) -> Command>,
}

impl Ssh {
    pub fn new(host: String, port: Option<u16>) -> Ssh {
        let target = host.clone();
        let command = move |remote: &str| {
            let mut ssh = Command::new("ssh");
            // No terminal on the server, it would alter the files. Notice a dead connection.
            ssh.args(["-T", "-o", "ServerAliveInterval=15"]);
            if let Some(port) = port {
                ssh.args(["-p", &port.to_string()]);
            }
            ssh.args(["--", &target, remote]);
            ssh
        };
        Ssh {
            host,
            command: Box::new(command),
        }
    }

    fn start(&self, remote: &str, stdin: Stdio, stdout: Stdio) -> Result<Child> {
        (self.command)(remote)
            .stdin(stdin)
            .stdout(stdout)
            .spawn()
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => anyhow!(
                    "The ssh program is missing. On Windows, add OpenSSH Client under Settings > \
                     System > Optional features."
                ),
                _ => anyhow!(e).context("Cannot start ssh"),
            })
    }
}

/// Path to size of the files the server has.
pub type Received = HashMap<String, u64>;

pub struct Receiver<'a> {
    pub ssh: &'a Ssh,
    pub id: &'a str,
    pub replace: bool,
}

impl Receiver<'_> {
    fn verb(&self, verb: &str, replace: bool) -> String {
        let id = self.id;
        let replace = if replace { " --replace" } else { "" };
        format!(
            r#"PATH="$HOME/.local/bin:/usr/local/bin:$PATH" keepsake receive {verb} {id}{replace}"#
        )
    }

    /// Lists, receives and lists again over one connection, so ssh asks for a password once.
    /// `send` gets the first listing and the server's tar input. Returns the second listing.
    pub fn upload(
        &self,
        send: impl FnOnce(&Received, u64, &mut ChildStdin) -> Result<()>,
    ) -> Result<Received> {
        let list = self.verb("list", self.replace);
        let put = self.verb("put", false);
        let remote = format!("{list} && echo {LISTED} && {put} && {list}");
        let mut child = self.ssh.start(&remote, Stdio::piped(), Stdio::piped())?;
        let mut stdin = child.stdin.take().context("ssh has no input")?;
        let mut stdout = BufReader::new(child.stdout.take().context("ssh has no output")?);

        let (before, free) = match read_listing(&mut stdout) {
            Ok(Listing {
                files: Some(files),
                free,
                ended: true,
                ..
            }) => (files, free),
            Ok(listing) => {
                drop(stdin);
                io::copy(&mut stdout, &mut io::sink())?;
                return Err(self.refused(child.wait()?, &listing.noise));
            }
            Err(e) => {
                stop(&mut child);
                return Err(e);
            }
        };

        let delivered = match send(&before, free, &mut stdin) {
            Ok(()) => true,
            Err(e) if closed_by_server(&e) => false,
            Err(e) => {
                // Before the input closes: the server must not take this for the end.
                stop(&mut child);
                return Err(e.context(RETRY));
            }
        };
        drop(stdin);
        let after = read_listing(&mut stdout);
        let status = child.wait()?;
        ensure!(
            delivered && status.success(),
            "{RETRY}.\nThe server or the connection stopped. Any message from it is above."
        );
        after?
            .files
            .with_context(|| format!("{RETRY}.\nThe server did not list the files it received"))
    }

    /// Checks and activates the library. The server's output goes to the terminal.
    pub fn finish(&self) -> Result<()> {
        let remote = self.verb("finish", self.replace);
        let status = self
            .ssh
            .start(&remote, Stdio::null(), Stdio::inherit())?
            .wait()?;
        match status.code() {
            Some(0) => Ok(()),
            Some(SSH_FAILED) => bail!("ssh lost the connection to {}", self.ssh.host),
            _ => bail!("The server did not start the library. Its message is above."),
        }
    }

    /// Why there was no first listing.
    fn refused(&self, status: ExitStatus, noise: &str) -> anyhow::Error {
        let host = &self.ssh.host;
        let reason = match status.code() {
            Some(SSH_FAILED) => format!("ssh could not connect to {host}. Its message is above."),
            Some(0 | NOT_FOUND) => format!(
                "Keepsake did not answer on {host}. Set it up on the server first, then run the \
                 same command again."
            ),
            _ => format!("{host} did not accept the library. Its message is above."),
        };
        if noise.trim().is_empty() {
            anyhow!(reason)
        } else {
            anyhow!("{reason}\n\nThe server printed:\n{noise}")
        }
    }
}

fn stop(ssh: &mut Child) {
    let _ = ssh.kill();
    let _ = ssh.wait();
}

fn closed_by_server(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<io::Error>()
        .is_some_and(|e| e.kind() == ErrorKind::BrokenPipe)
}

#[derive(Default)]
struct Listing {
    /// `None` when the header never came.
    files: Option<Received>,
    /// Bytes the server can still store.
    free: u64,
    /// Whether [`LISTED`] ended it, not the end of the output.
    ended: bool,
    /// What came before the header, for example from a login script.
    noise: String,
}

fn read_listing(output: &mut impl BufRead) -> Result<Listing> {
    let mut listing = Listing::default();
    let mut raw = Vec::new();
    while output.read_until(b'\n', &mut raw)? > 0 {
        let text = String::from_utf8_lossy(&raw);
        let line = text.trim_end_matches(['\r', '\n']);
        if line == LISTED {
            listing.ended = true;
            break;
        }
        match &mut listing.files {
            Some(files) => {
                let (size, path) = line
                    .split_once('\t')
                    .and_then(|(size, path)| Some((size.parse().ok()?, path)))
                    .with_context(|| format!("Unexpected line from the server: {line}"))?;
                files.insert(path.to_owned(), size);
            }
            None => match line.strip_prefix(HEADER).map(|h| h.split_once(' ')) {
                Some(Some((PROTOCOL, free))) => {
                    listing.files = Some(Received::new());
                    listing.free = free
                        .parse()
                        .with_context(|| format!("Unexpected line from the server: {line}"))?;
                }
                Some(_) => bail!(
                    "The server and this computer use different transfer versions. Install the \
                     same Keepsake version on both."
                ),
                None => {
                    listing.noise.push_str(line);
                    listing.noise.push('\n');
                }
            },
        }
        raw.clear();
    }
    Ok(listing)
}
