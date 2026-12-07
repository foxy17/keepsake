//! Stand-in for `cloudflared` used by the `pf-tunnel` tests.
//!
//! The mode comes from `--fake-mode <mode>` (anywhere on the command line) or else the
//! `FAKE_MODE` environment variable; the default is `ok`. Every other argument is ignored.
//!
//! - `ok`: prints the quick-tunnel banner line to stderr after 100 ms, then sleeps forever.
//! - `exit`: prints `ERR failed to request quick Tunnel` and exits with status 1.
//! - `die_later`: prints the banner line, then exits after 300 ms.
//! - `silent`: prints nothing and sleeps forever.
//! - `slow`: like `ok`, but prints the banner line after 2 s.

use std::io::Write;
use std::thread::sleep;
use std::time::Duration;

const BANNER: &str = "INF |  https://quiet-river-demo.trycloudflare.com  |";

fn mode() -> String {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--fake-mode")
        && let Some(m) = args.get(i + 1)
    {
        return m.clone();
    }
    std::env::var("FAKE_MODE").unwrap_or_else(|_| "ok".to_string())
}

fn say(line: &str) {
    let mut err = std::io::stderr();
    let _ = writeln!(err, "{line}");
    let _ = err.flush();
}

fn sleep_forever() -> ! {
    loop {
        sleep(Duration::from_secs(3600));
    }
}

fn main() {
    match mode().as_str() {
        "exit" => {
            say("ERR failed to request quick Tunnel");
            std::process::exit(1);
        }
        "die_later" => {
            say(BANNER);
            sleep(Duration::from_millis(300));
            std::process::exit(0);
        }
        "silent" => sleep_forever(),
        "slow" => {
            sleep(Duration::from_secs(2));
            say(BANNER);
            sleep_forever();
        }
        _ => {
            sleep(Duration::from_millis(100));
            say(BANNER);
            sleep_forever();
        }
    }
}
