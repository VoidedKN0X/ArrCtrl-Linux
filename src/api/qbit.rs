// SPDX-License-Identifier: GPL-3.0-only
//! qBittorrent WebUI API (QbitApi.kt). Signs in again by itself when the session expires (403), and
//! works with both 4.x (pause/resume) and 5.x (stop/start).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

use anyhow::Result;
use serde_json::{Map, Value, json};

use crate::api::{Api, ApiError, J};
use crate::data::servers::Server;

/// Share limit values qBittorrent understands: use the global limit, or no limit.
pub const LIMIT_GLOBAL: i64 = -2;
pub const LIMIT_NONE: i64 = -1;

#[derive(Clone, Debug)]
pub struct Torrent {
    pub server: Server,
    pub hash: String,
    pub name: String,
    pub state: String,
    pub progress: f64,
    pub dl_speed: i64,
    pub up_speed: i64,
    pub ratio: f64,
    pub seeds: i64,
    pub seeds_total: i64,
    pub peers: i64,
    pub peers_total: i64,
    pub category: String,
    pub tags: Vec<String>,
    pub size: i64,
    pub eta: Option<i64>,
    /// Queue position; 0 or less when queueing is off or the torrent isn't queued.
    pub priority: i64,
    pub dl_limit: i64,
    pub up_limit: i64,
    pub added_on: i64,
    pub force_start: bool,
    pub save_path: Option<String>,
    /// Share limits: -2 = use the global limit, -1 = unlimited. Ratio as a number, times in minutes.
    pub ratio_limit: f64,
    pub seeding_time_limit: i64,
    pub inactive_seeding_time_limit: i64,
}

impl Torrent {
    pub fn key(&self) -> String {
        format!("{}:{}", self.server.id, self.hash)
    }
    pub fn kind(&self) -> TorrentKind {
        TorrentKind::of(&self.state)
    }
}

/// qBittorrent states grouped the way people think about them. 4.x says "paused", 5.x says "stopped".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TorrentKind {
    Downloading,
    Seeding,
    Stopped,
    Queued,
    Checking,
    Stalled,
    Error,
    Other,
}

impl TorrentKind {
    pub fn of(state: &str) -> Self {
        match state {
            "downloading" | "forcedDL" | "metaDL" | "forcedMetaDL" => Self::Downloading,
            "uploading" | "forcedUP" => Self::Seeding,
            "pausedDL" | "pausedUP" | "stoppedDL" | "stoppedUP" => Self::Stopped,
            "queuedDL" | "queuedUP" => Self::Queued,
            "checkingDL" | "checkingUP" | "checkingResumeData" | "moving" | "allocating" => Self::Checking,
            "stalledDL" | "stalledUP" => Self::Stalled,
            "error" | "missingFiles" => Self::Error,
            _ => Self::Other,
        }
    }
    pub fn is_stopped(self) -> bool {
        self == Self::Stopped
    }
}

/// Global speed limits in bytes per second; 0 = unlimited.
#[derive(Clone, Debug, Default)]
pub struct SpeedLimits {
    pub download: i64,
    pub upload: i64,
    pub alt_download: i64,
    pub alt_upload: i64,
    #[allow(dead_code)]
    pub default_save_path: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Transfer {
    pub dl_speed: i64,
    pub up_speed: i64,
    pub alt_speed: bool,
    pub free_space: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct TorrentFile {
    pub index: i64,
    pub name: String,
    pub size: i64,
    pub progress: f64,
    pub priority: i64,
}

#[derive(Clone, Debug)]
pub struct Tracker {
    pub url: String,
    pub status: i64,
    pub message: Option<String>,
    /// None: the tracker hasn't said.
    pub peers: Option<i64>,
    pub seeds: Option<i64>,
    pub leeches: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct Peer {
    pub address: String,
    pub client: Option<String>,
    pub country: Option<String>,
    pub progress: f64,
    pub dl_speed: i64,
    pub up_speed: i64,
    #[allow(dead_code)]
    pub flags: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct TorrentProperties {
    pub save_path: Option<String>,
    #[allow(dead_code)]
    pub total_size: Option<i64>,
    pub downloaded: Option<i64>,
    pub uploaded: Option<i64>,
    pub time_elapsed: Option<i64>,
    pub seeding_time: Option<i64>,
    pub added_on: Option<i64>,
    pub completion_on: Option<i64>,
    pub comment: Option<String>,
    pub pieces_have: Option<i64>,
    pub pieces_num: Option<i64>,
    pub piece_size: Option<i64>,
    pub share_ratio: Option<f64>,
}

/// Incremental /sync/maindata state for one server.
#[derive(Clone, Debug, Default)]
pub struct SyncState {
    pub rid: i64,
    pub torrents: HashMap<String, Map<String, Value>>,
    pub server_state: Map<String, Value>,
    pub categories: BTreeSet<String>,
    pub tags: BTreeSet<String>,
}

/// Servers known to need pause/resume instead of stop/start, remembered for the session.
static LEGACY: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn is_status(e: &anyhow::Error, code: u16) -> bool {
    e.downcast_ref::<ApiError>().is_some_and(|a| a.status == code)
}

/// HTTP 409: queueing is off, it couldn't create a folder, or it added nothing (by what was asked).
pub fn is_conflict(e: &anyhow::Error) -> bool {
    is_status(e, 409)
}

async fn login(api: &Api) -> Result<()> {
    let api = &api.live()?;
    let s = api.server();
    if !s.uses_login() {
        return Ok(());
    }
    // (Several calls that found no session: one signs in.)
    let before = api.taken_at();
    let _ahead = api.alone().await;
    api.known_refused()?;
    if api.taken_at() != before {
        return Ok(());
    }
    api.forget_session();
    // (Signing in changes nothing on the server: without an answer it is simply not reached.)
    let body = api.post_form("/auth/login", &[("username", &s.username), ("password", &s.password)]).await.map_err(crate::api::only_asked);
    // (The 401 of a proxy is no status here: see checked().)
    if matches!(&body, Err(e) if is_status(e, 401)) {
        api.told(false);
    }
    let body = body?;
    if body.trim().to_lowercase().starts_with("fails") {
        api.told(false);
        return Err(ApiError { status: 401, message: "Login failed".into(), body }.into());
    }
    api.told(true);
    Ok(())
}

#[cfg(test)]
pub async fn sign_in(api: &Api) -> Result<()> {
    login(api).await
}

/// Runs the call; on 403 (session expired or never started) signs in once and tries again.
macro_rules! authed {
    ($api:expr, $e:expr) => {{
        match $e {
            Err(err) if is_status(&err, 403) && $api.server().uses_login() => {
                login($api).await?;
                $e
            }
            r => r,
        }
    }};
}

async fn get(api: &Api, path: &str) -> Result<Value> {
    authed!(api, api.get(path).await)
}

async fn post(api: &Api, path: &str, fields: &[(&str, &str)]) -> Result<()> {
    authed!(api, api.post_form(path, fields).await).map(|_| ())
}

fn hashes(h: &[String]) -> String {
    h.join("|")
}

// ---------------------------------------------------------------- sync

/// Fetches what changed since the last call and folds it into `state`.
pub async fn sync(api: &Api, state: &mut SyncState) -> Result<()> {
    let o = get(api, &format!("/sync/maindata?rid={}", state.rid)).await?;
    if !o.is_object() {
        return Ok(());
    }
    if o.b("full_update") == Some(true) {
        state.torrents.clear();
        state.server_state.clear();
        state.categories.clear();
        state.tags.clear();
    }
    if let Some(Value::Object(t)) = o.get("torrents") {
        for (hash, patch) in t {
            if let Value::Object(p) = patch {
                state.torrents.entry(hash.clone()).or_default().extend(p.clone());
            }
        }
    }
    for h in o.strs("torrents_removed") {
        state.torrents.remove(&h);
    }
    if let Some(Value::Object(s)) = o.get("server_state") {
        state.server_state.extend(s.clone());
    }
    if let Some(Value::Object(c)) = o.get("categories") {
        state.categories.extend(c.keys().cloned());
    }
    for c in o.strs("categories_removed") {
        state.categories.remove(&c);
    }
    state.tags.extend(o.strs("tags"));
    for t in o.strs("tags_removed") {
        state.tags.remove(&t);
    }
    state.rid = o.i("rid").unwrap_or(state.rid);
    Ok(())
}

fn to_torrent(server: &Server, hash: &str, o: &Value) -> Torrent {
    Torrent {
        server: server.clone(),
        hash: hash.to_string(),
        name: o.s("name").unwrap_or_else(|| hash.to_string()),
        state: o.s("state").unwrap_or_default(),
        progress: o.f("progress").unwrap_or(0.0),
        dl_speed: o.i("dlspeed").unwrap_or(0),
        up_speed: o.i("upspeed").unwrap_or(0),
        ratio: o.f("ratio").unwrap_or(0.0),
        seeds: o.i("num_seeds").unwrap_or(0),
        seeds_total: o.i("num_complete").unwrap_or(0),
        peers: o.i("num_leechs").unwrap_or(0),
        peers_total: o.i("num_incomplete").unwrap_or(0),
        category: o.s("category").unwrap_or_default(),
        tags: o.s("tags").unwrap_or_default().split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect(),
        size: o.i("size").or_else(|| o.i("total_size")).unwrap_or(0),
        eta: o.i("eta"),
        priority: o.i("priority").unwrap_or(0),
        dl_limit: o.i("dl_limit").unwrap_or(0),
        up_limit: o.i("up_limit").unwrap_or(0),
        added_on: o.i("added_on").unwrap_or(0),
        force_start: o.b("force_start").unwrap_or(false),
        save_path: o.s("save_path"),
        ratio_limit: o.f("ratio_limit").unwrap_or(LIMIT_GLOBAL as f64),
        seeding_time_limit: o.i("seeding_time_limit").unwrap_or(LIMIT_GLOBAL),
        inactive_seeding_time_limit: o.i("inactive_seeding_time_limit").unwrap_or(LIMIT_GLOBAL),
    }
}

pub fn torrents(server: &Server, state: &SyncState) -> Vec<Torrent> {
    state.torrents.iter().map(|(h, f)| to_torrent(server, h, &Value::Object(f.clone()))).collect()
}

/// qBittorrent writes -1 for what it doesn't know (yet).
fn known(n: Option<i64>) -> Option<i64> {
    n.filter(|n| *n >= 0)
}

pub fn transfer(state: &SyncState) -> Transfer {
    let o = Value::Object(state.server_state.clone());
    Transfer { dl_speed: o.i("dl_info_speed").unwrap_or(0), up_speed: o.i("up_info_speed").unwrap_or(0), alt_speed: o.b("use_alt_speed_limits").unwrap_or(false), free_space: known(o.i("free_space_on_disk")) }
}

/// One torrent, fresh from the server; None when it's gone.
pub async fn info(api: &Api, hash: &str) -> Result<Option<Torrent>> {
    let v = get(api, &format!("/torrents/info?hashes={hash}")).await?;
    Ok(v.items().first().map(|o| to_torrent(api.server(), &o.s("hash").unwrap_or_else(|| hash.to_string()), o)))
}

// ---------------------------------------------------------------- actions

async fn start_stop(api: &Api, h: &[String], start: bool) -> Result<()> {
    let hs = hashes(h);
    let (modern, legacy) = if start { ("/torrents/start", "/torrents/resume") } else { ("/torrents/stop", "/torrents/pause") };
    let id = api.server().id.clone();
    let known = LEGACY.lock().ok().and_then(|l| l.as_ref().map(|s| s.contains(&id))).unwrap_or(false);
    if known {
        return post(api, legacy, &[("hashes", &hs)]).await;
    }
    match post(api, modern, &[("hashes", &hs)]).await {
        Err(e) if is_status(&e, 404) => {
            post(api, legacy, &[("hashes", &hs)]).await?;
            if let Ok(mut l) = LEGACY.lock() {
                l.get_or_insert_with(HashSet::new).insert(id);
            }
            Ok(())
        }
        r => r,
    }
}

/// Stop (5.x) or pause (4.x); remembers which one this server understands.
pub async fn stop(api: &Api, h: &[String]) -> Result<()> {
    start_stop(api, h, false).await
}

pub async fn start(api: &Api, h: &[String]) -> Result<()> {
    start_stop(api, h, true).await
}

pub async fn force_start(api: &Api, h: &[String], value: bool) -> Result<()> {
    post(api, "/torrents/setForceStart", &[("hashes", &hashes(h)), ("value", &value.to_string())]).await
}

pub async fn recheck(api: &Api, h: &[String]) -> Result<()> {
    post(api, "/torrents/recheck", &[("hashes", &hashes(h))]).await
}

#[allow(dead_code)]
pub async fn reannounce(api: &Api, h: &[String]) -> Result<()> {
    post(api, "/torrents/reannounce", &[("hashes", &hashes(h))]).await
}

pub async fn delete(api: &Api, h: &[String], delete_files: bool) -> Result<()> {
    post(api, "/torrents/delete", &[("hashes", &hashes(h)), ("deleteFiles", &delete_files.to_string())]).await
}

pub async fn set_category(api: &Api, h: &[String], category: &str) -> Result<()> {
    post(api, "/torrents/setCategory", &[("hashes", &hashes(h)), ("category", category)]).await
}

pub async fn add_tags(api: &Api, h: &[String], tags: &[String]) -> Result<()> {
    post(api, "/torrents/addTags", &[("hashes", &hashes(h)), ("tags", &tags.join(","))]).await
}

pub async fn remove_tags(api: &Api, h: &[String], tags: &[String]) -> Result<()> {
    post(api, "/torrents/removeTags", &[("hashes", &hashes(h)), ("tags", &tags.join(","))]).await
}

/// Queue position moves. qBittorrent answers 409 when queueing is turned off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Top,
    Up,
    Down,
    Bottom,
}

pub async fn move_queue(api: &Api, h: &[String], m: Move) -> Result<()> {
    let path = match m {
        Move::Top => "/torrents/topPrio",
        Move::Up => "/torrents/increasePrio",
        Move::Down => "/torrents/decreasePrio",
        Move::Bottom => "/torrents/bottomPrio",
    };
    post(api, path, &[("hashes", &hashes(h))]).await
}

/// Bytes per second; 0 = unlimited.
pub async fn set_download_limit(api: &Api, h: &[String], limit: i64) -> Result<()> {
    post(api, "/torrents/setDownloadLimit", &[("hashes", &hashes(h)), ("limit", &limit.max(0).to_string())]).await
}

pub async fn set_upload_limit(api: &Api, h: &[String], limit: i64) -> Result<()> {
    post(api, "/torrents/setUploadLimit", &[("hashes", &hashes(h)), ("limit", &limit.max(0).to_string())]).await
}

pub async fn toggle_alt_speed(api: &Api) -> Result<()> {
    post(api, "/transfer/toggleSpeedLimitsMode", &[]).await
}

/// Moves the files to `location`; qBittorrent creates the folder and answers 409 when it can't.
pub async fn set_location(api: &Api, h: &[String], location: &str) -> Result<()> {
    post(api, "/torrents/setLocation", &[("hashes", &hashes(h)), ("location", location.trim())]).await
}

/// One torrent's share limits; [LIMIT_GLOBAL] = use the global limit, [LIMIT_NONE] = unlimited; minutes.
/// qBittorrent sets everything that belongs to them at once: what the app doesn't show (the action when a limit is
/// reached, since 5.2; one or all of them, since 5.3) goes back as the torrent has it now.
pub async fn set_share_limits(api: &Api, hash: &str, ratio: f64, seeding_minutes: i64, inactive_minutes: i64) -> Result<()> {
    let now = get(api, &format!("/torrents/info?hashes={hash}")).await?;
    let now = now.items().first().cloned().unwrap_or(Value::Null);
    let own = |key: &str| now.s(key).unwrap_or_else(|| "Default".into());
    let (action, mode, seeds) = (own("share_limit_action"), own("share_limits_mode"), now.s("min_seed_count_limit"));
    let (ratio, seeding, inactive) = (format!("{ratio:.2}"), seeding_minutes.to_string(), inactive_minutes.to_string());
    let mut form = vec![("hashes", hash), ("ratioLimit", &ratio), ("seedingTimeLimit", &seeding), ("inactiveSeedingTimeLimit", &inactive), ("shareLimitAction", &action), ("shareLimitsMode", &mode)];
    // (Not in a release yet; it is refused without it.)
    if let Some(n) = &seeds {
        form.push(("minSeedCountLimit", n));
    }
    post(api, "/torrents/setShareLimits", &form).await
}

// ---------------------------------------------------------------- global speed limits

/// True while the alternative speed limits are in use.
pub async fn alt_speed_active(api: &Api) -> Result<bool> {
    let t = authed!(api, api.get_text("/transfer/speedLimitsMode").await)?;
    Ok(t.trim() == "1")
}

pub async fn speed_limits(api: &Api) -> Result<SpeedLimits> {
    let o = get(api, "/app/preferences").await?;
    Ok(SpeedLimits {
        download: o.i("dl_limit").unwrap_or(0).max(0),
        upload: o.i("up_limit").unwrap_or(0).max(0),
        alt_download: o.i("alt_dl_limit").unwrap_or(0).max(0),
        alt_upload: o.i("alt_up_limit").unwrap_or(0).max(0),
        default_save_path: o.s("save_path"),
    })
}

/// Saves the global limits. transfer/setDownloadLimit changes whichever set is in use, so it's only
/// used while the alternative limits are off; otherwise app/setPreferences sets them directly.
pub async fn set_speed_limits(api: &Api, l: &SpeedLimits, alt_active: bool) -> Result<()> {
    if !alt_active {
        post(api, "/transfer/setDownloadLimit", &[("limit", &l.download.max(0).to_string())]).await?;
        post(api, "/transfer/setUploadLimit", &[("limit", &l.upload.max(0).to_string())]).await?;
    }
    let mut prefs = json!({ "alt_dl_limit": l.alt_download.max(0), "alt_up_limit": l.alt_upload.max(0) });
    if alt_active {
        prefs["dl_limit"] = json!(l.download.max(0));
        prefs["up_limit"] = json!(l.upload.max(0));
    }
    post(api, "/app/setPreferences", &[("json", &prefs.to_string())]).await
}

/// 0 = don't download, 1 = normal, 6 = high, 7 = maximum.
pub async fn set_file_priority(api: &Api, hash: &str, indexes: &[i64], priority: i64) -> Result<()> {
    let ids = indexes.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("|");
    post(api, "/torrents/filePrio", &[("hash", hash), ("id", &ids), ("priority", &priority.to_string())]).await
}

// ---------------------------------------------------------------- details

pub async fn properties(api: &Api, hash: &str) -> Result<TorrentProperties> {
    let o = get(api, &format!("/torrents/properties?hash={hash}")).await?;
    Ok(TorrentProperties {
        save_path: o.s("save_path"),
        total_size: known(o.i("total_size")),
        downloaded: o.i("total_downloaded"),
        uploaded: o.i("total_uploaded"),
        time_elapsed: o.i("time_elapsed"),
        seeding_time: o.i("seeding_time"),
        added_on: known(o.i("addition_date")),
        completion_on: o.i("completion_date").filter(|x| *x > 0),
        comment: o.s("comment"),
        pieces_have: o.i("pieces_have"),
        pieces_num: known(o.i("pieces_num")),
        piece_size: known(o.i("piece_size")),
        share_ratio: o.f("share_ratio"),
    })
}

pub async fn files(api: &Api, hash: &str) -> Result<Vec<TorrentFile>> {
    let v = get(api, &format!("/torrents/files?hash={hash}")).await?;
    Ok(v.items()
        .iter()
        .enumerate()
        .map(|(i, o)| TorrentFile { index: o.i("index").unwrap_or(i as i64), name: o.s("name").unwrap_or_default(), size: o.i("size").unwrap_or(0), progress: o.f("progress").unwrap_or(0.0), priority: o.i("priority").unwrap_or(1) })
        .collect())
}

pub async fn trackers(api: &Api, hash: &str) -> Result<Vec<Tracker>> {
    let v = get(api, &format!("/torrents/trackers?hash={hash}")).await?;
    Ok(v.items()
        .iter()
        .map(|o| Tracker { url: o.s("url").unwrap_or_default(), status: o.i("status").unwrap_or(0), message: o.s("msg"), peers: known(o.i("num_peers")), seeds: known(o.i("num_seeds")), leeches: known(o.i("num_leeches")) })
        .collect())
}

pub async fn peers(api: &Api, hash: &str) -> Result<Vec<Peer>> {
    let o = get(api, &format!("/sync/torrentPeers?hash={hash}&rid=0")).await?;
    let mut v: Vec<Peer> = match o.get("peers") {
        Some(Value::Object(m)) => m
            .iter()
            .map(|(addr, p)| Peer {
                address: addr.clone(),
                client: p.s("client"),
                country: p.s("country"),
                progress: p.f("progress").unwrap_or(0.0),
                dl_speed: p.i("dl_speed").unwrap_or(0),
                up_speed: p.i("up_speed").unwrap_or(0),
                flags: p.s("flags"),
            })
            .collect(),
        _ => vec![],
    };
    v.sort_by_key(|p| -(p.dl_speed + p.up_speed));
    Ok(v)
}

pub async fn categories(api: &Api) -> Result<Vec<String>> {
    let o = get(api, "/torrents/categories").await?;
    let mut v: Vec<String> = o.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    v.sort_by_key(|c| c.to_lowercase());
    Ok(v)
}

// ---------------------------------------------------------------- adding

fn options(form: reqwest::multipart::Form, category: Option<&str>, stopped: bool) -> reqwest::multipart::Form {
    let form = match category.filter(|c| !c.trim().is_empty()) {
        Some(c) => form.text("category", c.to_string()),
        None => form,
    };
    // 5.x reads "stopped", 4.x reads "paused"; each ignores the other.
    form.text("stopped", stopped.to_string()).text("paused", stopped.to_string())
}

fn not_torrent(text: &str) -> Result<()> {
    if text.trim().to_lowercase().starts_with("fails") {
        // (Up to 5.1, also when it has the torrent already; newer ones say 409 then, and 415 for what isn't a torrent.)
        return Err(ApiError { status: 409, message: "Nothing added".into(), body: text.into() }.into());
    }
    Ok(())
}

/// Adds magnet links or http(s) .torrent URLs.
pub async fn add_links(api: &Api, links: &[String], category: Option<&str>, stopped: bool) -> Result<()> {
    let make = || options(reqwest::multipart::Form::new().text("urls", links.join("\n")), category, stopped);
    let text = authed!(api, api.post_multipart("/torrents/add", make()).await)?;
    not_torrent(&text)
}

/// Adds a .torrent file's contents.
pub async fn add_file(api: &Api, name: &str, bytes: Vec<u8>, category: Option<&str>, stopped: bool) -> Result<()> {
    let name = if name.trim().is_empty() { "file.torrent".to_string() } else { name.to_string() };
    let make = || {
        let part = reqwest::multipart::Part::bytes(bytes.clone()).file_name(name.clone()).mime_str("application/x-bittorrent").expect("mime");
        options(reqwest::multipart::Form::new().part("torrents", part), category, stopped)
    };
    let text = authed!(api, api.post_multipart("/torrents/add", make()).await)?;
    not_torrent(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minus_one_is_not_a_size() {
        let of = |n: i64| transfer(&SyncState { server_state: json!({ "free_space_on_disk": n }).as_object().unwrap().clone(), ..Default::default() }).free_space;
        assert_eq!((of(-1), of(0), of(1024)), (None, Some(0), Some(1024)));
        assert_eq!(transfer(&SyncState::default()).free_space, None);
    }
}
