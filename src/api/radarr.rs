// SPDX-License-Identifier: GPL-3.0-only
//! Radarr v3 API for the Movies tab (RadarrApi.kt).

use anyhow::Result;
use serde_json::{Value, json};

use crate::api::arr::{self, HistoryItem};
use crate::api::{Api, J, enc};
use crate::data::servers::Server;
use crate::fmt;

#[derive(Clone, Debug)]
pub struct Movie {
    pub server: Server,
    /// The full resource as Radarr sent it, so updates send back every field unchanged.
    pub raw: Value,
    pub id: i64,
    pub title: String,
    pub sort_title: String,
    pub year: Option<i64>,
    pub overview: Option<String>,
    pub monitored: bool,
    pub has_file: bool,
    pub is_available: bool,
    /// tba, announced, inCinemas, released, deleted
    pub status: String,
    pub minimum_availability: String,
    pub quality_profile_id: i64,
    pub root_folder_path: Option<String>,
    pub path: Option<String>,
    pub tags: Vec<i64>,
    pub size_on_disk: i64,
    pub added: Option<i64>,
    pub in_cinemas: Option<i64>,
    pub digital_release: Option<i64>,
    pub physical_release: Option<i64>,
    pub runtime: Option<i64>,
    pub certification: Option<String>,
    pub genres: Vec<String>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub imdb_rating: Option<f64>,
    pub tmdb_rating: Option<f64>,
    pub rotten_tomatoes: Option<f64>,
    pub file: Option<MovieFile>,
}

impl Movie {
    /// Earliest home release, else the cinema date: what "release date" sorting uses.
    pub fn release_date(&self) -> Option<i64> {
        match (self.digital_release, self.physical_release) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b).or(self.in_cinemas),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MovieFile {
    pub id: i64,
    pub relative_path: Option<String>,
    pub size: i64,
    pub quality: Option<String>,
    pub release_group: Option<String>,
    pub edition: Option<String>,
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
pub struct RenameItem {
    pub movie_file_id: i64,
    pub existing_path: String,
    pub new_path: String,
}

/// A search result for adding a movie; `in_library_id` is set when it's already in Radarr.
#[derive(Clone, Debug)]
pub struct LookupMovie {
    pub raw: Value,
    pub title: String,
    pub year: Option<i64>,
    pub in_library_id: Option<i64>,
    pub runtime: Option<i64>,
    pub genres: Vec<String>,
}

fn pos(v: Option<i64>) -> Option<i64> {
    v.filter(|x| *x > 0)
}

fn posf(v: Option<f64>) -> Option<f64> {
    v.filter(|x| *x > 0.0)
}

pub fn movie(server: &Server, o: &Value) -> Option<Movie> {
    let id = o.i("id")?;
    let ratings = o.o("ratings");
    Some(Movie {
        server: server.clone(),
        raw: o.clone(),
        id,
        title: o.s("title").unwrap_or_else(|| format!("#{id}")),
        sort_title: o.s("sortTitle").unwrap_or_else(|| o.s("title").unwrap_or_default().to_lowercase()),
        year: pos(o.i("year")),
        overview: o.s("overview"),
        monitored: o.b("monitored").unwrap_or(false),
        has_file: o.b("hasFile").unwrap_or(false),
        is_available: o.b("isAvailable").unwrap_or(false),
        status: o.s("status").unwrap_or_default(),
        minimum_availability: o.s("minimumAvailability").unwrap_or_else(|| "released".into()),
        quality_profile_id: o.i("qualityProfileId").unwrap_or(0),
        root_folder_path: o.s("rootFolderPath"),
        path: o.s("path"),
        tags: o.ints("tags"),
        size_on_disk: o.i("sizeOnDisk").or_else(|| o.o("statistics").i("sizeOnDisk")).unwrap_or(0),
        added: fmt::instant(o.s("added").as_deref()),
        in_cinemas: fmt::instant(o.s("inCinemas").as_deref()),
        digital_release: fmt::instant(o.s("digitalRelease").as_deref()),
        physical_release: fmt::instant(o.s("physicalRelease").as_deref()),
        runtime: pos(o.i("runtime")),
        certification: o.s("certification"),
        genres: o.strs("genres"),
        tmdb_id: pos(o.i("tmdbId")),
        imdb_id: o.s("imdbId"),
        imdb_rating: posf(ratings.o("imdb").f("value")),
        tmdb_rating: posf(ratings.o("tmdb").f("value")),
        rotten_tomatoes: posf(ratings.o("rottenTomatoes").f("value")),
        file: movie_file(o.o("movieFile")),
    })
}

fn movie_file(f: &Value) -> Option<MovieFile> {
    let id = f.i("id")?;
    let mi = f.o("mediaInfo");
    Some(MovieFile {
        id,
        relative_path: f.s("relativePath"),
        size: f.i("size").unwrap_or(0),
        quality: f.o("quality").o("quality").s("name"),
        release_group: f.s("releaseGroup"),
        edition: f.s("edition"),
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
    })
}

pub async fn movies(api: &Api) -> Result<Vec<Movie>> {
    let s = api.server().clone();
    Ok(api.get("/movie").await?.items().iter().filter_map(|o| movie(&s, o)).collect())
}

pub async fn get(api: &Api, id: i64) -> Result<Option<Movie>> {
    let s = api.server().clone();
    Ok(movie(&s, &api.get(&format!("/movie/{id}")).await?))
}

/// The movie with this TMDB id when it's in the library (for arrctrl:// links).
#[allow(dead_code)]
pub async fn by_tmdb(api: &Api, tmdb: i64) -> Result<Option<Movie>> {
    let s = api.server().clone();
    Ok(api.get(&format!("/movie?tmdbId={tmdb}")).await?.items().first().and_then(|o| movie(&s, o)))
}

/// Movie ids with a download in Radarr's queue, for the "downloading" badge.
pub async fn queued_movie_ids(api: &Api) -> Result<Vec<i64>> {
    Ok(api.get("/queue?page=1&pageSize=500&includeUnknownMovieItems=false").await?.a("records").iter().filter_map(|r| r.i("movieId")).collect())
}

pub fn poster(id: i64, large: bool) -> String {
    format!("/mediacover/{id}/poster-{}.jpg", if large { 500 } else { 250 })
}

pub fn fanart(id: i64) -> String {
    format!("/mediacover/{id}/fanart-360.jpg")
}

/// PUT /movie/{id} with the movie's own resource and `changes` applied.
pub async fn update(api: &Api, m: &Movie, move_files: bool, changes: Vec<(&str, Value)>) -> Result<()> {
    let mut body = m.raw.clone();
    if let Value::Object(o) = &mut body {
        for (k, v) in changes {
            o.insert(k.to_string(), v);
        }
    }
    api.put_json(&format!("/movie/{}?moveFiles={move_files}", m.id), &body).await?;
    Ok(())
}

/// Bulk edit (PUT /movie/editor); `fields` are set as given.
pub async fn editor(api: &Api, ids: &[i64], fields: Value) -> Result<()> {
    let mut body = json!({ "movieIds": ids });
    if let (Value::Object(b), Value::Object(f)) = (&mut body, fields) {
        b.extend(f);
    }
    api.put_json("/movie/editor", &body).await?;
    Ok(())
}

pub async fn delete(api: &Api, id: i64, files: bool, exclusion: bool) -> Result<()> {
    api.delete(&format!("/movie/{id}?deleteFiles={files}&addImportExclusion={exclusion}")).await?;
    Ok(())
}

pub async fn delete_many(api: &Api, ids: &[i64], files: bool, exclusion: bool) -> Result<()> {
    api.delete_json("/movie/editor", &json!({ "movieIds": ids, "deleteFiles": files, "addImportExclusion": exclusion })).await?;
    Ok(())
}

pub async fn delete_file(api: &Api, file_id: i64) -> Result<()> {
    api.delete(&format!("/moviefile/{file_id}")).await?;
    Ok(())
}

pub async fn search(api: &Api, ids: &[i64]) -> Result<()> {
    arr::command(api, "MoviesSearch", json!({ "movieIds": ids })).await
}

pub async fn refresh(api: &Api, ids: &[i64]) -> Result<()> {
    arr::command(api, "RefreshMovie", json!({ "movieIds": ids })).await
}

pub async fn rename_preview(api: &Api, movie_id: i64) -> Result<Vec<RenameItem>> {
    Ok(api
        .get(&format!("/rename?movieId={movie_id}"))
        .await?
        .items()
        .iter()
        .filter_map(|o| Some(RenameItem { movie_file_id: o.i("movieFileId")?, existing_path: o.s("existingPath").unwrap_or_default(), new_path: o.s("newPath").unwrap_or_default() }))
        .collect())
}

pub async fn rename(api: &Api, movie_id: i64, file_ids: &[i64]) -> Result<()> {
    arr::command(api, "RenameFiles", json!({ "movieId": movie_id, "files": file_ids })).await
}

pub async fn history(api: &Api, movie_id: i64) -> Result<Vec<HistoryItem>> {
    let s = api.server().clone();
    let mut v: Vec<HistoryItem> = api
        .get(&format!("/history/movie?movieId={movie_id}"))
        .await?
        .items()
        .iter()
        .filter_map(|o| {
            let data = o.o("data");
            Some(HistoryItem {
                server: s.clone(),
                id: o.i("id")?,
                kind: arr::kind(o.s("eventType").as_deref()),
                title: o.s("sourceTitle").unwrap_or_default(),
                detail: None,
                release: o.s("sourceTitle"),
                quality: o.o("quality").o("quality").s("name"),
                date: fmt::instant(o.s("date").as_deref()),
                reason: data.s("message").or_else(|| data.s("reason")),
                media_id: Some(movie_id),
            })
        })
        .collect();
    v.sort_by(|a, b| b.date.cmp(&a.date));
    Ok(v)
}

pub async fn lookup(api: &Api, term: &str) -> Result<Vec<LookupMovie>> {
    Ok(api
        .get(&format!("/movie/lookup?term={}", enc(term.trim())))
        .await?
        .items()
        .iter()
        .map(|o| LookupMovie {
            raw: o.clone(),
            title: o.s("title").unwrap_or_default(),
            year: pos(o.i("year")),
            in_library_id: pos(o.i("id")),
            runtime: pos(o.i("runtime")),
            genres: o.strs("genres"),
        })
        .collect())
}

/// POST /movie with the lookup result plus the choices. `monitor`: movieOnly, movieAndCollection or none.
#[allow(clippy::too_many_arguments)]
pub async fn add(api: &Api, m: &LookupMovie, profile: i64, root: &str, monitor: &str, availability: &str, search_now: bool, tags: &[i64]) -> Result<Option<Movie>> {
    let mut body = m.raw.clone();
    if let Value::Object(o) = &mut body {
        o.remove("id");
        o.insert("qualityProfileId".into(), json!(profile));
        o.insert("rootFolderPath".into(), json!(root));
        o.insert("monitored".into(), json!(monitor != "none"));
        o.insert("minimumAvailability".into(), json!(availability));
        o.insert("tags".into(), json!(tags));
        o.insert("addOptions".into(), json!({ "monitor": monitor, "searchForMovie": search_now }));
    }
    let s = api.server().clone();
    Ok(movie(&s, &api.post_json("/movie", &body).await?))
}
