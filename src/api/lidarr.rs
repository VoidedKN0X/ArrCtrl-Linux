// SPDX-License-Identifier: GPL-3.0-only
//! Lidarr v1 API for the Music screens (LidarrApi.kt). Shapes follow Lidarr.Api.V1
//! (ArtistResource, AlbumResource).

use anyhow::Result;
use serde_json::{Value, json};

use crate::api::arr::{self, HistoryItem, HistoryKind};
use crate::api::{Api, J, enc};
use crate::data::servers::Server;
use crate::fmt;

#[derive(Clone, Debug)]
pub struct Artist {
    pub server: Server,
    /// The full resource as Lidarr sent it, so updates send back every field unchanged.
    pub raw: Value,
    pub id: i64,
    pub name: String,
    pub sort_name: String,
    pub disambiguation: Option<String>,
    pub overview: Option<String>,
    pub artist_type: Option<String>,
    /// continuing, ended, deleted
    pub status: String,
    pub monitored: bool,
    /// all, none, new
    pub monitor_new_items: String,
    pub quality_profile_id: i64,
    pub metadata_profile_id: i64,
    pub path: Option<String>,
    pub tags: Vec<i64>,
    pub genres: Vec<String>,
    pub album_count: i64,
    pub track_file_count: i64,
    pub track_count: i64,
    pub size_on_disk: i64,
    pub next_album: Option<String>,
    pub next_album_date: Option<i64>,
}

impl Artist {
    pub fn progress(&self) -> f64 {
        if self.track_count <= 0 { 0.0 } else { (self.track_file_count as f64 / self.track_count as f64).clamp(0.0, 1.0) }
    }
    pub fn complete(&self) -> bool {
        self.track_count > 0 && self.track_file_count >= self.track_count
    }
}

#[derive(Clone, Debug)]
pub struct Album {
    pub id: i64,
    pub artist_id: i64,
    pub title: String,
    pub disambiguation: Option<String>,
    /// Album, EP, Single, Broadcast, Other
    pub album_type: Option<String>,
    pub secondary_types: Vec<String>,
    pub monitored: bool,
    pub release_date: Option<i64>,
    pub track_file_count: i64,
    pub track_count: i64,
    pub size_on_disk: i64,
    pub duration_ms: Option<i64>,
    pub artist: Option<Artist>,
}

impl Album {
    pub fn progress(&self) -> f64 {
        if self.track_count <= 0 { 0.0 } else { (self.track_file_count as f64 / self.track_count as f64).clamp(0.0, 1.0) }
    }
    pub fn complete(&self) -> bool {
        self.track_count > 0 && self.track_file_count >= self.track_count
    }
    /// The release year (dates are whole days at midnight UTC).
    pub fn year(&self) -> Option<i64> {
        let ts = self.release_date?;
        gtk::glib::DateTime::from_unix_utc(ts).ok().map(|d| d.year() as i64)
    }
}

/// A search result for adding an artist; `in_library_id` is set when it's already in Lidarr.
#[derive(Clone, Debug)]
pub struct LookupArtist {
    pub raw: Value,
    pub name: String,
    pub disambiguation: Option<String>,
    pub overview: Option<String>,
    pub artist_type: Option<String>,
    pub genres: Vec<String>,
    pub in_library_id: Option<i64>,
}

pub fn artist(server: &Server, o: &Value) -> Option<Artist> {
    let id = o.i("id")?;
    let stats = o.o("statistics");
    let next = o.o("nextAlbum");
    Some(Artist {
        server: server.clone(),
        raw: o.clone(),
        id,
        name: o.s("artistName").unwrap_or_else(|| format!("#{id}")),
        sort_name: o.s("sortName").unwrap_or_else(|| o.s("artistName").unwrap_or_default()).to_lowercase(),
        disambiguation: o.s("disambiguation"),
        overview: o.s("overview"),
        artist_type: o.s("artistType"),
        status: o.s("status").unwrap_or_default(),
        monitored: o.b("monitored").unwrap_or(false),
        monitor_new_items: o.s("monitorNewItems").unwrap_or_else(|| "all".into()),
        quality_profile_id: o.i("qualityProfileId").unwrap_or(0),
        metadata_profile_id: o.i("metadataProfileId").unwrap_or(0),
        path: o.s("path"),
        tags: o.ints("tags"),
        genres: o.strs("genres"),
        album_count: stats.i("albumCount").unwrap_or(0),
        track_file_count: stats.i("trackFileCount").unwrap_or(0),
        track_count: stats.i("trackCount").unwrap_or(0),
        size_on_disk: stats.i("sizeOnDisk").unwrap_or(0),
        next_album: next.s("title"),
        next_album_date: fmt::instant(next.s("releaseDate").as_deref()),
    })
}

pub fn album(server: &Server, o: &Value) -> Option<Album> {
    let id = o.i("id")?;
    let stats = o.o("statistics");
    Some(Album {
        id,
        artist_id: o.i("artistId").unwrap_or(0),
        title: o.s("title").unwrap_or_else(|| format!("#{id}")),
        disambiguation: o.s("disambiguation"),
        album_type: o.s("albumType"),
        secondary_types: o.strs("secondaryTypes"),
        monitored: o.b("monitored").unwrap_or(false),
        release_date: fmt::instant(o.s("releaseDate").as_deref()),
        track_file_count: stats.i("trackFileCount").unwrap_or(0),
        track_count: stats.i("trackCount").unwrap_or(0),
        size_on_disk: stats.i("sizeOnDisk").unwrap_or(0),
        duration_ms: o.i("duration").filter(|d| *d > 0),
        artist: artist(server, o.o("artist")),
    })
}

pub async fn artists(api: &Api) -> Result<Vec<Artist>> {
    let s = api.server().clone();
    Ok(api.get("/artist").await?.items().iter().filter_map(|o| artist(&s, o)).collect())
}

pub async fn artist_by_id(api: &Api, id: i64) -> Result<Option<Artist>> {
    let s = api.server().clone();
    Ok(artist(&s, &api.get(&format!("/artist/{id}")).await?))
}

/// Artist ids with a download in Lidarr's queue, for the "downloading" badge.
pub async fn queued_artist_ids(api: &Api) -> Result<Vec<i64>> {
    let body = api.get("/queue?page=1&pageSize=500&includeUnknownArtistItems=false").await?;
    Ok(body.a("records").iter().filter_map(|r| r.i("artistId")).collect())
}

/// Every album of an artist, newest first.
pub async fn albums(api: &Api, artist_id: i64) -> Result<Vec<Album>> {
    let s = api.server().clone();
    let mut v: Vec<Album> = api.get(&format!("/album?artistId={artist_id}")).await?.items().iter().filter_map(|o| album(&s, o)).collect();
    v.sort_by(|a, b| b.release_date.unwrap_or(i64::MIN).cmp(&a.release_date.unwrap_or(i64::MIN)).then(a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    Ok(v)
}

/// Albums released between `start` and `end` (ISO-8601), each with its artist.
pub async fn calendar(api: &Api, start: &str, end: &str, unmonitored: bool) -> Result<Vec<Album>> {
    let s = api.server().clone();
    let path = format!("/calendar?start={}&end={}&unmonitored={unmonitored}&includeArtist=true", enc(start), enc(end));
    Ok(api.get(&path).await?.items().iter().filter_map(|o| album(&s, o)).collect())
}

/// One page of monitored albums that are missing or below the cutoff, with their artists, plus the total.
pub async fn wanted(api: &Api, cutoff: bool, page: i64, page_size: i64) -> Result<(Vec<Album>, i64)> {
    let s = api.server().clone();
    let path = if cutoff { "/wanted/cutoff" } else { "/wanted/missing" };
    let body = api.get(&format!("{path}?page={page}&pageSize={page_size}&monitored=true&includeArtist=true")).await?;
    let items: Vec<Album> = body.a("records").iter().filter_map(|o| album(&s, o)).collect();
    let total = body.i("totalRecords").unwrap_or(items.len() as i64);
    Ok((items, total))
}

// Images (through the server, never from MusicBrainz or fanart.tv directly).
pub fn poster(artist_id: i64, large: bool) -> String {
    format!("/mediacover/artist/{artist_id}/poster-{}.jpg", if large { 500 } else { 250 })
}
pub fn fanart(artist_id: i64) -> String {
    format!("/mediacover/artist/{artist_id}/fanart-360.jpg")
}
/// Lidarr keeps album covers at one size; asking for -250 falls back to it.
pub fn cover(album_id: i64) -> String {
    format!("/mediacover/album/{album_id}/cover-250.jpg")
}

/// PUT /artist/{id} with the artist's own resource and `key` changed.
pub async fn update(api: &Api, a: &Artist, key: &str, value: Value) -> Result<()> {
    let body = crate::api::json::with(&a.raw, key, value);
    api.put_json(&format!("/artist/{}?moveFiles=false", a.id), &body).await?;
    Ok(())
}

pub async fn set_albums_monitored(api: &Api, ids: &[i64], on: bool) -> Result<()> {
    api.put_json("/album/monitor", &json!({ "albumIds": ids, "monitored": on })).await?;
    Ok(())
}

pub async fn delete(api: &Api, id: i64, delete_files: bool, add_exclusion: bool) -> Result<()> {
    api.delete(&format!("/artist/{id}?deleteFiles={delete_files}&addImportListExclusion={add_exclusion}")).await?;
    Ok(())
}

pub async fn search_artist(api: &Api, id: i64) -> Result<()> {
    arr::command(api, "ArtistSearch", json!({ "artistId": id })).await
}
pub async fn search_albums(api: &Api, ids: &[i64]) -> Result<()> {
    arr::command(api, "AlbumSearch", json!({ "albumIds": ids })).await
}
pub async fn refresh(api: &Api, id: i64) -> Result<()> {
    arr::command(api, "RefreshArtist", json!({ "artistIds": [id] })).await
}
pub async fn search_all_missing(api: &Api) -> Result<()> {
    arr::command(api, "MissingAlbumSearch", json!({})).await
}
pub async fn search_all_cutoff_unmet(api: &Api) -> Result<()> {
    arr::command(api, "CutoffUnmetAlbumSearch", json!({})).await
}

/// The artist's history, newest first, without per-track events.
pub async fn history(api: &Api, artist_id: i64) -> Result<Vec<HistoryItem>> {
    let s = api.server().clone();
    let mut v: Vec<HistoryItem> = api
        .get(&format!("/history/artist?artistId={artist_id}&includeAlbum=true"))
        .await?
        .items()
        .iter()
        .filter_map(|o| {
            let data = o.o("data");
            Some(HistoryItem {
                server: s.clone(),
                id: o.i("id")?,
                kind: arr::lidarr_kind(o.s("eventType").as_deref()),
                title: o.s("sourceTitle").unwrap_or_default(),
                detail: o.o("album").s("title"),
                release: o.s("sourceTitle"),
                quality: o.o("quality").o("quality").s("name"),
                date: fmt::instant(o.s("date").as_deref()),
                reason: data.s("message").or_else(|| data.s("reason")),
                media_id: o.i("artistId"),
            })
        })
        .filter(|h| h.kind != HistoryKind::Other)
        .collect();
    v.sort_by(|a, b| b.date.cmp(&a.date));
    Ok(v)
}

pub async fn lookup(api: &Api, term: &str) -> Result<Vec<LookupArtist>> {
    Ok(api
        .get(&format!("/artist/lookup?term={}", enc(term.trim())))
        .await?
        .items()
        .iter()
        .map(|o| LookupArtist {
            raw: o.clone(),
            name: o.s("artistName").unwrap_or_default(),
            disambiguation: o.s("disambiguation"),
            overview: o.s("overview"),
            artist_type: o.s("artistType"),
            genres: o.strs("genres"),
            in_library_id: o.i("id").filter(|i| *i > 0),
        })
        .collect())
}

pub struct AddOptions {
    pub quality_profile_id: i64,
    pub metadata_profile_id: i64,
    pub root_folder_path: String,
    /// all, future, missing, existing, latest, first, none
    pub monitor: String,
    /// all, none, new
    pub monitor_new_items: String,
    pub search_missing: bool,
    pub tags: Vec<i64>,
}

/// POST /artist with the lookup result plus the choices. Returns the new artist's id.
pub async fn add(api: &Api, a: &LookupArtist, o: &AddOptions) -> Result<Option<i64>> {
    let mut fields = a.raw.as_object().cloned().unwrap_or_default();
    fields.remove("id");
    fields.insert("qualityProfileId".into(), json!(o.quality_profile_id));
    fields.insert("metadataProfileId".into(), json!(o.metadata_profile_id));
    fields.insert("rootFolderPath".into(), json!(o.root_folder_path));
    fields.insert("monitored".into(), json!(o.monitor != "none"));
    fields.insert("monitorNewItems".into(), json!(o.monitor_new_items));
    fields.insert("tags".into(), json!(o.tags));
    fields.insert("addOptions".into(), json!({ "monitor": o.monitor, "monitored": o.monitor != "none", "searchForMissingAlbums": o.search_missing }));
    let created = api.post_json("/artist", &Value::Object(fields)).await?;
    Ok(created.i("id"))
}
