// SPDX-License-Identifier: GPL-3.0-only
//! HTTP for every server (Http.kt, Api.kt). One client per saved server, kept while the server is
//! unchanged, with its own pinned certificate, credentials and (for qBittorrent) cookie session.
//!
//! Credentials only go to the server's own address: a redirect that leaves the server (another host,
//! another port, or from https down to plain http) is refused before anything is sent there.

pub mod sent_on;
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
use std::sync::{Arc, Mutex, OnceLock};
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

impl ApiError {
    /// Why the server refused a change, in its own words: the *arr apps send a list of checks that failed or a message,
    /// qBittorrent one line of text. Empty when it says nothing, or for any other kind of error.
    pub fn reasons(&self) -> Vec<String> {
        if !matches!(self.status, 400 | 409 | 422) {
            return vec![];
        }
        let text = self.body.trim();
        let mut l: Vec<String> = match serde_json::from_str::<Value>(text) {
            Ok(Value::Array(l)) => l.iter().filter_map(|o| o.s("errorMessage")).collect(),
            Ok(v @ Value::Object(_)) => v.s("message").or_else(|| v.s("errorMessage")).into_iter().collect(),
            _ if text.is_empty() || text == self.message || text.len() > 300 || text.contains('\n') || text.starts_with(['<', '{', '[']) => vec![],
            _ => vec![text.to_string()],
        };
        l.dedup();
        l.truncate(5);
        l
    }
}

/// The server answered, but not with what the API sends (broken JSON, a web page).
#[derive(Debug)]
pub struct UnexpectedAnswer;

impl std::fmt::Display for UnexpectedAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unexpected answer")
    }
}
impl std::error::Error for UnexpectedAnswer {}

/// A change went out and no answer came: the server may have carried it out, or not.
#[derive(Debug)]
pub struct NoAnswer(reqwest::Error);
impl std::fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no answer to a change")
    }
}
impl std::error::Error for NoAnswer {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// A change was answered with a web page, such as the sign-in page of a proxy in front of the server: the
/// server itself most likely never got it. None of these servers answers a change with a page.
#[derive(Debug)]
pub struct WebPage;
impl std::fmt::Display for WebPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a web page instead of an answer")
    }
}
impl std::error::Error for WebPage {}

/// What a failed change means: only a connection that couldn't be made, or a redirect that was stopped, says
/// that it wasn't carried out.
fn of_change(e: anyhow::Error) -> anyhow::Error {
    match e.downcast::<reqwest::Error>() {
        Ok(e) if e.is_connect() || e.is_redirect() || e.is_builder() => e.into(),
        Ok(e) => NoAnswer(e).into(),
        Err(e) => e,
    }
}

/// The failure of a POST that changes nothing: no [NoAnswer], no [WebPage].
pub fn only_asked(e: anyhow::Error) -> anyhow::Error {
    let e = match e.downcast::<NoAnswer>() {
        Ok(NoAnswer(e)) => return e.into(),
        Err(e) => e,
    };
    if e.downcast_ref::<WebPage>().is_some() { UnexpectedAnswer.into() } else { e }
}

/// A request was redirected to another address; it was stopped before anything was sent there.
#[derive(Debug)]
pub struct RedirectBlocked;
impl std::fmt::Display for RedirectBlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("redirect to another host blocked")
    }
}
impl std::error::Error for RedirectBlocked {}

/// The saved login couldn't be read: the keyring doesn't answer. Nothing was sent.
#[derive(Debug)]
pub struct NoKey;
impl std::fmt::Display for NoKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::i18n::t("This phone's keyring doesn't answer, so the saved sign-in can't be read now. Try again in a moment."))
    }
}
impl std::error::Error for NoKey {}

/// The saved login of this server (its id) can't be read any more. Nothing was sent.
#[derive(Debug)]
pub struct LostLogin(pub String);
impl std::fmt::Display for LostLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::i18n::t("The saved sign-in for this server can't be read any more. Enter it again."))
    }
}
impl std::error::Error for LostLogin {}

/// `e` means that nothing was sent, as the saved login can't be read (now): it says nothing about the server.
pub fn not_asked(e: &anyhow::Error) -> bool {
    e.downcast_ref::<NoKey>().is_some() || e.downcast_ref::<LostLogin>().is_some() || e.downcast_ref::<crate::data::servers::Locked>().is_some()
}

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

/// What the server said to this key or password last ([Api::turn]).
#[derive(Default, Clone, Copy)]
struct Said {
    taken: Option<std::time::Instant>,
    /// How often it refused.
    refused: u32,
    /// How often the one that went ahead got no answer to its sign-in.
    unknown: u32,
}

/// A 401 of a proxy in front of the server, which asks for a sign-in of its own: it says nothing about the saved one.
fn by_proxy(h: &reqwest::header::HeaderMap) -> bool {
    h.get("www-authenticate").and_then(|v| v.to_str().ok()).is_some_and(|v| !v.to_ascii_lowercase().starts_with("bearer"))
}

/// One request goes ahead while this lives.
pub struct Ahead<'a> {
    of: &'a Built,
    /// When the server had taken the sign-in before this one.
    before: Option<std::time::Instant>,
    _alone: tokio::sync::MutexGuard<'a, ()>,
}

impl Drop for Ahead<'_> {
    fn drop(&mut self) {
        let mut said = self.of.said.lock().unwrap_or_else(|e| e.into_inner());
        if said.taken == self.before {
            said.unknown += 1;
        }
    }
}

struct Built {
    server: Server,
    /// Not saved yet: what is typed goes out, also when that is no login.
    draft: bool,
    normal: reqwest::Client,
    slow: reqwest::Client,
    changes: reqwest::Client,
    slow_changes: reqwest::Client,
    cookies: Arc<Mutex<HashMap<String, String>>>,
    /// The saved key or password as it stands in the file (refused.rs), read once.
    stored: OnceLock<Option<String>>,
    said: Mutex<Said>,
    /// Held by the request that goes ahead.
    ahead: tokio::sync::Mutex<()>,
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

/// `changes`: for everything that isn't a GET ([sent_on]).
fn build_client(server: &Server, read_timeout: u64, changes: bool) -> reqwest::Client {
    let base = server.parsed_url();
    let pin = server.cert_sha256.clone();
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > 10 {
            return attempt.error(RedirectBlocked);
        }
        match &base {
            Some(b) if same_server(b, attempt.url()) => match sent_on::refuse(&attempt).filter(|_| changes) {
                Some(e) => attempt.error(e),
                None => attempt.follow(),
            },
            _ => attempt.error(RedirectBlocked),
        }
    });
    reqwest::Client::builder()
        // (No Referer: after a redirect it would give the full address here to the other server.)
        .referer(false)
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
            draft,
            normal: build_client(server, 30, false),
            slow: build_client(server, 120, false),
            changes: build_client(server, 30, true),
            slow_changes: build_client(server, 120, true),
            cookies: Arc::new(Mutex::new(HashMap::new())),
            stored: OnceLock::new(),
            said: Mutex::default(),
            ahead: tokio::sync::Mutex::const_new(()),
        })
    };
    if draft {
        return make();
    }
    // (One without the login beside one with it, or each would end the other's session: [Api::live].)
    let key = format!("{}|{}|{}", server.id, server.url, server.no_login());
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

    /// This one with the saved login as it reads now. One made while that couldn't be read (the keyring didn't answer,
    /// or the app was locked) has none, and may be kept for as long as a page is open. An error when it still can't
    /// be read: a request without it would only be refused, and count as a failed sign-in.
    pub fn live(&self) -> Result<Api> {
        use crate::data::servers::{Locked, Login, login_of};
        let s = &self.b.server;
        if !s.no_login() || s.id.is_empty() {
            return Ok(self.clone());
        }
        match crate::rt::aside(|| login_of(&s.id)) {
            Login::Unread => Err(NoKey.into()),
            Login::Locked => Err(Locked.into()),
            Login::Lost => Err(LostLogin(s.id.clone()).into()),
            Login::Is(now) if !self.b.draft => Ok(Api::new(&now)),
            Login::Is(_) | Login::None => Ok(self.clone()),
        }
    }

    /// The absolute URL of an API path ("/system/status"), or `path` itself when it's already a URL.
    pub fn url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") { path.to_string() } else { self.b.server.api(path) }
    }

    /// Sends a request and returns the raw response (any status). Adds the server's credentials and
    /// session cookies; keeps qBittorrent's cookies from the answer.
    pub async fn raw(&self, method: reqwest::Method, path: &str, body: Body, slow: bool) -> Result<reqwest::Response> {
        let me = &self.live()?;
        let s = &me.b.server;
        let url = me.url(path);
        let parsed = url::Url::parse(&url)?;
        if let Some(base) = s.parsed_url() {
            if !same_server(&base, &parsed) {
                return Err(RedirectBlocked.into());
            }
        }
        let client = match (method == reqwest::Method::GET, slow) {
            (true, false) => &me.b.normal,
            (true, true) => &me.b.slow,
            (false, false) => &me.b.changes,
            (false, true) => &me.b.slow_changes,
        };
        let mut req = client.request(method.clone(), parsed).header("Accept", "application/json");
        if !s.api_key.trim().is_empty() {
            req = req.header(s.kind.auth_header(), s.kind.auth_value(s.api_key.trim()));
        }
        if s.kind.auth() == AuthKind::Qbittorrent {
            let cookie = me.b.cookies.lock().map(|c| c.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")).unwrap_or_default();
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
            if let Ok(mut jar) = me.b.cookies.lock() {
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

    /// The saved key or password as it stands in the file, for refused.rs; None for a sign-in that isn't saved yet.
    fn stored(&self) -> Option<&str> {
        let s = &self.b.server;
        self.b.stored.get_or_init(|| if self.b.draft || s.id.is_empty() { None } else { crate::data::servers::stored_login(&s.id, s.uses_login()) }).as_deref()
    }

    /// The server refused exactly this sign-in before: it isn't sent again by itself.
    pub fn known_refused(&self) -> Result<()> {
        match self.stored() {
            Some(e) if crate::refused::is(&self.b.server.id, e) => Err(ApiError { status: 401, message: "Refused before".into(), body: String::new() }.into()),
            _ => Ok(()),
        }
    }

    /// Before a sign-in is sent. When the server didn't take it lately, one goes ahead (while [Ahead] lives) and the others
    /// wait for its answer: a wrong one that goes out several times at once may block the address.
    pub async fn turn(&self) -> Result<Option<Ahead<'_>>> {
        let said = || *self.b.said.lock().unwrap_or_else(|e| e.into_inner());
        self.known_refused()?;
        let before = said();
        if self.b.draft || before.taken.is_some_and(|t| t.elapsed().as_secs() < 600) {
            return Ok(None);
        }
        let ahead = self.b.ahead.lock().await;
        self.known_refused()?;
        let now = said();
        if now.refused != before.refused {
            return Err(ApiError { status: 401, message: "Refused before".into(), body: String::new() }.into());
        }
        // (Not reached, or an answer that says nothing about the sign-in: nobody waits for that one by one.)
        Ok(if now.taken != before.taken || now.unknown != before.unknown { None } else { Some(Ahead { of: &self.b, before: now.taken, _alone: ahead }) })
    }

    /// The same for signing in with a password: when it was taken last, and one at a time.
    pub fn taken_at(&self) -> Option<std::time::Instant> {
        self.b.said.lock().unwrap_or_else(|e| e.into_inner()).taken
    }

    pub async fn alone(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.b.ahead.lock().await
    }

    /// What the server said to the key or the password.
    pub fn told(&self, taken: bool) {
        let before = {
            let mut said = self.b.said.lock().unwrap_or_else(|e| e.into_inner());
            said.refused += u32::from(!taken);
            std::mem::replace(&mut said.taken, taken.then(std::time::Instant::now))
        };
        let Some(e) = self.stored() else { return };
        if before.is_some() && taken {
            return;
        }
        if taken { crate::refused::forget(&self.b.server.id) } else { crate::refused::remember(&self.b.server.id, e) }
    }

    async fn checked(&self, method: reqwest::Method, path: &str, body: Body, slow: bool) -> Result<String> {
        let changes = method != reqwest::Method::GET && method != reqwest::Method::HEAD;
        let failed = |e: anyhow::Error| if changes { of_change(e) } else { e };
        let me = &self.live().map_err(failed)?;
        let by_key = !me.b.server.uses_login();
        if by_key {
            me.known_refused()?;
        }
        // (A change may take long: nobody waits for it.)
        let _ahead = if by_key && !changes && !slow { me.turn().await? } else { None };
        let r = me.raw(method, path, body, slow).await.map_err(failed)?;
        let status = r.status();
        let proxy = by_proxy(r.headers());
        let html = r.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|v| v.to_ascii_lowercase().contains("html"));
        // (An answer that breaks off is no empty one.)
        let text = match r.text().await {
            Ok(x) => x,
            Err(_) if !status.is_success() => String::new(),
            Err(e) => return Err(failed(e.into())),
        };
        let page = text.trim_start().starts_with('<');
        if by_key && status.is_success() && !page {
            me.told(true);
        } else if status.as_u16() == 401 && (proxy || page) {
            return Err(if changes { WebPage.into() } else { UnexpectedAnswer.into() });
        } else if by_key && status.as_u16() == 401 {
            me.told(false);
        }
        if !status.is_success() {
            let message = status.canonical_reason().map(|s| s.to_string()).unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(ApiError { status: status.as_u16(), message, body: text }.into());
        }
        if changes && (html || text.trim_start().starts_with('<')) {
            return Err(WebPage.into());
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

#[cfg(test)]
mod turn_tests {
    use super::*;

    #[tokio::test]
    async fn a_wrong_key_goes_out_once() {
        for (status, sent) in [(401, 1), (200, 3)] {
            let (base, seen) = sent_on::server(status, "", "{}");
            let api = Api::new(&Server { url: base, api_key: "example".into(), ..Server::new(ServiceType::Radarr) });
            let one = || api.checked(reqwest::Method::GET, "/old", Body::None, false);
            let all = tokio::join!(one(), one(), one());
            assert_eq!([all.0, all.1, all.2].iter().filter(|r| r.is_ok()).count(), if status == 200 { 3 } else { 0 });
            assert_eq!(seen.lock().unwrap().len(), sent);
        }
    }

    /// Taken long ago, and now a server that says nothing: the waiting ones don't go one by one.
    #[tokio::test]
    async fn waiting_isnt_one_by_one() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            while let Ok((mut c, _)) = l.accept().await {
                tokio::spawn(async move {
                    let _ = c.read(&mut [0u8; 4096]).await;
                    tokio::time::sleep(Duration::from_millis(600)).await;
                });
            }
        });
        let api = Api::new(&Server { url, api_key: "example".into(), ..Server::new(ServiceType::Radarr) });
        api.b.said.lock().unwrap().taken = Some(std::time::Instant::now().checked_sub(Duration::from_secs(700)).unwrap());
        let start = std::time::Instant::now();
        let one = || api.checked(reqwest::Method::GET, "/old", Body::None, false);
        let all = tokio::join!(one(), one(), one());
        assert!(all.0.is_err() && all.1.is_err() && all.2.is_err());
        assert!(start.elapsed().as_millis() < 1600, "{:?}", start.elapsed());
    }
}

#[cfg(test)]
mod redirect_tests {
    use super::*;

    async fn send(base: &str, m: reqwest::Method) -> std::result::Result<(), String> {
        let s = Server { url: base.to_string(), ..Server::new(ServiceType::Radarr) };
        Api::draft(&s).checked(m, "/old", Body::None, false).await.map(|_| ()).map_err(|e| crate::ui::util::humanize(&e))
    }

    #[tokio::test]
    async fn a_change_that_would_go_on_as_a_get_isnt_done() {
        use reqwest::Method;
        for status in [301, 302, 303] {
            for m in [Method::DELETE, Method::POST, Method::PUT, Method::PATCH] {
                let (base, seen) = sent_on::server(status, "/new", "{}");
                let e = send(&base, m.clone()).await.unwrap_err();
                assert!(e.contains("(127.0.0.1), so it wasn't carried out"), "{status} {m}: {e}");
                // Sent once, and nothing went on.
                let seen = seen.lock().unwrap();
                assert!(seen.len() == 1 && seen[0].ends_with("/old"), "{seen:?}");
            }
        }
        // With 307 and 308 the change itself goes on, and what is only read may always go on.
        for (status, m) in [(307, Method::DELETE), (308, Method::POST), (302, Method::GET)] {
            let (base, seen) = sent_on::server(status, "/new", "{}");
            send(&base, m.clone()).await.unwrap();
            let seen = seen.lock().unwrap();
            assert!(seen.len() == 2 && seen[1] == format!("{m} /new"), "{seen:?}");
        }
        // To another server never, whatever the status.
        for status in [301, 302, 303, 307, 308] {
            let (other, there) = sent_on::server(200, "", "{}");
            let (base, seen) = sent_on::server(status, &format!("{other}/new"), "{}");
            assert!(send(&base, Method::POST).await.is_err());
            assert!(seen.lock().unwrap().len() == 1 && there.lock().unwrap().is_empty());
        }
    }
}

#[cfg(test)]
mod no_answer_tests {
    use super::*;
    use reqwest::Method;

    /// A server on this computer that gives `answer` to everything and closes; and how many requests it got.
    fn server(answer: &'static str) -> (Api, Arc<AtomicU64>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (at, n) = (l.local_addr().unwrap(), Arc::new(AtomicU64::new(0)));
        let n2 = n.clone();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let (mut all, mut b) = (Vec::<u8>::new(), [0u8; 4096]);
                while !all.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut b) {
                        Ok(k @ 1..) => all.extend(&b[..k]),
                        _ => break,
                    }
                }
                n2.fetch_add(1, Ordering::SeqCst);
                let _ = c.write_all(answer.as_bytes());
            }
        });
        (Api::draft(&Server { url: format!("http://{at}"), ..Server::new(ServiceType::Radarr) }), n)
    }

    #[test]
    fn the_servers_own_reasons() {
        let e = |status: u16, body: &str| ApiError { status, message: "Bad Request".into(), body: body.into() };
        let two = r#"[{"propertyName":"","errorMessage":"Unable to connect"},{"errorMessage":"Name taken"},{"errorMessage":"Name taken"},{"x":1}]"#;
        assert_eq!(e(400, two).reasons(), ["Unable to connect", "Name taken"]);
        assert_eq!(e(400, r#"{"message":"No such profile","description":"at Radarr.Api"}"#).reasons(), ["No such profile"]);
        assert_eq!(e(409, "Cannot make save path\n").reasons(), ["Cannot make save path"]);
        for (status, body) in [(400, ""), (400, "Bad Request"), (400, "<html>no</html>"), (400, "[{"), (400, "{}"), (409, "one\ntwo"), (500, two), (404, r#"{"message":"NotFound"}"#)] {
            assert!(e(status, body).reasons().is_empty(), "{status} {body}");
        }
        let long = format!(r#"[{{"errorMessage":"{}"}}]"#, "word ".repeat(80));
        let said = crate::ui::util::humanize(&e(400, &long).into());
        assert!(said.ends_with("word…") && said.chars().count() < 200, "{said}");
    }

    #[tokio::test]
    async fn a_change_without_an_answer_is_unknown_and_goes_out_once() {
        for answer in ["", "HTTP/1.1 200 OK\r\nContent-Length: 90\r\n\r\n[{\"id\""] {
            let (api, n) = server(answer);
            for m in [Method::POST, Method::DELETE] {
                let e = api.checked(m, "/command", Body::Empty, false).await.unwrap_err();
                assert!(e.downcast_ref::<NoAnswer>().is_some(), "{answer}: {e:?}");
                assert!(crate::ui::util::humanize(&e).starts_with("Not known if this was done"));
            }
            assert_eq!(n.load(Ordering::SeqCst), 2);
            // What is only read: an error, and never an empty list.
            let e = api.get("/movie").await.unwrap_err();
            assert!(e.downcast_ref::<NoAnswer>().is_none() && crate::ui::util::humanize(&e).starts_with("Can't reach"), "{e:?}");
        }
        // Refused with an error: not done. Nobody there: it never went out.
        let (api, _) = server("HTTP/1.1 500 no\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        assert!(api.delete("/movie/1").await.unwrap_err().downcast_ref::<ApiError>().is_some());
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let gone = Api::draft(&Server { url: format!("http://{closed}"), ..Server::new(ServiceType::Radarr) });
        assert!(gone.delete("/movie/1").await.unwrap_err().downcast_ref::<NoAnswer>().is_none());
    }

    #[tokio::test]
    async fn a_web_page_is_no_answer_to_a_change() {
        for answer in ["HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 7\r\nConnection: close\r\n\r\nSign in", "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\n <html/>"] {
            let (api, _) = server(answer);
            assert!(api.post_form("/torrents/delete", &[]).await.unwrap_err().downcast_ref::<WebPage>().is_some());
            assert!(api.delete("/movie/1").await.unwrap_err().downcast_ref::<WebPage>().is_some());
        }
    }

    /// A proxy's own 401 is no word of the server about the saved sign-in.
    #[tokio::test]
    async fn a_proxys_no_is_not_the_servers() {
        for (answer, proxy) in [
            ("HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", true),
            ("HTTP/1.1 401 Unauthorized\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html></html>", true),
            ("HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", false),
        ] {
            let (api, _) = server(answer);
            let url = api.server().url.clone();
            let wrong = |r: test::TestResult| matches!(r, test::TestResult::WrongService(None));
            assert_eq!(wrong(test::classify(&api.get("/movie").await.unwrap_err())), proxy, "{answer}");
            assert_eq!(wrong(test::run(Server { api_key: "example".into(), ..api.server().clone() }, true).await), proxy, "{answer}");
            let s = Server { url, username: "me".into(), password: "x".into(), ..Server::new(ServiceType::Qbittorrent) };
            assert_eq!(wrong(test::classify(&qbit::sign_in(&Api::draft(&s)).await.unwrap_err())), proxy, "{answer}");
            assert_eq!(wrong(test::run(s, true).await), proxy, "{answer}");
        }
    }

    #[tokio::test]
    async fn signing_in_changes_nothing() {
        let (api, _) = server("");
        let s = Server { url: api.server().url.clone(), username: "me".into(), password: "x".into(), ..Server::new(ServiceType::Qbittorrent) };
        let e = qbit::sign_in(&Api::draft(&s)).await.unwrap_err();
        assert!(crate::ui::util::humanize(&e).starts_with("Can't reach"), "{e:?}");
    }
}

#[cfg(test)]
mod login_tests {
    use super::*;
    use crate::data::servers::{Login, TEST_LOGINS};

    /// A server on this computer that says yes, and the requests it got, whole and in lower case.
    fn server() -> (String, Arc<Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (at, seen) = (l.local_addr().unwrap(), Arc::new(Mutex::new(vec![])));
        let log = seen.clone();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let (mut all, mut b) = (String::new(), [0u8; 4096]);
                let _ = c.set_read_timeout(Some(Duration::from_millis(200)));
                while let Ok(n @ 1..) = c.read(&mut b) {
                    all.push_str(&String::from_utf8_lossy(&b[..n]).to_lowercase());
                }
                // qBittorrent: nothing without a session.
                let head = if all.starts_with("get") && !all.contains("cookie: sid=1") && !all.contains("x-api-key") { "403 Forbidden" } else { "200 OK\r\nSet-Cookie: SID=1" };
                log.lock().unwrap().push(all);
                let _ = write!(c, "HTTP/1.1 {head}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]");
            }
        });
        (format!("http://{at}"), seen)
    }

    fn say(id: &str, l: Login) {
        TEST_LOGINS.lock().unwrap().insert(id.into(), l);
    }

    #[tokio::test]
    async fn one_made_without_the_login_never_asks_without_it() {
        let (url, seen) = server();
        let empty = Server { url, ..Server::new(ServiceType::Radarr) };
        let api = Api::new(&empty);
        for (l, why) in [(Login::Unread, "keyring"), (Login::Locked, "locked"), (Login::Lost, "any more")] {
            say(&empty.id, l);
            let e = api.get("/movie").await.unwrap_err();
            assert!(not_asked(&e) && e.to_string().contains(why), "{e}");
            // Only a login that is gone asks for signing in again.
            assert_eq!(test::classify(&e) == test::TestResult::LoginGone, why == "any more");
        }
        assert!(seen.lock().unwrap().is_empty());
        // The key arrives: the same one asks with the login.
        say(&empty.id, Login::Is(Server { api_key: "k1".into(), ..empty.clone() }));
        api.get("/movie").await.unwrap();
        assert!(seen.lock().unwrap().len() == 1 && seen.lock().unwrap()[0].contains("x-api-key: k1"));
        // A server that never had one is asked as it is, and so is a draft whose field was emptied.
        say(&empty.id, Login::None);
        let _ = api.get("/movie").await;
        say(&empty.id, Login::Is(Server { api_key: "k1".into(), ..empty.clone() }));
        let _ = Api::draft(&empty).get("/movie").await;
        assert!(seen.lock().unwrap().len() == 3 && !seen.lock().unwrap()[2].contains("x-api-key"));
        // But not a draft of a login that can't be read.
        say(&empty.id, Login::Unread);
        assert!(not_asked(&Api::draft(&empty).get("/movie").await.unwrap_err()));
        assert_eq!(seen.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn qbittorrent_signs_in_with_the_password_that_came_later() {
        let (url, seen) = server();
        let empty = Server { url, username: "me".into(), ..Server::new(ServiceType::Qbittorrent) };
        let api = Api::new(&empty);
        say(&empty.id, Login::Unread);
        assert!(not_asked(&qbit::categories(&api).await.unwrap_err()));
        assert_eq!(test::run(empty.clone(), false).await, test::TestResult::NotAsked(NoKey.to_string()));
        assert!(seen.lock().unwrap().is_empty());
        say(&empty.id, Login::Is(Server { password: "p1".into(), ..empty.clone() }));
        let _ = qbit::categories(&api).await;
        let _ = qbit::categories(&api).await;
        let seen = seen.lock().unwrap();
        let posts: Vec<_> = seen.iter().filter(|r| r.starts_with("post")).collect();
        // One sign-in, with the password, and its session is kept.
        assert!(posts.len() == 1 && posts[0].contains("username=me&password=p1"), "{posts:?}");
        assert!(seen.last().unwrap().contains("cookie: sid=1"));
    }
}
