// SPDX-License-Identifier: GPL-3.0-only
//! The parts Radarr (v3), Sonarr (v3) and Lidarr (v1) share (ArrApi.kt): queue, history, manual
//! import, interactive-search releases, and the quality profile, root folder and tag lists.

use anyhow::Result;
use serde_json::{Value, json};

use crate::api::{Api, J, enc};
use crate::data::servers::{Server, ServiceType};
use crate::fmt;

/// One download in a Radarr, Sonarr or Lidarr queue.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct QueueItem {
    pub server: Server,
    pub id: i64,
    /// Movie title, series title or artist.
    pub title: String,
    /// Year for movies; "S01E02 · Episode title" for episodes; album for Lidarr.
    pub detail: Option<String>,
    /// Release name.
    pub release: String,
    pub quality: Option<String>,
    pub size: i64,
    pub size_left: i64,
    pub eta_seconds: Option<i64>,
    /// queued, paused, downloading, completed, failed, warning, delay, …
    pub status: String,
    /// ok, warning, error
    pub tracked_status: String,
    /// downloading, importBlocked, importPending, importing, imported, failedPending, failed, ignored
    pub tracked_state: String,
    pub messages: Vec<String>,
    pub error_message: Option<String>,
    pub download_id: Option<String>,
    pub protocol: Option<String>,
    pub client: Option<String>,
    pub indexer: Option<String>,
    pub output_path: Option<String>,
    /// The movie, series or artist id.
    pub media_id: Option<i64>,
}

impl QueueItem {
    pub fn key(&self) -> String {
        format!("{}:{}", self.server.id, self.id)
    }
    pub fn progress(&self) -> f64 {
        if self.size <= 0 { 0.0 } else { ((self.size - self.size_left) as f64 / self.size as f64).clamp(0.0, 1.0) }
    }
    pub fn has_warning(&self) -> bool {
        self.tracked_status == "warning" || self.tracked_status == "error" || self.status == "warning" || self.status == "failed"
    }
    /// Waiting to be imported but stuck: the case manual import is for (Radarr and Sonarr).
    pub fn can_manual_import(&self) -> bool {
        self.server.kind != ServiceType::Lidarr
            && self.download_id.as_deref().is_some_and(|d| !d.trim().is_empty())
            && (self.tracked_state == "importBlocked" || self.tracked_state == "importPending" || (self.status == "completed" && self.tracked_status != "ok"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryKind {
    Grabbed,
    Imported,
    Failed,
    Deleted,
    Renamed,
    Ignored,
    Other,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct HistoryItem {
    pub server: Server,
    pub id: i64,
    pub kind: HistoryKind,
    pub title: String,
    pub detail: Option<String>,
    pub release: Option<String>,
    pub quality: Option<String>,
    pub date: Option<i64>,
    pub reason: Option<String>,
    /// The movie, series or artist this is about, when known.
    pub media_id: Option<i64>,
}

impl HistoryItem {
    pub fn key(&self) -> String {
        format!("{}:{}", self.server.id, self.id)
    }
}

/// Radarr and Sonarr event types.
pub fn kind(event: Option<&str>) -> HistoryKind {
    match event.unwrap_or("") {
        "grabbed" => HistoryKind::Grabbed,
        "downloadFolderImported" | "movieFolderImported" | "seriesFolderImported" => HistoryKind::Imported,
        "downloadFailed" => HistoryKind::Failed,
        "movieFileDeleted" | "episodeFileDeleted" => HistoryKind::Deleted,
        "movieFileRenamed" | "episodeFileRenamed" => HistoryKind::Renamed,
        "downloadIgnored" => HistoryKind::Ignored,
        _ => HistoryKind::Other,
    }
}

/// Lidarr's events: only whole downloads count as imported (not every track).
pub fn lidarr_kind(event: Option<&str>) -> HistoryKind {
    match event.unwrap_or("") {
        "grabbed" => HistoryKind::Grabbed,
        "downloadImported" | "artistFolderImported" => HistoryKind::Imported,
        "downloadFailed" | "albumImportIncomplete" => HistoryKind::Failed,
        "trackFileDeleted" => HistoryKind::Deleted,
        "trackFileRenamed" => HistoryKind::Renamed,
        "downloadIgnored" => HistoryKind::Ignored,
        _ => HistoryKind::Other,
    }
}

/// One result of an interactive search (same shape in Radarr and Sonarr).
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Release {
    pub raw: Value,
    pub guid: String,
    pub indexer_id: i64,
    pub title: String,
    pub indexer: Option<String>,
    pub size: i64,
    pub age_hours: Option<f64>,
    pub seeders: Option<i64>,
    pub leechers: Option<i64>,
    pub protocol: Option<String>,
    pub quality: Option<String>,
    pub quality_weight: i64,
    pub custom_format_score: i64,
    pub custom_formats: Vec<String>,
    pub rejected: bool,
    pub temporarily_rejected: bool,
    pub rejections: Vec<String>,
    pub release_weight: i64,
    pub languages: Vec<String>,
    pub info_url: Option<String>,
}

pub fn parse_release(o: &Value) -> Option<Release> {
    Some(Release {
        raw: o.clone(),
        guid: o.s("guid")?,
        indexer_id: o.i("indexerId").unwrap_or(0),
        title: o.s("title").unwrap_or_default(),
        indexer: o.s("indexer"),
        size: o.i("size").unwrap_or(0),
        age_hours: o.f("ageHours"),
        seeders: o.i("seeders"),
        leechers: o.i("leechers"),
        protocol: o.s("protocol"),
        quality: o.o("quality").o("quality").s("name"),
        quality_weight: o.i("qualityWeight").unwrap_or(0),
        custom_format_score: o.i("customFormatScore").unwrap_or(0),
        custom_formats: o.a("customFormats").iter().filter_map(|c| c.s("name")).collect(),
        rejected: o.b("rejected").unwrap_or(false),
        temporarily_rejected: o.b("temporarilyRejected").unwrap_or(false),
        rejections: o.strs("rejections"),
        release_weight: o.i("releaseWeight").unwrap_or(0),
        languages: o.a("languages").iter().filter_map(|c| c.s("name")).collect(),
        info_url: o.s("infoUrl"),
    })
}

/// Sends a release to the download client (POST /release).
pub async fn grab(api: &Api, r: &Release) -> Result<()> {
    api.post_json_slow("/release", &json!({ "guid": r.guid, "indexerId": r.indexer_id })).await?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RootFolder {
    pub path: String,
    pub free_space: Option<i64>,
    pub accessible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub id: i64,
    pub label: String,
}

pub async fn profiles(api: &Api) -> Result<Vec<Profile>> {
    Ok(api.get("/qualityprofile").await?.items().iter().filter_map(|o| Some(Profile { id: o.i("id")?, name: o.s("name").unwrap_or_default() })).collect())
}

/// Lidarr's metadata profiles.
pub async fn metadata_profiles(api: &Api) -> Result<Vec<Profile>> {
    Ok(api.get("/metadataprofile").await?.items().iter().filter_map(|o| Some(Profile { id: o.i("id")?, name: o.s("name").unwrap_or_default() })).collect())
}

pub async fn root_folders(api: &Api) -> Result<Vec<RootFolder>> {
    Ok(api
        .get("/rootfolder")
        .await?
        .items()
        .iter()
        .filter_map(|o| Some(RootFolder { path: o.s("path")?, free_space: o.i("freeSpace"), accessible: o.b("accessible").unwrap_or(true) }))
        .collect())
}

pub async fn tags(api: &Api) -> Result<Vec<Tag>> {
    Ok(api.get("/tag").await?.items().iter().filter_map(|o| Some(Tag { id: o.i("id")?, label: o.s("label").unwrap_or_default() })).collect())
}

// ---------------------------------------------------------------- queue and history

fn queue_item(server: &Server, o: &Value) -> Option<QueueItem> {
    let id = o.i("id")?;
    let release = o.s("title").unwrap_or_default();
    let (title, detail, media_id) = match server.kind {
        ServiceType::Lidarr => (o.o("artist").s("artistName").unwrap_or_else(|| release.clone()), o.o("album").s("title"), o.i("artistId")),
        ServiceType::Sonarr => {
            let ep = o.o("episode");
            let code = fmt::episode(ep.i("seasonNumber").or_else(|| o.i("seasonNumber")), ep.i("episodeNumber"));
            let detail = [code, ep.s("title")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            (o.o("series").s("title").unwrap_or_else(|| release.clone()), Some(detail).filter(|d| !d.is_empty()), o.i("seriesId"))
        }
        _ => {
            let m = o.o("movie");
            (m.s("title").unwrap_or_else(|| release.clone()), m.i("year").filter(|y| *y > 0).map(|y| y.to_string()), o.i("movieId"))
        }
    };
    let mut messages: Vec<String> = vec![];
    for m in o.a("statusMessages") {
        let msgs = m.strs("messages");
        let list = if msgs.is_empty() { m.s("title").into_iter().collect() } else { msgs };
        for x in list {
            if !messages.contains(&x) {
                messages.push(x);
            }
        }
    }
    Some(QueueItem {
        server: server.clone(),
        id,
        title,
        detail,
        release,
        quality: o.o("quality").o("quality").s("name"),
        size: o.i("size").unwrap_or(0),
        size_left: o.i("sizeleft").unwrap_or(0),
        eta_seconds: fmt::arr_time_left(o.s("timeleft").as_deref()),
        status: o.s("status").unwrap_or_default(),
        tracked_status: o.s("trackedDownloadStatus").unwrap_or_default(),
        tracked_state: o.s("trackedDownloadState").unwrap_or_default(),
        messages,
        error_message: o.s("errorMessage"),
        download_id: o.s("downloadId"),
        protocol: o.s("protocol"),
        client: o.s("downloadClient"),
        indexer: o.s("indexer"),
        output_path: o.s("outputPath"),
        media_id,
    })
}

pub async fn queue(api: &Api) -> Result<Vec<QueueItem>> {
    let s = api.server().clone();
    let include = match s.kind {
        ServiceType::Lidarr => "includeArtist=true&includeAlbum=true",
        ServiceType::Sonarr => "includeSeries=true&includeEpisode=true",
        _ => "includeMovie=true",
    };
    let body = api.get(&format!("/queue?page=1&pageSize=200&{include}")).await?;
    Ok(body.a("records").iter().filter_map(|o| queue_item(&s, o)).collect())
}

/// DELETE /queue/{id}. `skip_redownload` only matters together with `blocklist`.
pub async fn remove_from_queue(api: &Api, id: i64, remove_from_client: bool, blocklist: bool, skip_redownload: bool) -> Result<()> {
    api.delete(&format!("/queue/{id}?removeFromClient={remove_from_client}&blocklist={blocklist}&skipRedownload={}", blocklist && skip_redownload)).await?;
    Ok(())
}

/// Lidarr EntityHistoryEventType: grabbed, artistFolderImported, downloadFailed, trackFileDeleted,
/// trackFileRenamed, albumImportIncomplete, downloadImported, downloadIgnored.
const LIDARR_EVENTS: [i32; 8] = [1, 2, 4, 5, 6, 7, 8, 10];

/// One page of history, newest first, and the total count.
pub async fn history(api: &Api, page: i64, page_size: i64) -> Result<(Vec<HistoryItem>, i64)> {
    let s = api.server().clone();
    let include = match s.kind {
        ServiceType::Lidarr => format!("includeArtist=true&includeAlbum=true{}", LIDARR_EVENTS.iter().map(|e| format!("&eventType={e}")).collect::<String>()),
        ServiceType::Sonarr => "includeSeries=true&includeEpisode=true".into(),
        _ => "includeMovie=true".into(),
    };
    let body = api.get(&format!("/history?page={page}&pageSize={page_size}&sortKey=date&sortDirection=descending&{include}")).await?;
    let items: Vec<HistoryItem> = body
        .a("records")
        .iter()
        .filter_map(|o| {
            let id = o.i("id")?;
            let source = o.s("sourceTitle").unwrap_or_default();
            let (title, detail, media_id) = match s.kind {
                ServiceType::Lidarr => (o.o("artist").s("artistName").unwrap_or_else(|| source.clone()), o.o("album").s("title"), o.i("artistId")),
                ServiceType::Sonarr => {
                    let ep = o.o("episode");
                    let d = [fmt::episode(ep.i("seasonNumber"), ep.i("episodeNumber")), ep.s("title")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                    (o.o("series").s("title").unwrap_or_else(|| source.clone()), Some(d).filter(|d| !d.is_empty()), o.i("seriesId"))
                }
                _ => {
                    let m = o.o("movie");
                    (m.s("title").unwrap_or_else(|| source.clone()), m.i("year").filter(|y| *y > 0).map(|y| y.to_string()), o.i("movieId"))
                }
            };
            let data = o.o("data");
            Some(HistoryItem {
                server: s.clone(),
                id,
                kind: if s.kind == ServiceType::Lidarr { lidarr_kind(o.s("eventType").as_deref()) } else { kind(o.s("eventType").as_deref()) },
                title,
                detail,
                release: o.s("sourceTitle"),
                quality: o.o("quality").o("quality").s("name"),
                date: fmt::instant(o.s("date").as_deref()),
                reason: data.s("message").or_else(|| data.s("reason")),
                media_id,
            })
        })
        .collect();
    let total = body.i("totalRecords").unwrap_or(items.len() as i64);
    Ok((items, total))
}

// ---------------------------------------------------------------- manual import

/// A file found for a stuck download, with what Radarr/Sonarr thinks it is.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ImportFile {
    pub raw: Value,
    pub path: String,
    pub name: String,
    pub size: i64,
    pub quality: Option<String>,
    pub rejections: Vec<String>,
    pub movie_id: Option<i64>,
    pub movie_title: Option<String>,
    pub series_id: Option<i64>,
    pub series_title: Option<String>,
    pub season_number: Option<i64>,
    pub episode_ids: Vec<i64>,
    pub episode_label: Option<String>,
}

/// A movie or series in the library, for re-mapping a manual import.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct LibraryEntry {
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct EpisodeEntry {
    pub id: i64,
    pub season: i64,
    pub number: i64,
    pub title: Option<String>,
    pub has_file: bool,
}

fn episode_label(eps: &[Value]) -> Option<String> {
    if eps.is_empty() {
        return None;
    }
    let codes: Vec<String> = eps.iter().filter_map(|e| fmt::episode(e.i("seasonNumber"), e.i("episodeNumber"))).collect();
    Some(if eps.len() == 1 { [codes.first().cloned(), eps[0].s("title")].into_iter().flatten().collect::<Vec<_>>().join(" · ") } else { codes.join(", ") })
}

pub async fn import_files(api: &Api, download_id: &str) -> Result<Vec<ImportFile>> {
    let body = api.get(&format!("/manualimport?downloadId={}&filterExistingFiles=true", enc(download_id))).await?;
    Ok(body
        .items()
        .iter()
        .filter_map(|o| {
            let path = o.s("path")?;
            let movie = o.o("movie");
            let series = o.o("series");
            let eps = o.a("episodes");
            Some(ImportFile {
                raw: o.clone(),
                name: o.s("relativePath").or_else(|| o.s("name")).unwrap_or_else(|| path.rsplit('/').next().unwrap_or("").to_string()),
                path,
                size: o.i("size").unwrap_or(0),
                quality: o.o("quality").o("quality").s("name"),
                rejections: o.a("rejections").iter().filter_map(|r| r.s("reason")).collect(),
                movie_id: movie.i("id"),
                movie_title: movie.s("title").map(|t| match movie.i("year").filter(|y| *y > 0) {
                    Some(y) => format!("{t} ({y})"),
                    None => t,
                }),
                series_id: series.i("id"),
                series_title: series.s("title"),
                season_number: o.i("seasonNumber"),
                episode_ids: eps.iter().filter_map(|e| e.i("id")).collect(),
                episode_label: episode_label(eps),
            })
        })
        .collect())
}

/// Runs the ManualImport command for `files`, keeping the quality, languages, release group and flags
/// the server detected. Movie, series and episodes come from each file (possibly re-mapped).
pub async fn manual_import(api: &Api, files: &[ImportFile], download_id: &str) -> Result<()> {
    let sonarr = api.server().kind == ServiceType::Sonarr;
    let list: Vec<Value> = files
        .iter()
        .map(|f| {
            let mut m = serde_json::Map::new();
            m.insert("path".into(), json!(f.path));
            for k in ["folderName", "quality", "releaseGroup"] {
                if let Some(v) = f.raw.get(k) {
                    m.insert(k.into(), v.clone());
                }
            }
            m.insert("languages".into(), f.raw.get("languages").cloned().unwrap_or(json!([])));
            m.insert("indexerFlags".into(), f.raw.get("indexerFlags").cloned().unwrap_or(json!(0)));
            m.insert("downloadId".into(), f.raw.get("downloadId").cloned().unwrap_or(json!(download_id)));
            if sonarr {
                m.insert("seriesId".into(), json!(f.series_id.unwrap_or(0)));
                m.insert("episodeIds".into(), json!(f.episode_ids));
                if let Some(v) = f.raw.get("releaseType") {
                    m.insert("releaseType".into(), v.clone());
                }
            } else {
                m.insert("movieId".into(), json!(f.movie_id.unwrap_or(0)));
            }
            Value::Object(m)
        })
        .collect();
    api.post_json("/command", &json!({ "name": "ManualImport", "importMode": "auto", "files": list })).await?;
    Ok(())
}

/// Movies (Radarr) or series (Sonarr) in the library, sorted by title.
pub async fn library(api: &Api) -> Result<Vec<LibraryEntry>> {
    let path = if api.server().kind == ServiceType::Sonarr { "/series" } else { "/movie" };
    let mut v: Vec<LibraryEntry> = api.get(path).await?.items().iter().filter_map(|o| Some(LibraryEntry { id: o.i("id")?, title: o.s("title")?, year: o.i("year").filter(|y| *y > 0) })).collect();
    v.sort_by_key(|e| e.title.to_lowercase());
    Ok(v)
}

/// Sonarr: every episode of a series.
pub async fn episodes(api: &Api, series_id: i64) -> Result<Vec<EpisodeEntry>> {
    let mut v: Vec<EpisodeEntry> = api
        .get(&format!("/episode?seriesId={series_id}"))
        .await?
        .items()
        .iter()
        .filter_map(|o| {
            Some(EpisodeEntry { id: o.i("id")?, season: o.i("seasonNumber").unwrap_or(0), number: o.i("episodeNumber").unwrap_or(0), title: o.s("title"), has_file: o.b("hasFile").unwrap_or(false) })
        })
        .collect();
    v.sort_by_key(|e| (e.season, e.number));
    Ok(v)
}

/// POST /command with `name` and extra fields.
pub async fn command(api: &Api, name: &str, extra: Value) -> Result<()> {
    let mut body = json!({ "name": name });
    if let (Value::Object(b), Value::Object(e)) = (&mut body, extra) {
        b.extend(e);
    }
    api.post_json("/command", &body).await?;
    Ok(())
}
