//! cloudflared quick-tunnel process manager.
//!
//! Runs `cloudflared tunnel --no-autoupdate --url http://127.0.0.1:<port>`, reads the public
//! `https://<name>.trycloudflare.com` URL from its stderr, and tracks the process state.

mod locate;
mod manager;
mod parent_death;

pub use locate::{cloudflared_download, locate_cloudflared};
pub use manager::{TunnelManager, TunnelState, parse_quick_tunnel_url};
