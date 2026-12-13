// SPDX-License-Identifier: GPL-3.0-only
//! Sonarr v3 API (Sonarr v4 still serves /api/v3) for the Series tab (SonarrApi.kt).

use std::collections::HashSet;

use anyhow::Result;
use serde_json::{Value, json};

use crate::api::arr::{self, HistoryItem};
use crate::api::{Api, J, enc};
use crate::fmt;

#[derive(Clone, Debug)]
pub struct Season {
    pub number: i64,
    pub monitored: bool,
    pub episode_file_count: i64,
    /// Aired (or monitored-and-aired) episodes Sonarr counts towards progress.
    pub episode_count: i64,
    pub size_on_disk: i64,
}

#[derive(Clone, Debug)]
pub struct Series {
    /// The full resource as Sonarr sent it, so updates send back every field unchanged.
    pub raw: Value,
    pub id: i64,
    pub title: String,
    pub sort_title: String,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub monitored: bool,
    pub ended: bool,
    pub network: Option<String>,
    pub series_type: String,
    pub season_folder: bool,
    pub quality_profile_id: i64,
    pub root_folder_path: Option<String>,
    pub path: Option<String>,
    pub tags: Vec<i64>,
    pub runtime: Option<i64>,
    pub certification: Option<String>,
    pub genres: Vec<String>,
    pub added: Option<i64>,
    pub next_airing: Option<i64>,
    pub previous_airing: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub rating: Option<f64>,
    /// Newest season first.
    pub seasons: Vec<Season>,
    pub episode_file_count: i64,
    pub episode_count: i64,
    pub size_on_disk: i64,
}

impl Series {
    pub fn progress(&self) -> f64 {
        if self.episode_count <= 0 { 0.0 } else { (self.episode_file_count as f64 / self.episode_count as f64).clamp(0.0, 1.0) }
    }
    pub fn complete(&self) -> bool {
        self.episode_count > 0 && self.episode_file_count >= self.episode_count
    }
}

#[derive(Clone, Debug)]
pub struct Episode {
    pub id: i64,
    pub season: i64,
    pub number: i64,
    pub absolute_number: Option<i64>,
    pub title: Option<String>,
    pub overview: Option<String>,
    pub air_date: Option<i64>,
    pub monitored: bool,
    pub has_file: bool,
    pub file_id: Option<i64>,
    pub finale_type: Option<String>,
    pub runtime: Option<i64>,
}

impl Episode {
    pub fn code(&self) -> String {
        fmt::episode(Some(self.season), Some(self.number)).unwrap_or_default()
    }
    pub fn aired(&self) -> bool {
        self.air_date.is_some_and(|d| d < fmt::now())
    }
}

#[derive(Clone, Debug)]
pub struct EpisodeFile {
    pub id: i64,
    pub relative_path: Option<String>,
    pub size: i64,
    pub quality: Option<String>,
    pub release_group: Option<String>,
    pub video_codec: Option<String>,
    pub video_dynamic_range: Option<String>,
    pub resolution: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<f64>,
    pub audio_languages: Option<String>,
    pub subtitles: Option<String>,
    pub date_added: Option<i64>,
    pub custom_format_score: Option<i64>,
    pub cutoff_not_met: bool,
}

#[derive(Clone, Debug)]
pub struct EpisodeRename {
    pub episode_file_id: i64,
    pub label: String,
    pub existing_path: String,
    pub new_path: String,
}

#[derive(Clone, Debug)]
pub struct LookupSeries {
    pub raw: Value,
    pub title: String,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub network: Option<String>,
    pub season_count: i64,
    pub status: Option<String>,
    pub in_library_id: Option<i64>,
}

pub fn parse_series(o: &Value) -> Option<Series> {
    let id = o.i("id")?;
    let stats = o.o("statistics");
    let mut seasons: Vec<Season> = o
        .a("seasons")
        .iter()
        .filter_map(|s| {
            let st = s.o("statistics");
            Some(Season {
                number: s.i("seasonNumber")?,
                monitored: s.b("monitored").unwrap_or(false),
                episode_file_count: st.i("episodeFileCount").unwrap_or(0),
                episode_count: st.i("episodeCount").unwrap_or(0),
                size_on_disk: st.i("sizeOnDisk").unwrap_or(0),
            })
        })
        .collect();
    seasons.sort_by_key(|s| -s.number);
    let title = o.s("title").unwrap_or_else(|| format!("#{id}"));
    Some(Series {
        raw: o.clone(),
        id,
        sort_title: o.s("sortTitle").unwrap_or_else(|| title.to_lowercase()),
        title,
        year: o.i("year").filter(|y| *y > 0),
        overview: o.s("overview"),
        monitored: o.b("monitored").unwrap_or(false),
        ended: o.b("ended").unwrap_or(o.s("status").as_deref() == Some("ended")),
        network: o.s("network"),
        series_type: o.s("seriesType").unwrap_or_else(|| "standard".into()),
        season_folder: o.b("seasonFolder").unwrap_or(true),
        quality_profile_id: o.i("qualityProfileId").unwrap_or(0),
        root_folder_path: o.s("rootFolderPath"),
        path: o.s("path"),
        tags: o.ints("tags"),
        runtime: o.i("runtime").filter(|r| *r > 0),
        certification: o.s("certification"),
        genres: o.strs("genres"),
        added: fmt::instant(o.s("added").as_deref()),
        next_airing: fmt::instant(o.s("nextAiring").as_deref()),
        previous_airing: fmt::instant(o.s("previousAiring").as_deref()),
        tvdb_id: o.i("tvdbId").filter(|x| *x > 0),
        tmdb_id: o.i("tmdbId").filter(|x| *x > 0),
        imdb_id: o.s("imdbId"),
        rating: o.o("ratings").f("value").filter(|r| *r > 0.0),
        seasons,
        episode_file_count: stats.i("episodeFileCount").unwrap_or(0),
        episode_count: stats.i("episodeCount").unwrap_or(0),
        size_on_disk: stats.i("sizeOnDisk").unwrap_or(0),
    })
}

fn parse_episode(o: &Value) -> Option<Episode> {
    Some(Episode {
        id: o.i("id")?,
        season: o.i("seasonNumber").unwrap_or(0),
        number: o.i("episodeNumber").unwrap_or(0),
        absolute_number: o.i("absoluteEpisodeNumber"),
        title: o.s("title"),
        overview: o.s("overview"),
        air_date: fmt::instant(o.s("airDateUtc").as_deref()),
        monitored: o.b("monitored").unwrap_or(false),
        has_file: o.b("hasFile").unwrap_or(false),
        file_id: o.i("episodeFileId").filter(|x| *x > 0),
        finale_type: o.s("finaleType"),
        runtime: o.i("runtime").filter(|x| *x > 0),
    })
}

/// Images always come through the server, never from TheTVDB directly.
pub fn poster(id: i64, large: bool) -> String {
    format!("/mediacover/{id}/poster-{}.jpg", if large { 500 } else { 250 })
}

pub fn fanart(id: i64) -> String {
    format!("/mediacover/{id}/fanart-360.jpg")
}

pub async fn all_series(api: &Api) -> Result<Vec<Series>> {
    Ok(api.get("/series").await?.items().iter().filter_map(parse_series).collect())
}

/// The series, or None when it's gone (404).
pub async fn series(api: &Api, id: i64) -> Result<Option<Series>> {
    match api.get(&format!("/series/{id}")).await {
        Ok(v) => Ok(parse_series(&v)),
        Err(e) if e.downcast_ref::<crate::api::ApiError>().is_some_and(|a| a.status == 404) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Series ids and episode ids with a download in Sonarr's queue.
pub async fn queued(api: &Api) -> Result<(HashSet<i64>, HashSet<i64>)> {
    let body = api.get("/queue?page=1&pageSize=500&includeUnknownSeriesItems=false").await?;
    let r = body.a("records");
    Ok((r.iter().filter_map(|o| o.i("seriesId")).collect(), r.iter().filter_map(|o| o.i("episodeId")).collect()))
}

/// Every episode of a series, newest first.
pub async fn episodes(api: &Api, series_id: i64) -> Result<Vec<Episode>> {
    let mut v: Vec<Episode> = api.get(&format!("/episode?seriesId={series_id}")).await?.items().iter().filter_map(parse_episode).collect();
    v.sort_by_key(|e| (-e.season, -e.number));
    Ok(v)
}

pub async fn episode_file(api: &Api, id: i64) -> Result<Option<EpisodeFile>> {
    let f = api.get(&format!("/episodefile/{id}")).await?;
    if !f.is_object() {
        return Ok(None);
    }
    let mi = f.o("mediaInfo");
    Ok(Some(EpisodeFile {
        id: f.i("id").unwrap_or(id),
        relative_path: f.s("relativePath"),
        size: f.i("size").unwrap_or(0),
        quality: f.o("quality").o("quality").s("name"),
        release_group: f.s("releaseGroup"),
        video_codec: mi.s("videoCodec"),
        video_dynamic_range: mi.s("videoDynamicRangeType").or_else(|| mi.s("videoDynamicRange")),
        resolution: mi.s("resolution"),
        audio_codec: mi.s("audioCodec"),
        audio_channels: mi.f("audioChannels"),
        audio_languages: mi.s("audioLanguages"),
        subtitles: mi.s("subtitles"),
        date_added: fmt::instant(f.s("dateAdded").as_deref()),
        custom_format_score: f.i("customFormatScore"),
        cutoff_not_met: f.b("qualityCutoffNotMet").unwrap_or(false),
    }))
}

pub async fn delete_episode_file(api: &Api, id: i64) -> Result<()> {
    api.delete(&format!("/episodefile/{id}")).await?;
    Ok(())
}

pub async fn set_episodes_monitored(api: &Api, ids: Vec<i64>, on: bool) -> Result<()> {
    api.put_json("/episode/monitor", &json!({ "episodeIds": ids, "monitored": on })).await?;
    Ok(())
}

/// PUT /series/{id} with the series' own resource and `changes` applied.
pub async fn update(api: &Api, raw: Value, changes: Vec<(&'static str, Value)>) -> Result<()> {
    let mut body = raw;
    let id = body.i("id").unwrap_or(0);
    if let Value::Object(m) = &mut body {
        for (k, v) in changes {
            m.insert(k.to_string(), v);
        }
    }
    api.put_json(&format!("/series/{id}?moveFiles=false"), &body).await?;
    Ok(())
}

/// Monitors or unmonitors one season. Its episodes follow, as in the web UI.
pub async fn set_season_monitored(api: &Api, raw: Value, season: i64, on: bool) -> Result<()> {
    let seasons: Vec<Value> = raw
        .a("seasons")
        .iter()
        .map(|o| if o.i("seasonNumber") == Some(season) { crate::api::json::with(o, "monitored", json!(on)) } else { o.clone() })
        .collect();
    update(api, raw, vec![("seasons", Value::Array(seasons))]).await
}

/// Bulk edit (PUT /series/editor); `changes` holds only what changes.
pub async fn editor(api: &Api, ids: Vec<i64>, changes: Value) -> Result<()> {
    let mut body = json!({ "seriesIds": ids });
    if let (Value::Object(b), Value::Object(c)) = (&mut body, changes) {
        b.extend(c);
    }
    api.put_json("/series/editor", &body).await?;
    Ok(())
}

pub async fn delete(api: &Api, id: i64, delete_files: bool, exclusion: bool) -> Result<()> {
    api.delete(&format!("/series/{id}?deleteFiles={delete_files}&addImportListExclusion={exclusion}")).await?;
    Ok(())
}

pub async fn delete_many(api: &Api, ids: Vec<i64>, delete_files: bool, exclusion: bool) -> Result<()> {
    api.delete_json("/series/editor", &json!({ "seriesIds": ids, "deleteFiles": delete_files, "addImportListExclusion": exclusion })).await?;
    Ok(())
}

pub async fn search_series(api: &Api, id: i64) -> Result<()> {
    arr::command(api, "SeriesSearch", json!({ "seriesId": id })).await
}

pub async fn search_season(api: &Api, id: i64, season: i64) -> Result<()> {
    arr::command(api, "SeasonSearch", json!({ "seriesId": id, "seasonNumber": season })).await
}

pub async fn search_episodes(api: &Api, ids: Vec<i64>) -> Result<()> {
    arr::command(api, "EpisodeSearch", json!({ "episodeIds": ids })).await
}

/// One SeriesSearch per series (Sonarr has no multi-series search command).
pub async fn search_many(api: &Api, ids: Vec<i64>) -> Result<()> {
    for id in ids {
        search_series(api, id).await?;
    }
    Ok(())
}

/// Sonarr v4 reads seriesIds; older versions read seriesId. Both are sent.
pub async fn refresh(api: &Api, id: i64) -> Result<()> {
    arr::command(api, "RefreshSeries", json!({ "seriesId": id, "seriesIds": [id] })).await
}

pub async fn rename_preview(api: &Api, id: i64) -> Result<Vec<EpisodeRename>> {
    Ok(api
        .get(&format!("/rename?seriesId={id}"))
        .await?
        .items()
        .iter()
        .filter_map(|o| {
            let season = o.i("seasonNumber");
            Some(EpisodeRename {
                episode_file_id: o.i("episodeFileId")?,
                label: o.ints("episodeNumbers").iter().map(|e| fmt::episode(season, Some(*e)).unwrap_or_default()).collect::<Vec<_>>().join(", "),
                existing_path: o.s("existingPath").unwrap_or_default(),
                new_path: o.s("newPath").unwrap_or_default(),
            })
        })
        .collect())
}

pub async fn rename(api: &Api, id: i64, file_ids: Vec<i64>) -> Result<()> {
    arr::command(api, "RenameFiles", json!({ "seriesId": id, "files": file_ids })).await
}

pub async fn history(api: &Api, series_id: i64) -> Result<Vec<HistoryItem>> {
    let server = api.server().clone();
    let mut v: Vec<HistoryItem> = api
        .get(&format!("/history/series?seriesId={series_id}&includeEpisode=true"))
        .await?
        .items()
        .iter()
        .filter_map(|o| {
            let ep = o.o("episode");
            let data = o.o("data");
            Some(HistoryItem {
                server: server.clone(),
                id: o.i("id")?,
                kind: arr::kind(o.s("eventType").as_deref()),
                title: o.s("sourceTitle").unwrap_or_default(),
                detail: fmt::episode(ep.i("seasonNumber"), ep.i("episodeNumber")),
                release: o.s("sourceTitle"),
                quality: o.o("quality").o("quality").s("name"),
                date: fmt::instant(o.s("date").as_deref()),
                reason: data.s("message").or_else(|| data.s("reason")),
                media_id: Some(series_id),
            })
        })
        .collect();
    v.sort_by_key(|h| std::cmp::Reverse(h.date));
    Ok(v)
}

pub async fn lookup(api: &Api, term: String) -> Result<Vec<LookupSeries>> {
    Ok(api
        .get(&format!("/series/lookup?term={}", enc(term.trim())))
        .await?
        .items()
        .iter()
        .map(|o| LookupSeries {
            raw: o.clone(),
            title: o.s("title").unwrap_or_default(),
            year: o.i("year").filter(|y| *y > 0),
            overview: o.s("overview"),
            network: o.s("network"),
            season_count: o.a("seasons").iter().filter(|s| s.i("seasonNumber").unwrap_or(0) > 0).count() as i64,
            status: o.s("status"),
            in_library_id: o.i("id").filter(|x| *x > 0),
        })
        .collect())
}

pub struct AddOptions {
    pub quality_profile_id: i64,
    pub root_folder_path: String,
    pub monitor: String,
    pub series_type: String,
    pub season_folder: bool,
    pub search_missing: bool,
    pub search_cutoff: bool,
    pub tags: Vec<i64>,
}

/// POST /series with the lookup result plus the choices. Returns the new series' id.
pub async fn add(api: &Api, raw: Value, o: AddOptions) -> Result<Option<i64>> {
    let mut body = raw;
    if let Value::Object(m) = &mut body {
        m.remove("id");
        m.insert("qualityProfileId".into(), json!(o.quality_profile_id));
        m.insert("rootFolderPath".into(), json!(o.root_folder_path));
        m.insert("monitored".into(), json!(o.monitor != "none"));
        m.insert("seriesType".into(), json!(o.series_type));
        m.insert("seasonFolder".into(), json!(o.season_folder));
        m.insert("tags".into(), json!(o.tags));
        m.insert("addOptions".into(), json!({ "monitor": o.monitor, "searchForMissingEpisodes": o.search_missing, "searchForCutoffUnmetEpisodes": o.search_cutoff }));
    }
    Ok(api.post_json("/series", &body).await?.i("id"))
}
