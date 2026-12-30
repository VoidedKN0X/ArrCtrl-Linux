// SPDX-License-Identifier: GPL-3.0-only
//! Checks that a server is reachable, is the service it claims to be, and accepts the credentials
//! (ConnectionTest.kt). Also turns any failure into the same plain words everywhere.

use serde_json::Value;

use crate::api::{Api, ApiError, J, RedirectBlocked};
use crate::data::servers::{Server, ServiceType};
use crate::i18n::{f, t};

#[derive(Clone, Debug, PartialEq)]
pub enum TestResult {
    /// Connected and authenticated; the version when the service reports one.
    Ok(Option<String>),
    /// Something answered, but it isn't the expected service.
    WrongService(Option<String>),
    BadKey,
    BadLogin,
    Banned,
    /// The certificate isn't trusted; `changed` when it differs from one the user trusted before.
    Untrusted { changed: bool },
    TlsFailed(String),
    HostNotFound,
    Refused,
    Timeout,
    Unreachable(String),
    HttpError(u16),
    Redirect,
    /// Nothing was sent: the saved login can't be read now. In words.
    NotAsked(String),
    /// Nothing was sent: the saved login can't be read any more. Only signing in again helps.
    LoginGone,
}

impl TestResult {
    pub fn is_ok(&self) -> bool {
        matches!(self, TestResult::Ok(_))
    }
}

/// What a failure means, in the connection test's terms.
pub fn classify(e: &anyhow::Error) -> TestResult {
    if e.downcast_ref::<super::LostLogin>().is_some() {
        return TestResult::LoginGone;
    }
    if super::not_asked(e) {
        return TestResult::NotAsked(e.to_string());
    }
    if let Some(a) = e.downcast_ref::<ApiError>() {
        return if a.status == 401 || a.status == 403 { TestResult::BadKey } else { TestResult::HttpError(a.status) };
    }
    if e.downcast_ref::<super::UnexpectedAnswer>().is_some() {
        return TestResult::WrongService(None);
    }
    let chain: Vec<String> = e.chain().map(|c| c.to_string()).collect();
    let mut src: Option<&(dyn std::error::Error + 'static)> = Some(e.as_ref());
    let mut all = String::new();
    while let Some(s) = src {
        if s.downcast_ref::<RedirectBlocked>().is_some() || s.downcast_ref::<super::sent_on::SentOn>().is_some() {
            return TestResult::Redirect;
        }
        all.push_str(&s.to_string());
        all.push('\n');
        if let Some(io) = s.downcast_ref::<std::io::Error>() {
            match io.kind() {
                std::io::ErrorKind::ConnectionRefused => return TestResult::Refused,
                std::io::ErrorKind::TimedOut => return TestResult::Timeout,
                _ => {}
            }
        }
        if let Some(r) = s.downcast_ref::<reqwest::Error>() {
            if r.is_timeout() {
                return TestResult::Timeout;
            }
        }
        src = s.source();
    }
    let l = format!("{}\n{}", chain.join("\n"), all).to_lowercase();
    if l.contains(&super::tls::PIN_MISMATCH.to_lowercase()) {
        return TestResult::Untrusted { changed: true };
    }
    if l.contains("certificate") || l.contains("unknownissuer") || l.contains("invalid peer certificate") || l.contains("notvalidforname") {
        return TestResult::Untrusted { changed: false };
    }
    if l.contains("dns error") || l.contains("failed to lookup") || l.contains("name or service not known") || l.contains("no address associated") {
        return TestResult::HostNotFound;
    }
    if l.contains("connection refused") {
        return TestResult::Refused;
    }
    if l.contains("timed out") || l.contains("deadline") {
        return TestResult::Timeout;
    }
    if l.contains("tls") || l.contains("handshake") || l.contains("corrupt message") || l.contains("invalidcontenttype") {
        return TestResult::TlsFailed(chain.last().cloned().unwrap_or_default());
    }
    TestResult::Unreachable(chain.last().cloned().unwrap_or_default())
}

/// The plain-words text for a result (the Android strings).
pub fn result_text(r: &TestResult, kind: ServiceType) -> String {
    match r {
        TestResult::Ok(Some(v)) => f("Connected to {a0} {a1}", &[("a0", &kind.label()), ("a1", v)]),
        TestResult::Ok(None) => t("Connected").into(),
        TestResult::WrongService(Some(found)) => f("That's {a0}, not {a1}. Check the address and port.", &[("a0", found), ("a1", &kind.label())]),
        TestResult::WrongService(None) => f("Something answered, but it isn't {a0}. Check the address and port.", &[("a0", &kind.label())]),
        TestResult::BadKey => t("The API key was refused").into(),
        TestResult::BadLogin => t("Wrong username or password").into(),
        TestResult::Banned => t("qBittorrent has blocked this phone after too many failed sign-ins. Wait, or unban it in qBittorrent's settings.").into(),
        TestResult::Untrusted { changed: true } => t("The server's certificate changed since you trusted it").into(),
        TestResult::Untrusted { changed: false } => t("The server's certificate isn't trusted (self-signed or private CA)").into(),
        TestResult::TlsFailed(_) => t("Secure connection failed. If the server only speaks http, use http:// in the address.").into(),
        TestResult::HostNotFound => t("Server not found. Check the address, and that you're on the right network.").into(),
        TestResult::Refused => t("Connection refused. Is the service running on that port?").into(),
        TestResult::Timeout => t("The server didn't answer in time").into(),
        TestResult::Unreachable(_) => t("Can't reach the server").into(),
        TestResult::HttpError(code) => f("The server answered with an error (HTTP {a0})", &[("a0", code)]),
        TestResult::Redirect => t("The server redirected to another address, so nothing was sent there.").into(),
        TestResult::NotAsked(why) => why.clone(),
        TestResult::LoginGone => super::LostLogin(String::new()).to_string(),
    }
}

fn auth_failure(code: u16) -> Option<TestResult> {
    if code == 401 || code == 403 { Some(TestResult::BadKey) } else { None }
}

async fn get(api: &Api, path: &str) -> anyhow::Result<(u16, String)> {
    let by_key = !api.server().uses_login();
    let _ahead = if by_key { api.turn().await? } else { None };
    let r = api.raw(reqwest::Method::GET, path, crate::api::Body::None, false).await?;
    let (code, proxy) = (r.status().as_u16(), super::by_proxy(r.headers()));
    let text = r.text().await.unwrap_or_default();
    if code == 401 && (proxy || text.trim_start().starts_with('<')) {
        return Err(super::UnexpectedAnswer.into());
    }
    if by_key && code == 401 {
        api.told(false);
    }
    Ok((code, text))
}

fn obj(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text).ok().filter(|v| v.is_object())
}

async fn arr(api: &Api, s: &Server) -> anyhow::Result<TestResult> {
    let (code, text) = get(api, "/system/status").await?;
    if let Some(r) = auth_failure(code) {
        return Ok(r);
    }
    if code == 404 {
        return Ok(TestResult::WrongService(None));
    }
    if !(200..300).contains(&code) {
        return Ok(TestResult::HttpError(code));
    }
    let Some(o) = obj(&text) else { return Ok(TestResult::WrongService(None)) };
    Ok(match o.s("appName") {
        Some(app) if app.eq_ignore_ascii_case(s.kind.id()) => TestResult::Ok(o.s("version")),
        Some(app) => TestResult::WrongService(Some(app)),
        None => TestResult::WrongService(None),
    })
}

async fn bazarr(api: &Api) -> anyhow::Result<TestResult> {
    let (code, text) = get(api, "/system/status").await?;
    if let Some(r) = auth_failure(code) {
        return Ok(r);
    }
    if code == 404 {
        return Ok(TestResult::WrongService(None));
    }
    if !(200..300).contains(&code) {
        return Ok(TestResult::HttpError(code));
    }
    let v = obj(&text).and_then(|o| o.o("data").s("bazarr_version"));
    Ok(match v {
        Some(v) => TestResult::Ok(Some(v)),
        None => TestResult::WrongService(None),
    })
}

async fn autobrr(api: &Api) -> anyhow::Result<TestResult> {
    let (code, text) = get(api, "/config").await?;
    if let Some(r) = auth_failure(code) {
        return Ok(r);
    }
    if code == 404 {
        return Ok(TestResult::WrongService(None));
    }
    if !(200..300).contains(&code) {
        return Ok(TestResult::HttpError(code));
    }
    let Some(o) = obj(&text) else { return Ok(TestResult::WrongService(None)) };
    Ok(if o.get("check_for_updates").is_some() || o.get("log_max_backups").is_some() { TestResult::Ok(o.s("version")) } else { TestResult::WrongService(None) })
}

async fn cleanuparr(api: &Api) -> anyhow::Result<TestResult> {
    let (code, text) = get(api, "/v2/stats?hours=1").await?;
    if let Some(r) = auth_failure(code) {
        return Ok(r);
    }
    if code == 404 {
        return Ok(TestResult::WrongService(None));
    }
    if !(200..300).contains(&code) {
        return Ok(TestResult::HttpError(code));
    }
    let Some(o) = obj(&text) else { return Ok(TestResult::WrongService(None)) };
    let keys: Vec<String> = o.as_object().map(|m| m.keys().map(|k| k.to_lowercase()).collect()).unwrap_or_default();
    Ok(if keys.iter().any(|k| k == "events") && keys.iter().any(|k| k == "strikes") { TestResult::Ok(None) } else { TestResult::WrongService(None) })
}

/// qBittorrent: with an API key straight to app/version, otherwise sign in first. Older versions answer
/// a failed sign-in with 200 "Fails.", newer ones with 401; 403 means this address is banned.
async fn qbittorrent(api: &Api, s: &Server) -> anyhow::Result<TestResult> {
    if s.uses_login() {
        let _one = api.alone().await;
        api.known_refused()?;
        let r = api
            .raw(reqwest::Method::POST, "/auth/login", crate::api::Body::Form(vec![("username".into(), s.username.clone()), ("password".into(), s.password.clone())]), false)
            .await?;
        let (code, proxy) = (r.status().as_u16(), super::by_proxy(r.headers()));
        let body = r.text().await.unwrap_or_default().trim().to_string();
        let early = match code {
            401 if proxy || body.starts_with('<') => Some(TestResult::WrongService(None)),
            403 => Some(TestResult::Banned),
            401 => Some(TestResult::BadLogin),
            404 => Some(TestResult::WrongService(None)),
            c if !(200..300).contains(&c) => Some(TestResult::HttpError(c)),
            _ if body.to_lowercase().starts_with("fails") => Some(TestResult::BadLogin),
            _ if body.is_empty() || body.to_lowercase().starts_with("ok") => None,
            _ => Some(TestResult::WrongService(None)),
        };
        if let Some(r) = early {
            if r == TestResult::BadLogin {
                api.told(false);
            }
            return Ok(r);
        }
    }
    let (code, text) = get(api, "/app/version").await?;
    if code == 401 || code == 403 {
        return Ok(if s.uses_login() { TestResult::BadLogin } else { TestResult::BadKey });
    }
    if code == 404 {
        return Ok(TestResult::WrongService(None));
    }
    if !(200..300).contains(&code) {
        return Ok(TestResult::HttpError(code));
    }
    let v = text.trim();
    let looks = {
        let x = v.strip_prefix('v').unwrap_or(v);
        let mut parts = x.split('.');
        parts.next().map(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())).unwrap_or(false) && x.contains('.')
    };
    Ok(if looks { TestResult::Ok(Some(v.trim_start_matches('v').to_string())) } else { TestResult::WrongService(None) })
}

/// Runs the test on Tokio. `draft` for a server that isn't saved yet (a fresh session).
pub async fn run(server: Server, draft: bool) -> TestResult {
    // (With the saved login as it reads now.)
    let api = match if draft { Api::draft(&server) } else { Api::new(&server) }.live() {
        Ok(a) => a,
        Err(e) => return classify(&e),
    };
    if let Err(e) = api.known_refused() {
        return classify(&e);
    }
    let server = api.server().clone();
    let r = match server.kind {
        ServiceType::Radarr | ServiceType::Sonarr | ServiceType::Lidarr | ServiceType::Prowlarr => arr(&api, &server).await,
        ServiceType::Bazarr => bazarr(&api).await,
        ServiceType::Qbittorrent => qbittorrent(&api, &server).await,
        ServiceType::Autobrr => autobrr(&api).await,
        ServiceType::Cleanuparr => cleanuparr(&api).await,
    };
    match r {
        Ok(r) => {
            if r.is_ok() {
                api.told(true);
            }
            r
        }
        Err(e) => classify(&e),
    }
}
