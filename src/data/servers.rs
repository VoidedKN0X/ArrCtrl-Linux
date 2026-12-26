// SPDX-License-Identifier: GPL-3.0-only
//! Saved servers (Server.kt, ServiceType.kt, ServerStore.kt). The list is a JSON file in
//! ~/.config/arrctrl; API keys and passwords in it are AES-GCM encrypted with the credentials key
//! from the keyring, and with the app lock on (and notifications off) also sealed with the lock's
//! vault key first. While locked, sealed secrets read as empty.

use std::cell::RefCell;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::data::{keys, lock, prefs};
use crate::i18n::t;

/// How a service authenticates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthKind {
    /// One header with the API key on every request.
    ApiKey,
    /// qBittorrent: an API key (5.2+, "Authorization: Bearer"), or a cookie session from username and password.
    Qbittorrent,
}

/// The eight services ArrCtrl talks to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ServiceType {
    Radarr,
    Sonarr,
    Lidarr,
    Qbittorrent,
    Prowlarr,
    Bazarr,
    Autobrr,
    Cleanuparr,
}

impl ServiceType {
    pub const ALL: [ServiceType; 8] = [
        ServiceType::Radarr,
        ServiceType::Sonarr,
        ServiceType::Lidarr,
        ServiceType::Qbittorrent,
        ServiceType::Prowlarr,
        ServiceType::Bazarr,
        ServiceType::Autobrr,
        ServiceType::Cleanuparr,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Radarr => "radarr",
            Self::Sonarr => "sonarr",
            Self::Lidarr => "lidarr",
            Self::Qbittorrent => "qbittorrent",
            Self::Prowlarr => "prowlarr",
            Self::Bazarr => "bazarr",
            Self::Autobrr => "autobrr",
            Self::Cleanuparr => "cleanuparr",
        }
    }

    pub fn of(id: &str) -> Option<Self> {
        let v = id.trim().to_lowercase();
        Self::ALL.into_iter().find(|t| t.id() == v)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Radarr => "Radarr",
            Self::Sonarr => "Sonarr",
            Self::Lidarr => "Lidarr",
            Self::Qbittorrent => "qBittorrent",
            Self::Prowlarr => "Prowlarr",
            Self::Bazarr => "Bazarr",
            Self::Autobrr => "autobrr",
            Self::Cleanuparr => "Cleanuparr",
        }
    }

    /// What it's for, in the phone's language.
    pub fn role(self) -> &'static str {
        match self {
            Self::Radarr => t("Movies"),
            Self::Sonarr => t("Series"),
            Self::Lidarr => t("Music"),
            Self::Qbittorrent => t("Downloads"),
            Self::Prowlarr => t("Indexers"),
            Self::Bazarr => t("Subtitles"),
            Self::Autobrr => t("IRC and RSS release grabbing"),
            Self::Cleanuparr => t("Stalled and bad download cleanup"),
        }
    }

    pub fn key_help(self) -> &'static str {
        match self {
            Self::Radarr | Self::Sonarr | Self::Lidarr | Self::Prowlarr | Self::Bazarr => t("In the web UI: Settings → General → Security → API Key"),
            Self::Autobrr => t("In the web UI: Settings → API Keys → add a key"),
            Self::Cleanuparr => t("In the web UI: Settings → Account → API key"),
            Self::Qbittorrent => t("Only in qBittorrent 5.2 or newer. Create one in the Web UI options."),
        }
    }

    /// Appended to the server address (which may carry a reverse-proxy path).
    pub fn api_base(self) -> &'static str {
        match self {
            Self::Radarr | Self::Sonarr => "/api/v3",
            Self::Lidarr | Self::Prowlarr => "/api/v1",
            Self::Qbittorrent => "/api/v2",
            Self::Bazarr | Self::Autobrr | Self::Cleanuparr => "/api",
        }
    }

    pub fn auth_header(self) -> &'static str {
        match self {
            Self::Bazarr => "X-API-KEY",
            Self::Autobrr => "X-API-Token",
            Self::Qbittorrent => "Authorization",
            _ => "X-Api-Key",
        }
    }

    pub fn auth(self) -> AuthKind {
        if self == Self::Qbittorrent { AuthKind::Qbittorrent } else { AuthKind::ApiKey }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Radarr => 7878,
            Self::Sonarr => 8989,
            Self::Lidarr => 8686,
            Self::Qbittorrent => 8080,
            Self::Prowlarr => 9696,
            Self::Bazarr => 6767,
            Self::Autobrr => 7474,
            Self::Cleanuparr => 11011,
        }
    }

    /// An icon from the phone's Adwaita theme.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Radarr => "video-x-generic-symbolic",
            Self::Sonarr => "tv-symbolic",
            Self::Lidarr => "folder-music-symbolic",
            Self::Qbittorrent => "folder-download-symbolic",
            Self::Prowlarr => "system-search-symbolic",
            Self::Bazarr => "media-view-subtitles-symbolic",
            Self::Autobrr => "network-transmit-receive-symbolic",
            Self::Cleanuparr => "edit-clear-all-symbolic",
        }
    }

    /// Radarr, Sonarr and Lidarr: a download queue, history and calendar (the shared *arr API).
    pub fn is_media_arr(self) -> bool {
        matches!(self, Self::Radarr | Self::Sonarr | Self::Lidarr)
    }

    /// The header value carrying `key`: qBittorrent wants "Bearer <key>", the others the bare key.
    pub fn auth_value(self, key: &str) -> String {
        if self.auth() == AuthKind::Qbittorrent { format!("Bearer {key}") } else { key.to_string() }
    }
}

/// One configured service instance. Secrets are held in memory in plain text and only stored encrypted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub id: String,
    pub kind: ServiceType,
    pub name: String,
    /// Normalised base address, no trailing slash.
    pub url: String,
    pub api_key: String,
    /// qBittorrent only, when not using an API key.
    pub username: String,
    pub password: String,
    /// SHA-256 (hex, lower case) of a self-signed certificate the user trusted; "" when none.
    pub cert_sha256: String,
}

impl Server {
    pub fn new(kind: ServiceType) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            kind,
            name: String::new(),
            url: String::new(),
            api_key: String::new(),
            username: String::new(),
            password: String::new(),
            cert_sha256: String::new(),
        }
    }
    pub fn is_encrypted(&self) -> bool {
        self.url.to_lowercase().starts_with("https://")
    }
    /// No key and no password: there is none, or it couldn't be read.
    pub fn no_login(&self) -> bool {
        self.api_key.is_empty() && self.password.is_empty()
    }
    /// qBittorrent signs in with username and password unless an API key is set.
    pub fn uses_login(&self) -> bool {
        self.kind.auth() == AuthKind::Qbittorrent && self.api_key.trim().is_empty()
    }
    /// Absolute API URL for `path` (e.g. "/system/status").
    pub fn api(&self, path: &str) -> String {
        format!("{}{}{}", self.url, self.kind.api_base(), path)
    }
    /// True when this and `other` point at the same service, so an import updates instead of duplicating.
    pub fn same_endpoint(&self, other: &Server) -> bool {
        self.kind == other.kind && self.url.eq_ignore_ascii_case(&other.url)
    }
    /// "Radarr" or the name the user gave it.
    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() { self.kind.label().to_string() } else { self.name.clone() }
    }
    pub fn parsed_url(&self) -> Option<url::Url> {
        url::Url::parse(&self.url).ok()
    }
}

pub mod urls {
    /// True for a host that can only be on the user's own network or tailnet (Server.kt Urls.isLocalHost).
    pub fn is_local_host(raw: &str) -> bool {
        let h = raw.trim().trim_matches(|c| c == '[' || c == ']').to_lowercase();
        if h.is_empty() {
            return false;
        }
        let parts: Vec<&str> = h.split('.').collect();
        if parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit())) {
            let b: Vec<u32> = parts.iter().map(|p| p.parse().unwrap_or(999)).collect();
            if b.iter().any(|x| *x > 255) {
                return false;
            }
            return b[0] == 127
                || b[0] == 10
                || (b[0] == 172 && (16..=31).contains(&b[1]))
                || (b[0] == 192 && b[1] == 168)
                || (b[0] == 169 && b[1] == 254)
                || (b[0] == 100 && (64..=127).contains(&b[1]));
        }
        if h.contains(':') {
            if h == "::1" {
                return true;
            }
            let first = h.split(':').next().unwrap_or("");
            if first.is_empty() {
                return false;
            }
            let Ok(word) = u32::from_str_radix(&format!("{first:0>4}")[..4], 16) else { return false };
            return (word & 0xFE00) == 0xFC00 || (word & 0xFFC0) == 0xFE80;
        }
        h == "localhost"
            || !h.contains('.')
            || [".local", ".lan", ".home", ".internal", ".home.arpa", ".ts.net"].iter().any(|s| h.ends_with(s))
    }

    /// Cleans up a typed address: trims it, drops a trailing slash, adds http:// for local and tailnet
    /// addresses and https:// for anything else. None when it still isn't a valid http(s) address.
    pub fn normalise(raw: &str) -> Option<String> {
        let mut s = raw.trim().to_string();
        if s.is_empty() {
            return None;
        }
        if !s.contains("://") {
            let hostport = s.split('/').next().unwrap_or("").split('?').next().unwrap_or("");
            let host = if hostport.starts_with('[') {
                format!("{}]", hostport.split(']').next().unwrap_or(""))
            } else {
                match hostport.rfind(':') {
                    Some(i) => hostport[..i].to_string(),
                    None => hostport.to_string(),
                }
            };
            s = format!("{}{}", if is_local_host(&host) { "http://" } else { "https://" }, s);
        }
        let u = url::Url::parse(&s).ok()?;
        if u.scheme() != "http" && u.scheme() != "https" {
            return None;
        }
        let host = u.host_str()?;
        if host.is_empty() {
            return None;
        }
        let host = if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
        let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
        let path = u.path().trim_end_matches('/');
        Some(format!("{}://{}{}{}", u.scheme(), host, port, path))
    }

    /// The host part of a normalised address.
    pub fn host(url: &str) -> String {
        url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_matches(|c| c == '[' || c == ']').to_string())).unwrap_or_default()
    }
}

// ---------------------------------------------------------------- storage

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
struct Stored {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    name: String,
    url: String,
    #[serde(rename = "apiKeyEnc")]
    api_key_enc: String,
    username: String,
    #[serde(rename = "passwordEnc")]
    password_enc: String,
    #[serde(rename = "certSha256")]
    cert_sha256: String,
}

pub fn path() -> std::path::PathBuf {
    prefs::dir().join("servers.json")
}

fn read_raw() -> Vec<Stored> {
    let mut list: Vec<Stored> = crate::intact::load(&path());
    // (Of a damaged row there may be too little left to be a server.)
    list.retain(|s| !s.id.is_empty() && !s.url.is_empty());
    list
}

/// Empty while the secret is sealed and the app is locked.
fn open_secret(enc: &str) -> String {
    let plain = keys::decrypt_secret(enc);
    if lock::is_sealed(&plain) { lock::open(&plain).unwrap_or_default() } else { plain }
}

fn decode(list: &[Stored]) -> Vec<Server> {
    list.iter()
        .filter_map(|s| {
            Some(Server {
                id: s.id.clone(),
                kind: ServiceType::of(&s.kind)?,
                name: s.name.clone(),
                url: s.url.clone(),
                api_key: open_secret(&s.api_key_enc),
                username: s.username.clone(),
                password: open_secret(&s.password_enc),
                cert_sha256: s.cert_sha256.clone(),
            })
        })
        .collect()
}

/// A saved login is there, but the keyring didn't give the key to read it. (After an attempt to read it.)
pub fn unread(id: &str) -> bool {
    keys::credentials_missing() && has_login(id)
}

/// A server's saved login, as it reads now.
#[derive(Clone)]
pub enum Login {
    /// None is saved.
    None,
    /// The keyring hasn't given the key to read it (yet).
    Unread,
    /// Sealed, and the app is locked.
    Locked,
    /// It can't be read any more: its key is gone from the keyring, or it was sealed with a lost lock.
    Lost,
    /// The server with it.
    Is(Server),
}

/// Reads the login of the saved server `id` again (any thread; never waits for a keyring that didn't answer).
pub fn login_of(id: &str) -> Login {
    #[cfg(test)]
    if let Some(l) = TEST_LOGINS.lock().unwrap().get(id) {
        return l.clone();
    }
    if !has_login(id) {
        return Login::None;
    }
    if keys::credentials_missing() {
        return Login::Unread;
    }
    match current().into_iter().find(|s| s.id == id) {
        Some(s) if !s.no_login() => Login::Is(s),
        _ if lock::enabled() && !lock::is_open() => Login::Locked,
        _ => Login::Lost,
    }
}

/// What [login_of] says in a test.
#[cfg(test)]
pub static TEST_LOGINS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Login>>> = std::sync::LazyLock::new(Default::default);

fn has_login(id: &str) -> bool {
    read_raw().iter().any(|s| s.id == id && !(s.api_key_enc.is_empty() && s.password_enc.is_empty()))
}

fn has_sealed(list: &[Stored]) -> bool {
    list.iter().any(|s| [&s.api_key_enc, &s.password_enc].iter().any(|e| lock::is_sealed(&keys::decrypt_secret(e))))
}

/// Whether secrets are sealed with the app lock when saved: lock on, notifications off.
pub fn seal_policy() -> bool {
    let p = prefs::load();
    lock::enabled() && !p.notify_enabled && !p.push_enabled
}

fn seal_if(plain: &str, on: bool) -> String {
    if on && !plain.is_empty() { lock::seal(plain).unwrap_or_else(|| plain.to_string()) } else { plain.to_string() }
}

fn encode(list: &[Server], seal: bool) -> anyhow::Result<Vec<Stored>> {
    list.iter()
        .map(|s| {
            Ok(Stored {
                id: s.id.clone(),
                kind: s.kind.id().into(),
                name: s.name.clone(),
                url: s.url.clone(),
                api_key_enc: keys::encrypt_secret(&seal_if(&s.api_key, seal))?,
                username: s.username.clone(),
                password_enc: keys::encrypt_secret(&seal_if(&s.password, seal))?,
                cert_sha256: s.cert_sha256.clone(),
            })
        })
        .collect()
}

/// What couldn't be read in [raw] stays as it was in [stored]: a key or password that [open] can't open and
/// wasn't given again, and a server of a kind this version doesn't know.
fn keep_unreadable(raw: &[Stored], mut stored: Vec<Stored>, open: impl Fn(&str) -> String) -> Vec<Stored> {
    for old in raw {
        let unread = |old: &str, new: &str| new.is_empty() && !old.is_empty() && open(old).is_empty();
        match stored.iter_mut().find(|s| s.id == old.id) {
            Some(s) => {
                if unread(&old.api_key_enc, &s.api_key_enc) {
                    s.api_key_enc = old.api_key_enc.clone();
                }
                if unread(&old.password_enc, &s.password_enc) {
                    s.password_enc = old.password_enc.clone();
                }
            }
            None if ServiceType::of(&old.kind).is_none() && !old.kind.is_empty() => stored.push(old.clone()),
            None => {}
        }
    }
    stored
}

thread_local! {
    static LIST: RefCell<Option<Vec<Server>>> = const { RefCell::new(None) };
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
}

/// Saving was refused because the secrets are sealed and ArrCtrl is locked.
#[derive(Debug)]
pub struct Locked;
impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(t("ArrCtrl is locked. Unlock it and try again."))
    }
}
impl std::error::Error for Locked {}

/// Reads the stored list directly (any thread; for background work).
pub fn current() -> Vec<Server> {
    decode(&read_raw())
}

/// Every saved server, in the order they were added (main thread, cached).
pub fn all() -> Vec<Server> {
    if let Some(l) = LIST.try_with(|l| l.borrow().clone()).ok().flatten() {
        return l;
    }
    let l = current();
    let _ = LIST.try_with(|c| c.replace(Some(l.clone())));
    l
}

/// The key (or for a sign-in with a name the password) of `id` as it stands encrypted in the file; None when there is none.
pub fn stored_login(id: &str, password: bool) -> Option<String> {
    let s = read_raw().into_iter().find(|s| s.id == id)?;
    Some(if password { s.password_enc } else { s.api_key_enc }).filter(|e| !e.is_empty())
}

pub fn by_id(id: &str) -> Option<Server> {
    all().into_iter().find(|s| s.id == id)
}

pub fn of_type(kind: ServiceType) -> Vec<Server> {
    all().into_iter().filter(|s| s.kind == kind).collect()
}

/// Whether a saved login can still only be read with the lock's key.
pub fn needs_lock() -> bool {
    read_raw().iter().any(|s| [&s.api_key_enc, &s.password_enc].iter().any(|e| lock::needs_key(&keys::decrypt_secret(e))))
}

/// Whether any saved secret is sealed with the app lock (so it can't be read while locked).
pub fn any_sealed() -> bool {
    has_sealed(&read_raw())
}

/// Decodes the servers again (after unlocking or locking) and tells every screen.
pub fn reload() {
    let l = current();
    let _ = LIST.try_with(|c| c.replace(Some(l)));
    notify();
}

fn notify() {
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in list {
        f();
    }
}

/// Calls `f` whenever the server list changes, while `owner` is alive.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, Rc::new(f)))));
}

fn edit(transform: impl FnOnce(Vec<Server>) -> Vec<Server>) -> anyhow::Result<()> {
    edit_as(transform, seal_policy())
}

fn edit_as(transform: impl FnOnce(Vec<Server>) -> Vec<Server>, seal: bool) -> anyhow::Result<()> {
    let raw = read_raw();
    // What the keyring can't open now reads as empty: never written back like that, nor taken for unsealed.
    if keys::find(keys::CREDENTIALS, false).is_err() {
        anyhow::bail!("{}", t("Couldn't open the keyring to keep your API keys safe."));
    }
    // (What a lost lock had sealed can't be opened any more: it stays as it is, and new logins can be saved.)
    if lock::enabled() && !lock::is_open() && has_sealed(&raw) {
        return Err(Locked.into());
    }
    let next = transform(decode(&raw));
    let stored = keep_unreadable(&raw, encode(&next, seal)?, open_secret);
    crate::intact::write(&path(), &serde_json::to_vec_pretty(&stored)?)?;
    crate::api::forget_clients();
    reload();
    Ok(())
}

/// Adds `server`, or replaces the one with the same id.
pub fn save(server: Server) -> anyhow::Result<()> {
    crate::refused::forget(&server.id);
    edit(|mut list| {
        match list.iter().position(|s| s.id == server.id) {
            Some(i) => list[i] = server,
            None => list.push(server),
        }
        list
    })
}

pub fn remove(id: &str) -> anyhow::Result<()> {
    let id = id.to_string();
    // (The last one takes what was kept of a damaged list along.)
    if !read_raw().iter().any(|s| s.id != id) && !super::kept_copies::delete(&path()) {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
    }
    edit(|list| list.into_iter().filter(|s| s.id != id).collect())?;
    crate::refused::forget(&id);
    crate::data::recent_paths::prune_one(&id);
    Ok(())
}

/// Adds imported servers; one with the same service and address updates the saved one (keeping its
/// trusted certificate unless the import names another).
pub fn import(incoming: Vec<Server>) -> anyhow::Result<()> {
    edit(|mut list| {
        for s in incoming {
            match list.iter().position(|o| o.same_endpoint(&s)) {
                Some(i) => {
                    let cert = if s.cert_sha256.is_empty() { list[i].cert_sha256.clone() } else { s.cert_sha256.clone() };
                    let id = list[i].id.clone();
                    list[i] = Server { id, cert_sha256: cert, ..s };
                }
                None => list.push(s),
            }
        }
        list
    })
}

/// Seals or unseals every saved secret to match [seal_policy]. Only while unlocked.
pub fn apply_sealing() -> anyhow::Result<()> {
    edit(|l| l)
}

/// Like [apply_sealing], but never sealing (turning the lock off).
pub fn unseal_all() -> anyhow::Result<()> {
    edit_as(|l| l, false)
}

#[cfg(test)]
mod tests {
    use super::{keep_unreadable, Stored};

    #[test]
    fn saving_keeps_what_cannot_be_read() {
        let row = |id: &str, kind: &str, key: &str| Stored { id: id.into(), kind: kind.into(), api_key_enc: key.into(), ..Default::default() };
        let raw = [row("a", "radarr", "broken"), row("b", "sonarr", "good"), row("c", "newkind", ""), row("d", "lidarr", "good")];
        let open = |e: &str| if e == "good" { "key".to_string() } else { String::new() };
        // "a" still can't be read, the key of "b" was taken out, "d" was removed.
        let now = keep_unreadable(&raw, vec![row("a", "radarr", ""), row("b", "sonarr", "")], open);
        let now: Vec<_> = now.iter().map(|s| (s.id.as_str(), s.api_key_enc.as_str())).collect();
        assert_eq!(now, [("a", "broken"), ("b", ""), ("c", "")]);
        // A new key takes the place of one that can't be read.
        assert_eq!(keep_unreadable(&raw[..1], vec![row("a", "radarr", "new")], open)[0].api_key_enc, "new");
    }

    use super::urls::{is_local_host, normalise};

    #[test]
    fn plain_http_only_at_home() {
        for h in ["localhost", "nas", "nas.lan", "192.168.0.10", "10.1.2.3", "172.31.0.1", "100.64.0.1", "[fd12::1]", "::1", "box.example.ts.net"] {
            assert!(is_local_host(h), "{h}");
        }
        for h in ["", "example.org", "172.32.0.1", "100.128.0.1", "192.169.0.1", "300.1.1.1", "2001:db8::1", "lan.example.org", "10.example.org"] {
            assert!(!is_local_host(h), "{h}");
        }
    }

    #[test]
    fn typed_addresses() {
        assert_eq!(normalise(" nas.lan:8989/ ").as_deref(), Some("http://nas.lan:8989"));
        assert_eq!(normalise("arr.example.org/sonarr/").as_deref(), Some("https://arr.example.org/sonarr"));
        assert_eq!(normalise("http://arr.example.org").as_deref(), Some("http://arr.example.org"));
        assert_eq!(normalise("[fd12::1]:7878").as_deref(), Some("http://[fd12::1]:7878"));
        for bad in ["", "ftp://a.lan", "http://", "file:///etc/passwd"] {
            assert_eq!(normalise(bad), None, "{bad}");
        }
    }
}
