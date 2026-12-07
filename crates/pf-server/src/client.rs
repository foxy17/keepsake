//! `ClientInfo`: who is asking (address, country, device, HTTPS).

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};

use axum::extract::connect_info::MockConnectInfo;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{Extensions, HeaderMap};

use crate::config::Surface;
use crate::inflight::loopback_peer;

/// Longest user agent kept (the rest is cut off).
const MAX_USER_AGENT: usize = 512;

/// On [`Surface::Public`], when the TCP peer is a trusted proxy (see [`TrustPrivateProxy`]), the
/// address comes from `Cf-Connecting-Ip`, else the first `X-Forwarded-For` entry, else the
/// socket; `country` from `Cf-Ipcountry` (`XX` and `T1` ignored); `https` from
/// `X-Forwarded-Proto: https`. On [`Surface::Local`], and from any other peer, forwarded headers
/// are ignored: socket address, no country, `https` false.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientInfo {
    pub ip: String,
    pub country: Option<String>,
    pub user_agent: String,
    /// Short label such as "iPhone · Safari" (`pf_services::device_label`).
    pub device: String,
    pub https: bool,
}

/// Whether forwarded headers from a private-network peer are trusted on the public listener
/// (`--trust-private-proxy`, `PHOTOFINDER_TRUST_PRIVATE_PROXY`). Set as a request extension;
/// absent means off.
///
/// A loopback peer (cloudflared, or a proxy on the same machine) is always trusted. With this
/// on, so is a peer on a private network (10/8, 172.16/12, 192.168/16, fc00::/7, and their
/// IPv4-mapped forms): a reverse proxy on the Docker host reaches the container from the bridge
/// gateway. Any other peer's forwarded headers are ignored, so a guest reaching the port
/// directly (`--bind 0.0.0.0`) can't pose as a new address to the password limits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrustPrivateProxy(pub bool);

/// A private-network address: RFC 1918 IPv4, IPv6 unique-local, or either IPv4-mapped.
fn is_private(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_private(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// The request's TCP peer: the real connection, else a test mock.
fn peer(extensions: &Extensions) -> Option<SocketAddr> {
    extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0)
        .or_else(|| extensions.get::<MockConnectInfo<SocketAddr>>().map(|c| c.0))
}

/// Whether the peer may set forwarded headers: loopback always (a request without connection
/// info, only in test routers, counts as loopback), a private address when
/// [`TrustPrivateProxy`] is on.
fn trusted_proxy(extensions: &Extensions) -> bool {
    if loopback_peer(extensions) {
        return true;
    }
    let trust_private = extensions.get::<TrustPrivateProxy>().is_some_and(|t| t.0);
    trust_private && peer(extensions).is_some_and(|a| is_private(a.ip()))
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

fn valid_ip(s: &str) -> Option<String> {
    s.trim().parse::<IpAddr>().ok().map(|ip| ip.to_string())
}

impl ClientInfo {
    /// The address as rate limits see it: an IPv4 address as is, an IPv6 address by its /64
    /// network. One IPv6 connection usually owns a whole /64, so keying on the full address
    /// would give a guesser billions of fresh limit buckets.
    pub fn limit_key(&self) -> String {
        match self.ip.parse::<IpAddr>() {
            Ok(IpAddr::V6(v6)) => match v6.to_ipv4_mapped() {
                Some(v4) => v4.to_string(),
                None => {
                    let s = v6.segments();
                    let net = std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0);
                    format!("{net}/64")
                }
            },
            _ => self.ip.clone(),
        }
    }

    pub fn from_parts(parts: &Parts) -> Self {
        let surface = parts
            .extensions
            .get::<Surface>()
            .copied()
            .unwrap_or(Surface::Local);
        let socket_ip =
            peer(&parts.extensions).map_or_else(|| "127.0.0.1".to_string(), |a| a.ip().to_string());
        let headers = &parts.headers;
        let mut user_agent = header(headers, "user-agent").unwrap_or("").to_string();
        if user_agent.len() > MAX_USER_AGENT {
            let mut cut = MAX_USER_AGENT;
            while !user_agent.is_char_boundary(cut) {
                cut -= 1;
            }
            user_agent.truncate(cut);
        }
        let device = pf_services::device_label(&user_agent);

        if surface == Surface::Local || !trusted_proxy(&parts.extensions) {
            return ClientInfo {
                ip: socket_ip,
                country: None,
                user_agent,
                device,
                https: false,
            };
        }
        let ip = header(headers, "cf-connecting-ip")
            .and_then(valid_ip)
            .or_else(|| {
                header(headers, "x-forwarded-for")
                    .and_then(|v| v.split(',').next())
                    .and_then(valid_ip)
            })
            .unwrap_or(socket_ip);
        let country = header(headers, "cf-ipcountry")
            .map(str::to_ascii_uppercase)
            .filter(|c| c != "XX" && c != "T1");
        let https =
            header(headers, "x-forwarded-proto").is_some_and(|p| p.eq_ignore_ascii_case("https"));
        ClientInfo {
            ip,
            country,
            user_agent,
            device,
            https,
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for ClientInfo {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Infallible> {
        Ok(Self::from_parts(parts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{body_json, call};
    use axum::body::Body;
    use axum::http::Request;
    use axum::routing::get;
    use axum::{Extension, Json, Router};

    fn with_ip(ip: &str) -> ClientInfo {
        ClientInfo {
            ip: ip.to_string(),
            country: None,
            user_agent: String::new(),
            device: String::new(),
            https: false,
        }
    }

    #[test]
    fn limit_key_groups_ipv6_by_64() {
        assert_eq!(with_ip("203.0.113.7").limit_key(), "203.0.113.7");
        assert_eq!(
            with_ip("2001:db8:1:2:aaaa:bbbb:cccc:dddd").limit_key(),
            "2001:db8:1:2::/64"
        );
        assert_eq!(
            with_ip("2001:db8:1:2::9").limit_key(),
            with_ip("2001:db8:1:2:ffff::1").limit_key()
        );
        assert_ne!(
            with_ip("2001:db8:1:2::9").limit_key(),
            with_ip("2001:db8:1:3::9").limit_key()
        );
        assert_eq!(with_ip("::ffff:198.51.100.4").limit_key(), "198.51.100.4");
        assert_eq!(with_ip("not an ip").limit_key(), "not an ip");
    }

    /// A router echoing the `ClientInfo` of requests from `peer` on `surface`.
    fn probe_from(surface: Surface, peer: &str, trust_private: bool) -> Router {
        Router::new()
            .route(
                "/info",
                get(|c: ClientInfo| async move {
                    Json(serde_json::json!({
                        "ip": c.ip, "country": c.country, "user_agent": c.user_agent,
                        "device": c.device, "https": c.https,
                    }))
                }),
            )
            .layer(Extension(surface))
            .layer(Extension(TrustPrivateProxy(trust_private)))
            .layer(MockConnectInfo(peer.parse::<SocketAddr>().unwrap()))
    }

    /// Requests from a LAN peer, 10.0.0.5, without `--trust-private-proxy`.
    fn probe(surface: Surface) -> Router {
        probe_from(surface, "10.0.0.5:5555", false)
    }

    fn forwarded() -> axum::http::request::Builder {
        Request::get("/info")
            .header("cf-connecting-ip", "203.0.113.9")
            .header("x-forwarded-for", "198.51.100.1, 10.0.0.1")
            .header("cf-ipcountry", "IN")
            .header("x-forwarded-proto", "https")
            .header(
                "user-agent",
                "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1",
            )
    }

    /// The tunnel: cloudflared connects from loopback.
    #[tokio::test]
    async fn client_info_public_uses_cf_headers() {
        let r = probe_from(Surface::Public, "127.0.0.1:5555", false);
        let v = body_json(call(&r, forwarded().body(Body::empty()).unwrap()).await).await;
        assert_eq!(v["ip"], "203.0.113.9");
        assert_eq!(v["country"], "IN");
        assert_eq!(v["https"], true);
        assert!(v["user_agent"].as_str().unwrap().contains("iPhone"));
        assert_eq!(
            v["device"],
            pf_services::device_label(v["user_agent"].as_str().unwrap())
        );

        // Without Cf-Connecting-Ip: first X-Forwarded-For entry; XX/T1 countries are ignored.
        let req = Request::get("/info")
            .header("x-forwarded-for", " 198.51.100.1 , 10.0.0.1")
            .header("cf-ipcountry", "XX")
            .body(Body::empty())
            .unwrap();
        let v = body_json(call(&r, req).await).await;
        assert_eq!(v["ip"], "198.51.100.1");
        assert_eq!(v["country"], serde_json::Value::Null);
        assert_eq!(v["https"], false);

        let req = Request::get("/info")
            .header("cf-ipcountry", "T1")
            .body(Body::empty())
            .unwrap();
        let v = body_json(call(&r, req).await).await;
        assert_eq!(v["ip"], "127.0.0.1", "falls back to the socket address");
        assert_eq!(v["country"], serde_json::Value::Null);
        assert_eq!(v["user_agent"], "");

        let r = probe_from(Surface::Public, "[::1]:5555", false);
        let v = body_json(call(&r, forwarded().body(Body::empty()).unwrap()).await).await;
        assert_eq!(v["ip"], "203.0.113.9", "IPv6 loopback");
    }

    #[tokio::test]
    async fn client_info_local_ignores_forwarded_headers() {
        let r = probe_from(Surface::Local, "127.0.0.1:5555", true);
        let v = body_json(call(&r, forwarded().body(Body::empty()).unwrap()).await).await;
        assert_eq!(v["ip"], "127.0.0.1");
        assert_eq!(v["country"], serde_json::Value::Null);
        assert_eq!(v["https"], false);
        assert!(v["user_agent"].as_str().unwrap().contains("iPhone"));
    }

    /// `--bind 0.0.0.0`: a guest reaching the public port directly can't pick its own address.
    #[tokio::test]
    async fn client_info_ignores_headers_from_other_peers() {
        let v = body_json(
            call(
                &probe(Surface::Public),
                forwarded().body(Body::empty()).unwrap(),
            )
            .await,
        )
        .await;
        assert_eq!(v["ip"], "10.0.0.5");

        for (peer, trust_private) in [
            ("10.0.0.5:5555", false),
            ("192.168.1.20:5555", false),
            ("[fd00::5]:5555", false),
            ("203.0.113.80:5555", false),
            // Public and link-local addresses are never trusted.
            ("203.0.113.80:5555", true),
            ("[2001:db8::5]:5555", true),
            ("[fe80::1]:5555", true),
            ("169.254.1.1:5555", true),
        ] {
            let r = probe_from(Surface::Public, peer, trust_private);
            let v = body_json(call(&r, forwarded().body(Body::empty()).unwrap()).await).await;
            let want = peer.parse::<SocketAddr>().unwrap().ip().to_string();
            assert_eq!(v["ip"], want.as_str(), "{peer} {trust_private}");
            assert_eq!(v["country"], serde_json::Value::Null, "{peer}");
            assert_eq!(v["https"], false, "{peer}");
            assert!(v["user_agent"].as_str().unwrap().contains("iPhone"));
        }
    }

    /// `--trust-private-proxy`: a reverse proxy on the Docker host, seen from the bridge gateway.
    #[tokio::test]
    async fn client_info_trusts_a_private_proxy_when_asked() {
        for peer in [
            "172.17.0.1:5555",
            "10.0.0.5:5555",
            "192.168.1.20:5555",
            "[fd00::5]:5555",
            "[::ffff:172.17.0.1]:5555",
        ] {
            let r = probe_from(Surface::Public, peer, true);
            let v = body_json(call(&r, forwarded().body(Body::empty()).unwrap()).await).await;
            assert_eq!(v["ip"], "203.0.113.9", "{peer}");
            assert_eq!(v["country"], "IN", "{peer}");
            assert_eq!(v["https"], true, "{peer}");
        }
    }
}
