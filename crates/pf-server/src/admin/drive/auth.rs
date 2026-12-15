use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, Instant};

use aws_lc_rs::{rand::SystemRandom, signature};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use reqwest::{Client, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use tokio::sync::Mutex;
use url::Url;

use crate::auth::{new_token, token_hash};
use crate::error::now;

const SCOPE: &str = "https://www.googleapis.com/auth/drive.readonly";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const SERVICE: &str = "google-service.json";
const CLIENT: &str = "google-client.json";
const REFRESH: &str = "google-refresh.json";
const SIGN_IN: &str = "Sign in to Google Drive again.";
const KEY_ERROR: &str = "Check the service account key in connectors/google-service.json.";
const NETWORK: &str = "Cannot reach Google. Check the server’s internet connection and try again.";
const SAVE_ERROR: &str =
    "Cannot save the Google connection. Check the data folder permissions and free space.";

#[derive(Default)]
pub(super) struct Auth {
    session: Mutex<Session>,
    #[cfg(test)]
    endpoint: Option<String>,
}

#[derive(Default)]
struct Session {
    pending: Option<Pending>,
    user: Option<Access>,
    service: Option<Access>,
}

struct Pending {
    state: String,
    verifier: String,
    redirect: String,
    client_id: String,
    created: Instant,
}

struct Access {
    token: String,
    expires: Instant,
    credential: [u8; 32],
}

#[derive(Deserialize)]
struct Credentials {
    web: WebClient,
}

#[derive(Deserialize)]
struct WebClient {
    client_id: String,
    client_secret: String,
    redirect_uris: Vec<String>,
}

#[derive(Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
}

#[derive(Deserialize, Serialize)]
struct Grant {
    client_id: String,
    refresh_token: String,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

impl Tokens {
    fn access(self, credential: &str) -> Access {
        Access {
            token: self.access_token,
            expires: Instant::now() + Duration::from_secs(self.expires_in.min(3600) - 60),
            credential: token_hash(credential),
        }
    }
}

impl Access {
    fn cached(&self, credential: &str) -> bool {
        self.expires > Instant::now() && self.credential == token_hash(credential)
    }
}

async fn read<T: DeserializeOwned>(data: &Path, file: &str) -> Result<T, String> {
    let bytes = tokio::fs::read(data.join("connectors").join(file))
        .await
        .map_err(|_| format!("Cannot read connectors/{file}. Check the file and permissions."))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| format!("Invalid connectors/{file}. Check the JSON file."))
}

async fn save(data: &Path, grant: &Grant) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let dir = data.join("connectors");
    let (file, temp) = tempfile::NamedTempFile::new_in(&dir)
        .map_err(|_| SAVE_ERROR)?
        .into_parts();
    let mut file = tokio::fs::File::from_std(file);
    let bytes = serde_json::to_vec(grant).map_err(|_| SAVE_ERROR)?;
    file.write_all(&bytes).await.map_err(|_| SAVE_ERROR)?;
    file.sync_all().await.map_err(|_| SAVE_ERROR)?;
    drop(file);
    temp.persist(dir.join(REFRESH)).map_err(|_| SAVE_ERROR)?;
    Ok(())
}

pub(super) async fn service_email(data: &Path) -> Option<String> {
    let account: ServiceAccount = read(data, SERVICE).await.ok()?;
    Some(account.client_email)
}

fn valid_redirect(uri: &str) -> bool {
    let Ok(url) = Url::parse(uri) else {
        return false;
    };
    let local = url.host_str() == Some("localhost")
        || url.host().is_some_and(|host| match host {
            url::Host::Ipv4(ip) => ip.is_loopback(),
            url::Host::Ipv6(ip) => ip.is_loopback(),
            _ => false,
        });
    (url.scheme() == "https" || (url.scheme() == "http" && local))
        && format!("{}/admin/", url.origin().ascii_serialization()) == uri
}

fn service_assertion(account: &ServiceAccount) -> Result<String, String> {
    let pem = account
        .private_key
        .trim()
        .strip_prefix("-----BEGIN PRIVATE KEY-----")
        .and_then(|s| s.strip_suffix("-----END PRIVATE KEY-----"))
        .ok_or(KEY_ERROR)?;
    let der = STANDARD
        .decode(pem.split_whitespace().collect::<String>())
        .map_err(|_| KEY_ERROR)?;
    let key = signature::RsaKeyPair::from_pkcs8(&der).map_err(|_| KEY_ERROR)?;
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let iat = now();
    let claims = json!({"iss": account.client_email, "aud": TOKEN, "scope": SCOPE, "iat": iat, "exp": iat + 3600});
    let input = format!("{header}.{}", URL_SAFE_NO_PAD.encode(claims.to_string()));
    let mut signature = vec![0; key.public_modulus_len()];
    key.sign(
        &signature::RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        input.as_bytes(),
        &mut signature,
    )
    .map_err(|_| KEY_ERROR)?;
    Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

impl Auth {
    #[cfg(test)]
    pub(super) fn with_endpoint(endpoint: String) -> Self {
        Self {
            endpoint: Some(endpoint),
            ..Self::default()
        }
    }

    pub(super) async fn begin(&self, data: &Path, redirect_uri: &str) -> Result<String, String> {
        let Credentials { web } = read(data, CLIENT).await?;
        if !valid_redirect(redirect_uri) || !web.redirect_uris.iter().any(|s| s == redirect_uri) {
            return Err("Register this dashboard’s exact /admin/ URL in Google Cloud and replace connectors/google-client.json. Use HTTPS or local loopback.".into());
        }
        let state = new_token().0;
        let verifier = new_token().0;
        let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
        url.query_pairs_mut()
            .append_pair("client_id", &web.client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", SCOPE)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", &state)
            .append_pair("code_challenge_method", "S256")
            .append_pair(
                "code_challenge",
                &URL_SAFE_NO_PAD.encode(token_hash(&verifier)),
            );
        self.session.lock().await.pending = Some(Pending {
            state,
            verifier,
            redirect: redirect_uri.into(),
            client_id: web.client_id,
            created: Instant::now(),
        });
        Ok(url.into())
    }

    pub(super) async fn finish(&self, data: &Path, state: &str, code: &str) -> Result<(), String> {
        let mut session = self.session.lock().await;
        let pending = session
            .pending
            .take_if(|p| p.state == state)
            .ok_or(SIGN_IN)?;
        let Credentials { web } = read(data, CLIENT).await?;
        if pending.created.elapsed() >= Duration::from_secs(600)
            || code.is_empty()
            || code.len() > 4096
            || web.client_id != pending.client_id
            || !web.redirect_uris.contains(&pending.redirect)
        {
            return Err(SIGN_IN.into());
        }
        let mut tokens = self
            .exchange(
                &[
                    ("grant_type", "authorization_code"),
                    ("client_id", &web.client_id),
                    ("client_secret", &web.client_secret),
                    ("redirect_uri", &pending.redirect),
                    ("code", code),
                    ("code_verifier", &pending.verifier),
                ],
                SIGN_IN,
            )
            .await?;
        let grant = Grant {
            client_id: web.client_id,
            refresh_token: tokens.refresh_token.take().ok_or(SIGN_IN)?,
        };
        save(data, &grant).await?;
        session.user = Some(tokens.access(&grant.refresh_token));
        Ok(())
    }

    pub(super) async fn disconnect(&self, data: &Path) -> Result<(), String> {
        let mut session = self.session.lock().await;
        session.pending = None;
        session.user = None;
        match tokio::fs::remove_file(data.join("connectors").join(REFRESH)).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(_) => Err(
                "Cannot remove the Google connection. Check the data folder permissions.".into(),
            ),
        }
    }

    pub(super) async fn invalidate(&self, service: bool) {
        let mut session = self.session.lock().await;
        if service {
            session.service = None;
        } else {
            session.user = None;
        }
    }

    pub(super) async fn token(&self, data: &Path, service: bool) -> Result<String, String> {
        let mut session = self.session.lock().await;
        let cached = if service {
            &mut session.service
        } else {
            &mut session.user
        };
        let access = if service {
            let account: ServiceAccount = read(data, SERVICE).await?;
            if let Some(access) = cached
                && access.cached(&account.private_key)
            {
                return Ok(access.token.clone());
            }
            let assertion = service_assertion(&account)?;
            self.exchange(
                &[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                    ("assertion", &assertion),
                ],
                "Google rejected the service account. Check its key and the server clock.",
            )
            .await?
            .access(&account.private_key)
        } else {
            let Credentials { web } = read(data, CLIENT).await?;
            let mut grant: Grant = read(data, REFRESH).await.map_err(|_| SIGN_IN)?;
            if grant.client_id != web.client_id {
                return Err(SIGN_IN.into());
            }
            if let Some(access) = cached
                && access.cached(&grant.refresh_token)
            {
                return Ok(access.token.clone());
            }
            let mut tokens = self
                .exchange(
                    &[
                        ("grant_type", "refresh_token"),
                        ("client_id", &web.client_id),
                        ("client_secret", &web.client_secret),
                        ("refresh_token", &grant.refresh_token),
                    ],
                    SIGN_IN,
                )
                .await?;
            if let Some(refresh_token) = tokens.refresh_token.take() {
                grant.refresh_token = refresh_token;
                save(data, &grant).await?;
            }
            tokens.access(&grant.refresh_token)
        };
        let token = access.token.clone();
        *cached = Some(access);
        Ok(token)
    }

    async fn exchange(&self, fields: &[(&str, &str)], rejected: &str) -> Result<Tokens, String> {
        let endpoint = TOKEN;
        #[cfg(test)]
        let endpoint = self.endpoint.as_deref().unwrap_or(endpoint);
        let client = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| NETWORK)?;
        let response = client
            .post(endpoint)
            .form(fields)
            .send()
            .await
            .map_err(|_| NETWORK)?;
        if response.status().is_server_error() || response.status().as_u16() == 429 {
            return Err("Google sign-in is busy. Try again later.".into());
        }
        if !response.status().is_success() {
            return Err(rejected.into());
        }
        let mut tokens: Tokens = response.json().await.map_err(|_| rejected)?;
        if tokens.access_token.is_empty()
            || tokens.expires_in <= 60
            || tokens
                .scope
                .as_deref()
                .is_some_and(|s| !s.split_whitespace().any(|v| v == SCOPE))
        {
            return Err(rejected.into());
        }
        tokens.refresh_token = tokens.refresh_token.filter(|r| !r.is_empty());
        Ok(tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::{encoding::AsDer, rsa::KeySize, signature::KeyPair};
    use axum::{Form, Json, Router, routing::post};
    use std::collections::HashMap;
    use std::fs;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    const REDIRECT: &str = "http://127.0.0.1:8470/admin/";
    type Fields = HashMap<String, String>;

    async fn server() -> (Auth, UnboundedReceiver<Fields>) {
        let (send, requests) = unbounded_channel();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/token", listener.local_addr().unwrap());
        let route = post(move |Form(form): Form<Fields>| async move {
            let mut response = json!({
                "scope": SCOPE,
                "access_token": form["grant_type"],
                "expires_in": 3600,
            });
            if form["grant_type"] == "authorization_code" {
                response["refresh_token"] = json!("saved");
            }
            send.send(form).unwrap();
            Json(response)
        });
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/token", route))
                .await
                .unwrap()
        });
        (Auth::with_endpoint(endpoint), requests)
    }

    fn credentials() -> tempfile::TempDir {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("connectors");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(CLIENT), json!({"web":{
            "client_id":"test-client", "client_secret":"local-secret", "redirect_uris":[REDIRECT],
            "token_uri":"https://untrusted.invalid/token",
        }}).to_string()).unwrap();
        data
    }

    #[tokio::test]
    async fn grant_uses_pkce_once_and_concurrent_refreshes_share_a_request() {
        let data = credentials();
        let dir = data.path();
        let (auth, mut requests) = server().await;
        assert!(
            auth.begin(dir, "https://other.example/admin/")
                .await
                .is_err()
        );
        let url = auth.begin(dir, REDIRECT).await.unwrap();
        assert!(!url.contains("local-secret"));
        let url = Url::parse(&url).unwrap();
        let params: Fields = url.query_pairs().into_owned().collect();
        assert_eq!(params["scope"], SCOPE);
        assert_eq!(params["access_type"], "offline");
        assert_eq!(params["code_challenge_method"], "S256");
        let state = &params["state"];
        assert!(auth.finish(dir, "invalid", "bad").await.is_err());
        auth.finish(dir, state, "valid").await.unwrap();
        assert!(auth.finish(dir, state, "replay").await.is_err());
        let exchange = requests.try_recv().unwrap();
        assert_eq!(exchange["code"], "valid");
        assert_eq!(exchange["redirect_uri"], REDIRECT);
        assert_eq!(
            params["code_challenge"],
            URL_SAFE_NO_PAD.encode(token_hash(&exchange["code_verifier"]))
        );
        assert_eq!(auth.token(dir, false).await.unwrap(), "authorization_code");
        let saved = dir.join("connectors").join(REFRESH);
        assert!(!fs::read_to_string(&saved).unwrap().contains("local-secret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(saved.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        auth.invalidate(false).await;
        let (a, b) = tokio::join!(auth.token(dir, false), auth.token(dir, false));
        assert_eq!(a.unwrap(), "refresh_token");
        assert_eq!(b.unwrap(), "refresh_token");
        assert_eq!(requests.try_recv().unwrap()["refresh_token"], "saved");
        assert!(requests.try_recv().is_err());
        auth.disconnect(dir).await.unwrap();
        assert!(!saved.exists());
        assert!(auth.token(dir, false).await.is_err());
    }

    #[tokio::test]
    async fn rejects_expired_or_disconnected_sign_in_before_exchange() {
        assert!(valid_redirect("https://photos.example/admin/"));
        for url in [
            "http://photos.example/admin/",
            "https://x@y/admin/",
            "https://x/admin/?next=x",
            "https://x/admin/../admin/",
        ] {
            assert!(!valid_redirect(url));
        }
        let data = credentials();
        let dir = data.path();
        let (auth, mut requests) = server().await;
        for expired in [true, false] {
            auth.begin(dir, REDIRECT).await.unwrap();
            let state = {
                let mut session = auth.session.lock().await;
                let pending = session.pending.as_mut().unwrap();
                if expired {
                    pending.created -= Duration::from_secs(601);
                }
                pending.state.clone()
            };
            if !expired {
                auth.disconnect(dir).await.unwrap();
            }
            assert!(auth.finish(dir, &state, "bad").await.is_err());
        }
        assert!(requests.try_recv().is_err());
    }

    #[tokio::test]
    async fn service_account_signs_read_only_claims_for_google_without_impersonation() {
        let data = credentials();
        let dir = data.path();
        let (auth, mut requests) = server().await;
        let key = signature::RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        let der = key.as_der().unwrap();
        let b64 = STANDARD.encode(der.as_ref());
        let cred = json!({
            "client_email":"service@example.org",
            "private_key":format!("-----BEGIN PRIVATE KEY-----\n{b64}\n-----END PRIVATE KEY-----\n"),
            "token_uri":"https://untrusted.invalid/token",
        });
        fs::write(dir.join("connectors").join(SERVICE), cred.to_string()).unwrap();
        auth.token(dir, true).await.unwrap();
        let fields = requests.try_recv().unwrap();
        assert_eq!(
            fields["grant_type"],
            "urn:ietf:params:oauth:grant-type:jwt-bearer"
        );
        let (signed, sig) = fields["assertion"].rsplit_once('.').unwrap();
        let verifier = signature::UnparsedPublicKey::new(
            &signature::RSA_PKCS1_2048_8192_SHA256,
            key.public_key().as_ref(),
        );
        verifier
            .verify(signed.as_bytes(), &URL_SAFE_NO_PAD.decode(sig).unwrap())
            .unwrap();
        let (_, body) = signed.split_once('.').unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap();
        assert_eq!(claims["scope"], SCOPE);
        assert_eq!(claims["iss"], "service@example.org");
        assert_eq!(claims["aud"], TOKEN);
        assert!(claims.get("sub").is_none());
        assert_eq!(
            claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
            3600
        );
        assert!(auth.token(dir, false).await.is_err());
        fs::remove_file(dir.join("connectors").join(SERVICE)).unwrap();
        assert!(auth.token(dir, true).await.is_err());
    }
}
