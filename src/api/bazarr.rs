// SPDX-License-Identifier: GPL-3.0-only
//! Bazarr API (BazarrApi.kt). Paths are under /api; data comes wrapped as { "data": … } (or a bare list).
//! (Some fields are kept for parity with the Android models and other screens.)
#![allow(dead_code)]

use anyhow::Result;
use serde_json::Value;

use crate::api::{Api, J, enc};

#[derive(Clone, Debug, PartialEq)]
pub struct SubLanguage {
    pub name: String,
    pub code: Option<String>,
    pub hi: bool,
    pub forced: bool,
}

impl SubLanguage {
    pub fn label(&self) -> String {
        format!("{}{}{}", self.code.as_deref().map(|c| c.to_uppercase()).unwrap_or_else(|| self.name.clone()), if self.hi { " HI" } else { "" }, if self.forced { " ⚑" } else { "" })
    }
    /// The name, or the short label when Bazarr gives none.
    pub fn display(&self) -> String {
        if self.name.trim().is_empty() { self.label() } else { self.name.clone() }
    }
}

/// Something Bazarr still wants subtitles for: a movie (`radarr_id`) or an episode (`episode_id`).
#[derive(Clone, Debug)]
pub struct WantedItem {
    pub title: String,
    /// "1x05 · Title" for episodes.
    pub detail: Option<String>,
    pub missing: Vec<SubLanguage>,
    pub radarr_id: Option<i64>,
    pub series_id: Option<i64>,
    pub episode_id: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct SubtitleResult {
    pub provider: String,
    pub subtitle: String,
    pub language: Option<String>,
    pub hi: String,
    pub forced: String,
    pub original_format: String,
    pub score: i64,
    pub release_info: Vec<String>,
    pub matches: Vec<String>,
    pub dont_matches: Vec<String>,
    pub uploader: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SubHistory {
    pub title: String,
    pub detail: Option<String>,
    pub description: Option<String>,
    pub time: Option<String>,
    pub provider: Option<String>,
    pub language: Option<String>,
    pub score: Option<String>,
}

/// An enabled subtitle provider. Bazarr reports "Good" for working ones, otherwise why it's throttled.
#[derive(Clone, Debug)]
pub struct SubProvider {
    pub name: String,
    pub status: String,
    pub retry: Option<String>,
}

impl SubProvider {
    pub fn working(&self) -> bool {
        self.status.trim().is_empty() || self.status.eq_ignore_ascii_case("Good")
    }
}

/// A subtitle Bazarr knows about for a file: external (`path` set) or embedded in the video.
#[derive(Clone, Debug)]
pub struct BazarrSub {
    pub name: String,
    pub code: String,
    pub path: Option<String>,
    pub hi: bool,
    pub forced: bool,
    pub size: Option<i64>,
    pub embedded: bool,
}

impl BazarrSub {
    pub fn file_name(&self) -> Option<String> {
        self.path.as_ref().map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string())
    }
}

/// A movie, series or episode as Bazarr sees it.
#[derive(Clone, Debug)]
pub struct BazarrMedia {
    pub title: String,
    pub profile_id: Option<i64>,
    pub subtitles: Vec<BazarrSub>,
    pub missing: Vec<SubLanguage>,
    pub imdb_id: Option<String>,
    pub tvdb_id: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct BazarrLanguage {
    pub name: String,
    pub code: String,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct ProfileLanguage {
    pub code: String,
    pub hi: bool,
    pub forced: bool,
}

#[derive(Clone, Debug)]
pub struct LanguagesProfile {
    pub id: i64,
    pub name: String,
    pub languages: Vec<ProfileLanguage>,
}

/// Bazarr's own health issues ("object" and "issue").
#[derive(Clone, Debug)]
pub struct BazarrIssue {
    pub obj: String,
    pub issue: String,
}

fn data(v: &Value) -> Vec<Value> {
    match v.get("data") {
        Some(d) => d.items().to_vec(),
        None => v.items().to_vec(),
    }
}

fn langs(o: &Value, key: &str) -> Vec<SubLanguage> {
    o.a(key).iter().map(|l| SubLanguage { name: l.s("name").unwrap_or_default(), code: l.s("code2"), hi: l.b("hi").unwrap_or(false), forced: l.b("forced").unwrap_or(false) }).collect()
}

fn join(parts: &[Option<String>]) -> Option<String> {
    let s = parts.iter().flatten().cloned().collect::<Vec<_>>().join(" · ");
    if s.is_empty() { None } else { Some(s) }
}

pub async fn wanted_movies(api: &Api, start: usize, length: usize) -> Result<(Vec<WantedItem>, i64)> {
    let body = api.get(&format!("/movies/wanted?start={start}&length={length}")).await?;
    let items: Vec<WantedItem> = data(&body)
        .iter()
        .map(|o| WantedItem { title: o.s("title").unwrap_or_default(), detail: None, missing: langs(o, "missing_subtitles"), radarr_id: o.i("radarrId"), series_id: None, episode_id: None })
        .collect();
    let total = body.i("total").unwrap_or(items.len() as i64);
    Ok((items, total))
}

pub async fn wanted_episodes(api: &Api, start: usize, length: usize) -> Result<(Vec<WantedItem>, i64)> {
    let body = api.get(&format!("/episodes/wanted?start={start}&length={length}")).await?;
    let items: Vec<WantedItem> = data(&body)
        .iter()
        .map(|o| WantedItem {
            title: o.s("seriesTitle").unwrap_or_default(),
            detail: join(&[o.s("episode_number"), o.s("episodeTitle")]),
            missing: langs(o, "missing_subtitles"),
            radarr_id: None,
            series_id: o.i("sonarrSeriesId"),
            episode_id: o.i("sonarrEpisodeId"),
        })
        .collect();
    let total = body.i("total").unwrap_or(items.len() as i64);
    Ok((items, total))
}

/// Automatic search for one movie's missing subtitles.
pub async fn search_movie(api: &Api, radarr_id: i64) -> Result<()> {
    api.patch(&format!("/movies?radarrid={radarr_id}&action=search-missing")).await.map(|_| ())
}

/// Bazarr searches a series at a time (all its episodes' missing subtitles).
pub async fn search_series(api: &Api, series_id: i64) -> Result<()> {
    api.patch(&format!("/series?seriesid={series_id}&action=search-missing")).await.map(|_| ())
}

pub async fn search_all_movies(api: &Api) -> Result<()> {
    api.patch("/movies?action=search-wanted").await.map(|_| ())
}

pub async fn search_all_episodes(api: &Api) -> Result<()> {
    api.patch("/series?action=search-wanted").await.map(|_| ())
}

fn results(v: &Value) -> Vec<SubtitleResult> {
    let mut r: Vec<SubtitleResult> = data(v)
        .iter()
        .filter_map(|o| {
            Some(SubtitleResult {
                provider: o.s("provider")?,
                subtitle: o.s("subtitle")?,
                language: o.s("language"),
                hi: o.s("hearing_impaired").unwrap_or_else(|| "False".into()),
                forced: o.s("forced").unwrap_or_else(|| "False".into()),
                original_format: o.s("original_format").unwrap_or_else(|| "False".into()),
                score: o.i("score").unwrap_or(0),
                release_info: o.strs("release_info"),
                matches: o.strs("matches"),
                dont_matches: o.strs("dont_matches"),
                uploader: o.s("uploader"),
            })
        })
        .collect();
    r.sort_by(|a, b| b.score.cmp(&a.score));
    r
}

/// Manual search: asks every provider; can take a while.
pub async fn movie_subtitles(api: &Api, radarr_id: i64) -> Result<Vec<SubtitleResult>> {
    Ok(results(&api.get_slow(&format!("/providers/movies?radarrid={radarr_id}")).await?))
}

pub async fn episode_subtitles(api: &Api, episode_id: i64) -> Result<Vec<SubtitleResult>> {
    Ok(results(&api.get_slow(&format!("/providers/episodes?episodeid={episode_id}")).await?))
}

fn form(r: &SubtitleResult) -> Vec<(&str, String)> {
    vec![("hi", r.hi.clone()), ("forced", r.forced.clone()), ("original_format", r.original_format.clone()), ("provider", r.provider.clone()), ("subtitle", r.subtitle.clone())]
}

async fn post_form_slow(api: &Api, path: &str, f: Vec<(&str, String)>) -> Result<()> {
    let refs: Vec<(&str, &str)> = f.iter().map(|(k, v)| (*k, v.as_str())).collect();
    api.post_form_slow(path, &refs).await.map(|_| ())
}

pub async fn download_movie_subtitle(api: &Api, radarr_id: i64, r: &SubtitleResult) -> Result<()> {
    let mut f = form(r);
    f.push(("radarrid", radarr_id.to_string()));
    post_form_slow(api, "/providers/movies", f).await
}

pub async fn download_episode_subtitle(api: &Api, series_id: i64, episode_id: i64, r: &SubtitleResult) -> Result<()> {
    let mut f = form(r);
    f.push(("seriesid", series_id.to_string()));
    f.push(("episodeid", episode_id.to_string()));
    post_form_slow(api, "/providers/episodes", f).await
}

pub async fn movie_history(api: &Api, length: usize) -> Result<Vec<SubHistory>> {
    Ok(data(&api.get(&format!("/movies/history?start=0&length={length}")).await?)
        .iter()
        .map(|o| SubHistory { title: o.s("title").unwrap_or_default(), detail: None, description: o.s("description"), time: o.s("timestamp"), provider: o.s("provider"), language: o.o("language").s("name"), score: o.s("score") })
        .collect())
}

pub async fn episode_history(api: &Api, length: usize) -> Result<Vec<SubHistory>> {
    Ok(data(&api.get(&format!("/episodes/history?start=0&length={length}")).await?)
        .iter()
        .map(|o| SubHistory {
            title: o.s("seriesTitle").unwrap_or_default(),
            detail: join(&[o.s("episode_number"), o.s("episodeTitle")]),
            description: o.s("description"),
            time: o.s("timestamp"),
            provider: o.s("provider"),
            language: o.o("language").s("name"),
            score: o.s("score"),
        })
        .collect())
}

/// Every enabled provider; "retry" is "-" when there's nothing to wait for.
pub async fn providers(api: &Api) -> Result<Vec<SubProvider>> {
    Ok(data(&api.get("/providers").await?)
        .iter()
        .map(|o| SubProvider { name: o.s("name").unwrap_or_default(), status: o.s("status").unwrap_or_default(), retry: o.s("retry").filter(|r| r != "-") })
        .collect())
}

/// Clears every throttled provider so Bazarr uses them again straight away.
pub async fn reset_providers(api: &Api) -> Result<()> {
    api.post_form("/providers", &[("action", "reset")]).await.map(|_| ())
}

fn yes(o: &Value, key: &str) -> bool {
    o.b(key).unwrap_or_else(|| o.s(key).is_some_and(|s| s.eq_ignore_ascii_case("True")))
}

pub async fn profiles(api: &Api) -> Result<Vec<LanguagesProfile>> {
    Ok(data(&api.get("/system/languages/profiles").await?)
        .iter()
        .filter_map(|o| {
            Some(LanguagesProfile {
                id: o.i("profileId")?,
                name: o.s("name").unwrap_or_default(),
                languages: o.a("items").iter().filter_map(|i| Some(ProfileLanguage { code: i.s("language")?, hi: yes(i, "hi"), forced: yes(i, "forced") })).collect(),
            })
        })
        .collect())
}

/// Every language Bazarr knows.
pub async fn languages(api: &Api) -> Result<Vec<BazarrLanguage>> {
    Ok(data(&api.get("/system/languages").await?).iter().filter_map(|o| Some(BazarrLanguage { name: o.s("name")?, code: o.s("code2")?, enabled: o.b("enabled").unwrap_or(false) })).collect())
}

fn subs(o: &Value) -> Vec<BazarrSub> {
    o.a("subtitles")
        .iter()
        .filter_map(|x| {
            let path = x.s("path");
            Some(BazarrSub {
                name: x.s("name").or_else(|| x.s("code2"))?,
                code: x.s("code2")?,
                embedded: path.is_none() || x.i("embedded_track_id").is_some(),
                path,
                hi: x.b("hi").unwrap_or(false),
                forced: x.b("forced").unwrap_or(false),
                size: x.i("file_size").filter(|s| *s > 0),
            })
        })
        .collect()
}

fn media(o: Option<&Value>) -> Option<BazarrMedia> {
    let o = o?;
    Some(BazarrMedia { title: o.s("title").unwrap_or_default(), profile_id: o.i("profileId"), subtitles: subs(o), missing: langs(o, "missing_subtitles"), imdb_id: o.s("imdbId"), tvdb_id: o.i("tvdbId") })
}

/// The movie with this Radarr id, or None when this Bazarr doesn't have it.
pub async fn movie(api: &Api, radarr_id: i64) -> Result<Option<BazarrMedia>> {
    Ok(media(data(&api.get(&format!("/movies?radarrid%5B%5D={radarr_id}")).await?).first()))
}

pub async fn series(api: &Api, series_id: i64) -> Result<Option<BazarrMedia>> {
    Ok(media(data(&api.get(&format!("/series?seriesid%5B%5D={series_id}")).await?).first()))
}

pub async fn episode(api: &Api, episode_id: i64) -> Result<Option<BazarrMedia>> {
    Ok(media(data(&api.get(&format!("/episodes?episodeid%5B%5D={episode_id}")).await?).first()))
}

fn flag(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

fn query(path: &str, params: &[(&str, String)]) -> String {
    format!("{path}?{}", params.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect::<Vec<_>>().join("&"))
}

/// Searches the providers for one language, whether or not it's in the profile. Bazarr queues it and answers straight away.
pub async fn search_movie_language(api: &Api, radarr_id: i64, code: &str, hi: bool, forced: bool) -> Result<()> {
    api.patch(&query("/movies/subtitles", &[("radarrid", radarr_id.to_string()), ("language", code.into()), ("hi", flag(hi).into()), ("forced", flag(forced).into())])).await.map(|_| ())
}

pub async fn search_episode_language(api: &Api, series_id: i64, episode_id: i64, code: &str, hi: bool, forced: bool) -> Result<()> {
    api.patch(&query(
        "/episodes/subtitles",
        &[("seriesid", series_id.to_string()), ("episodeid", episode_id.to_string()), ("language", code.into()), ("hi", flag(hi).into()), ("forced", flag(forced).into())],
    ))
    .await
    .map(|_| ())
}

/// Deletes an external subtitle file. Embedded subtitles can't be deleted.
pub async fn delete_movie_subtitle(api: &Api, radarr_id: i64, s: &BazarrSub) -> Result<()> {
    api.delete(&query(
        "/movies/subtitles",
        &[("radarrid", radarr_id.to_string()), ("language", s.code.clone()), ("hi", flag(s.hi).into()), ("forced", flag(s.forced).into()), ("path", s.path.clone().unwrap_or_default())],
    ))
    .await
    .map(|_| ())
}

pub async fn delete_episode_subtitle(api: &Api, series_id: i64, episode_id: i64, s: &BazarrSub) -> Result<()> {
    api.delete(&query(
        "/episodes/subtitles",
        &[
            ("seriesid", series_id.to_string()),
            ("episodeid", episode_id.to_string()),
            ("language", s.code.clone()),
            ("hi", flag(s.hi).into()),
            ("forced", flag(s.forced).into()),
            ("path", s.path.clone().unwrap_or_default()),
        ],
    ))
    .await
    .map(|_| ())
}

/// Sets the languages profile; None removes it. Bazarr then recomputes what's missing.
pub async fn set_movie_profile(api: &Api, radarr_id: i64, profile_id: Option<i64>) -> Result<()> {
    api.post_form("/movies", &[("radarrid", &radarr_id.to_string()), ("profileid", &profile_id.map(|p| p.to_string()).unwrap_or_default())]).await.map(|_| ())
}

pub async fn set_series_profile(api: &Api, series_id: i64, profile_id: Option<i64>) -> Result<()> {
    api.post_form("/series", &[("seriesid", &series_id.to_string()), ("profileid", &profile_id.map(|p| p.to_string()).unwrap_or_default())]).await.map(|_| ())
}

pub async fn health(api: &Api) -> Result<Vec<BazarrIssue>> {
    Ok(data(&api.get("/system/health").await?).iter().map(|o| BazarrIssue { obj: o.s("object").unwrap_or_default(), issue: o.s("issue").unwrap_or_default() }).collect())
}
