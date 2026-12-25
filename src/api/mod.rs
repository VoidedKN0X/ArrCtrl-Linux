// SPDX-License-Identifier: GPL-3.0-only
//! HTTP for every server (Http.kt, Api.kt). One client per saved server, kept while the server is
//! unchanged, with its own pinned certificate, credentials and (for qBittorrent) cookie session.
//!
//! Credentials only go to the server's own address: a redirect that leaves the server (another host,
//! another port, or from https down to plain http) is refused before anything is sent there.

pub mod dial;
pub mod json;
pub mod test;
pub mod tls;

pub mod arr;
pub mod autobrr;
pub mod bazarr;
pub mod cleanuparr;
pub mod health;
pub mod lidarr;
pub mod profiles;
pub mod prowlarr;
pub mod qbit;
pub mod radarr;
pub mod sonarr;
pub mod system;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

pub use json::J;

use crate::data::servers::{AuthKind, Server, ServiceType};

pub const USER_AGENT: &str = concat!("ArrCtrl/", env!("CARGO_PKG_VERSION"), " (Linux)");

/// A server answered with an HTTP error.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
    /// The answer's text, for services that explain a refusal (validation messages).
    pub body: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for ApiError {}

/// The server answered, but not with what the API sends (broken JSON, a web page).
#[derive(Debug)]
pub struct UnexpectedAnswer;

impl std::fmt::Display for UnexpectedAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unexpected answer")
    }
}
impl std::error::Error for UnexpectedAnswer {}

/// A request was redirected to another address; it was stopped before anything was sent there.
#[derive(Debug)]
pub struct RedirectBlocked;
impl std::fmt::Display for RedirectBlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("redirect to another host blocked")
    }
}
impl std::error::Error for RedirectBlocked {}

/// True when `url` is the server at `base`: same host and port, or an http → https upgrade on the
/// same host. Never https → http.
pub fn same_server(base: &url::Url, url: &url::Url) -> bool {
    let (Some(bh), Some(uh)) = (base.host_str(), url.host_str()) else { return false };
    if !bh.eq_ignore_ascii_case(uh) {
        return false;
    }
    let base_https = base.scheme() == "https";
    let url_https = url.scheme() == "https";
    if base_https && !url_https {
        return false;
    }
    url.port_or_known_default() == base.port_or_known_default() || (!base_https && url_https)
}

// ---------------------------------------------------------------- clients

struct Built {
    server: Server,
    normal: reqwest::Client,
    slow: reqwest::Client,
    cookies: Arc<Mutex<HashMap<String, String>>>,
}

static CLIENTS: Mutex<Option<HashMap<String, Arc<Built>>>> = Mutex::new(None);
static WRITES: Mutex<Option<HashMap<String, Arc<AtomicU64>>>> = Mutex::new(None);

/// A number that changes whenever a request other than GET or HEAD is sent to this server from the
/// app. Two equal values mean nothing was changed on the server through ArrCtrl in between.
pub fn write_mark(server_id: &str) -> u64 {
    WRITES.lock().ok().and_then(|w| w.as_ref().and_then(|m| m.get(server_id).map(|a| a.load(Ordering::SeqCst)))).unwrap_or(0)
}

fn note_write(server_id: &str) {
    if let Ok(mut w) = WRITES.lock() {
        w.get_or_insert_with(HashMap::new).entry(server_id.to_string()).or_insert_with(|| Arc::new(AtomicU64::new(0))).fetch_add(1, Ordering::SeqCst);
    }
}

/// Forgets every saved client and qBittorrent session (the app locked, or servers changed).
pub fn forget_clients() {
    if let Ok(mut c) = CLIENTS.lock() {
        *c = None;
    }
}

fn build_client(server: &Server, read_timeout: u64) -> reqwest::Client {
    let base = server.parsed_url();
    let pin = server.cert_sha256.clone();
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > 10 {
            return attempt.error(RedirectBlocked);
        }
        match &base {
            Some(b) if same_server(b, attempt.url()) => attempt.follow(),
            _ => attempt.error(RedirectBlocked),
        }
    });
    reqwest::Client::builder()
        .use_preconfigured_tls(tls::client_config(if pin.is_empty() { None } else { Some(pin) }))
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(read_timeout))
        .redirect(policy)
        .build()
        .expect("http client")
}

fn built(server: &Server, draft: bool) -> Arc<Built> {
    let make = || {
        Arc::new(Built {
            server: server.clone(),
            normal: build_client(server, 30),
            slow: build_client(server, 120),
            cookies: Arc::new(Mutex::new(HashMap::new())),
        })
    };
    if draft {
        return make();
    }
    let key = format!("{}|{}", server.id, server.url);
    let mut guard = CLIENTS.lock().expect("clients");
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some(b) = map.get(&key) {
        if b.server == *server {
            return b.clone();
        }
    }
    let b = make();
    map.insert(key, b.clone());
    b
}

/// What a request sends.
pub enum Body {
    None,
    Json(Value),
    Form(Vec<(String, String)>),
    Multipart(reqwest::multipart::Form),
    /// A POST/PATCH with an empty body.
    Empty,
}

/// The API of one saved server.
#[derive(Clone)]
pub struct Api {
    b: Arc<Built>,
}

impl Api {
    /// Client for a saved server; its qBittorrent session is kept between calls.
    pub fn new(server: &Server) -> Api {
        Api { b: built(server, false) }
    }

    /// Client for a draft (connection test before saving): a fresh session every time.
    pub fn draft(server: &Server) -> Api {
        Api { b: built(server, true) }
    }

    pub fn server(&self) -> &Server {
        &self.b.server
    }

    /// The absolute URL of an API path ("/system/status"), or `path` itself when it's already a URL.
    pub fn url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") { path.to_string() } else { self.b.server.api(path) }
    }

    /// Sends a request and returns the raw response (any status). Adds the server's credentials and
    /// session cookies; keeps qBittorrent's cookies from the answer.
    pub async fn raw(&self, method: reqwest::Method, path: &str, body: Body, slow: bool) -> Result<reqwest::Response> {
        let s = &self.b.server;
        let url = self.url(path);
        let parsed = url::Url::parse(&url)?;
        if let Some(base) = s.parsed_url() {
            if !same_server(&base, &parsed) {
                return Err(RedirectBlocked.into());
            }
        }
        let client = if slow { &self.b.slow } else { &self.b.normal };
        let mut req = client.request(method.clone(), parsed).header("Accept", "application/json");
        if !s.api_key.trim().is_empty() {
            req = req.header(s.kind.auth_header(), s.kind.auth_value(s.api_key.trim()));
        }
        if s.kind.auth() == AuthKind::Qbittorrent {
            let cookie = self.b.cookies.lock().map(|c| c.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")).unwrap_or_default();
            if !cookie.is_empty() {
                req = req.header("Cookie", cookie);
            }
            // qBittorrent checks these against its own address when CSRF protection is on.
            if let Some(base) = s.parsed_url() {
                req = req.header("Referer", base.as_str()).header("Origin", base.origin().ascii_serialization());
            }
        }
        req = match body {
            Body::None => req,
            Body::Json(v) => req.header("Content-Type", "application/json; charset=utf-8").body(v.to_string()),
            Body::Form(f) => req.form(&f),
            Body::Multipart(m) => req.multipart(m),
            Body::Empty => req.header("Content-Length", "0").body(Vec::<u8>::new()),
        };
        let writes = method != reqwest::Method::GET && method != reqwest::Method::HEAD;
        if writes {
            note_write(&s.id);
        }
        let r = req.send().await;
        if writes {
            note_write(&s.id);
        }
        let r = r?;
        if s.kind == ServiceType::Qbittorrent {
            if let Ok(mut jar) = self.b.cookies.lock() {
                for v in r.headers().get_all("set-cookie") {
                    if let Ok(v) = v.to_str() {
                        if let Some((k, rest)) = v.split(';').next().unwrap_or("").split_once('=') {
                            jar.insert(k.trim().to_string(), rest.trim().to_string());
                        }
                    }
                }
            }
        }
        Ok(r)
    }

    /// Forgets this server's qBittorrent session (signs in again on the next call).
    pub fn forget_session(&self) {
        if let Ok(mut c) = self.b.cookies.lock() {
            c.clear();
        }
    }

    async fn checked(&self, method: reqwest::Method, path: &str, body: Body, slow: bool) -> Result<String> {
        let r = self.raw(method, path, body, slow).await?;
        let status = r.status();
        let text = r.text().await.unwrap_or_default();
        if !status.is_success() {
            let message = status.canonical_reason().map(|s| s.to_string()).unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(ApiError { status: status.as_u16(), message, body: text }.into());
        }
        Ok(text)
    }

    /// The answer as JSON. Empty is null; a broken JSON answer or a web page (a proxy's sign-in page,
    /// an error page) is an [UnexpectedAnswer], never an empty list; other plain text (qBittorrent's
    /// "Ok.") is null, as before.
    fn parse(text: &str) -> Result<Value> {
        let t = text.trim();
        if t.is_empty() {
            return Ok(Value::Null);
        }
        match serde_json::from_str(t) {
            Ok(v) => Ok(v),
            Err(_) if t.starts_with(['{', '[', '<']) => Err(UnexpectedAnswer.into()),
            Err(_) => Ok(Value::Null),
        }
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        Self::parse(&self.checked(reqwest::Method::GET, path, Body::None, false).await?)
    }

    /// GET for answers that take long (interactive searches ask every indexer).
    pub async fn get_slow(&self, path: &str) -> Result<Value> {
        Self::parse(&self.checked(reqwest::Method::GET, path, Body::None, true).await?)
    }

    pub async fn get_text(&self, path: &str) -> Result<String> {
        self.checked(reqwest::Method::GET, path, Body::None, false).await
    }

    pub async fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let r = self.raw(reqwest::Method::GET, path, Body::None, false).await?;
        let status = r.status();
        if !status.is_success() {
            return Err(ApiError { status: status.as_u16(), message: format!("HTTP {}", status.as_u16()), body: String::new() }.into());
        }
        Ok(r.bytes().await?.to_vec())
    }

    pub async fn post_json(&self, path: &str, body: &Value) -> Result<Value> {
        Self::parse(&self.checked(reqwest::Method::POST, path, Body::Json(body.clone()), false).await?)
    }

    pub async fn post_json_slow(&self, path: &str, body: &Value) -> Result<Value> {
        Self::parse(&self.checked(reqwest::Method::POST, path, Body::Json(body.clone()), true).await?)
    }

    pub async fn put_json(&self, path: &str, body: &Value) -> Result<Value> {
        Self::parse(&self.checked(reqwest::Method::PUT, path, Body::Json(body.clone()), false).await?)
    }

    pub async fn delete(&self, path: &str) -> Result<Value> {
        Self::parse(&self.checked(reqwest::Method::DELETE, path, Body::None, false).await?)
    }

    pub async fn delete_json(&self, path: &str, body: &Value) -> Result<Value> {
        Self::parse(&self.checked(reqwest::Method::DELETE, path, Body::Json(body.clone()), false).await?)
    }

    /// PATCH with an empty body.
    pub async fn patch(&self, path: &str) -> Result<Value> {
        Self::parse(&self.checked(reqwest::Method::PATCH, path, Body::Empty, false).await?)
    }

    /// POST with an empty body.
    pub async fn post_empty(&self, path: &str) -> Result<Value> {
        Self::parse(&self.checked(reqwest::Method::POST, path, Body::Empty, false).await?)
    }

    /// POST of a form (application/x-www-form-urlencoded); returns the answer's text.
    pub async fn post_form(&self, path: &str, fields: &[(&str, &str)]) -> Result<String> {
        let f = fields.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        self.checked(reqwest::Method::POST, path, Body::Form(f), false).await
    }

    pub async fn post_form_slow(&self, path: &str, fields: &[(&str, &str)]) -> Result<String> {
        let f = fields.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        self.checked(reqwest::Method::POST, path, Body::Form(f), true).await
    }

    pub async fn post_multipart(&self, path: &str, form: reqwest::multipart::Form) -> Result<String> {
        self.checked(reqwest::Method::POST, path, Body::Multipart(form), false).await
    }

    /// Any method, any body; errors on HTTP failure like the others.
    pub async fn send(&self, method: reqwest::Method, path: &str, body: Body, slow: bool) -> Result<Value> {
        Self::parse(&self.checked(method, path, body, slow).await?)
    }
}

/// Percent-encodes a query value.
pub fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[cfg(test)]
mod parse_tests {
    use super::{Api, UnexpectedAnswer};

    #[test]
    fn broken_answers_are_errors() {
        assert!(Api::parse("").unwrap().is_null());
        assert!(Api::parse("Ok.").unwrap().is_null());
        assert_eq!(Api::parse("[1, 2]").unwrap().as_array().map(|a| a.len()), Some(2));
        for bad in ["{not json", "[{\"title\": \"x", "<html><body>Sign in</body></html>"] {
            assert!(Api::parse(bad).unwrap_err().downcast_ref::<UnexpectedAnswer>().is_some(), "{bad}");
        }
    }
}
