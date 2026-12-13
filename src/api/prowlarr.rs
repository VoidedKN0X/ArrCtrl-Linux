// SPDX-License-Identifier: GPL-3.0-only
//! Prowlarr v1 API (ProwlarrApi.kt): indexers, their stats, cross-indexer search and grabbing.
//! (Some fields are kept for parity with the Android models and other screens.)
#![allow(dead_code)]

use anyhow::Result;
use serde_json::{Value, json};

use crate::api::{Api, ApiError, J, enc, json::with};
use crate::fmt;

#[derive(Clone, Debug)]
pub struct Indexer {
    pub raw: Value,
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    /// torrent or usenet
    pub protocol: Option<String>,
    /// public, semiPrivate, private
    pub privacy: Option<String>,
    pub priority: i64,
    pub definition: Option<String>,
    /// Set while Prowlarr has paused the indexer after failures.
    pub disabled_till: Option<i64>,
    pub failing_since: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct IndexerStat {
    pub indexer_id: i64,
    pub name: String,
    pub queries: i64,
    pub grabs: i64,
    pub rss_queries: i64,
    pub failed_queries: i64,
    pub failed_grabs: i64,
    pub avg_response_ms: i64,
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub raw: Value,
    pub guid: String,
    pub indexer_id: i64,
    pub indexer: Option<String>,
    pub title: String,
    pub size: i64,
    pub age_hours: Option<f64>,
    pub seeders: Option<i64>,
    pub leechers: Option<i64>,
    pub grabs: Option<i64>,
    pub protocol: Option<String>,
    pub categories: Vec<String>,
}

pub async fn indexers(api: &Api) -> Result<Vec<Indexer>> {
    let statuses = api.get("/indexerstatus").await.unwrap_or(Value::Null);
    let now = fmt::now();
    let mut list: Vec<Indexer> = api
        .get("/indexer")
        .await?
        .items()
        .iter()
        .filter_map(|o| {
            let id = o.i("id")?;
            let st = statuses.items().iter().find(|s| s.i("indexerId") == Some(id)).cloned().unwrap_or(Value::Null);
            Some(Indexer {
                raw: o.clone(),
                id,
                name: o.s("name").unwrap_or_else(|| format!("#{id}")),
                enabled: o.b("enable").unwrap_or(false),
                protocol: o.s("protocol"),
                privacy: o.s("privacy"),
                priority: o.i("priority").unwrap_or(25),
                definition: o.s("definitionName").or_else(|| o.s("implementationName")),
                disabled_till: fmt::instant(st.s("disabledTill").as_deref()).filter(|t| *t > now),
                failing_since: fmt::instant(st.s("initialFailure").as_deref()),
            })
        })
        .collect();
    list.sort_by_key(|i| i.name.to_lowercase());
    Ok(list)
}

pub async fn stats(api: &Api) -> Result<Vec<IndexerStat>> {
    let o = api.get("/indexerstats").await?;
    Ok(o.a("indexers")
        .iter()
        .filter_map(|s| {
            Some(IndexerStat {
                indexer_id: s.i("indexerId")?,
                name: s.s("indexerName").unwrap_or_default(),
                queries: s.i("numberOfQueries").unwrap_or(0),
                grabs: s.i("numberOfGrabs").unwrap_or(0),
                rss_queries: s.i("numberOfRssQueries").unwrap_or(0),
                failed_queries: s.i("numberOfFailedQueries").unwrap_or(0),
                failed_grabs: s.i("numberOfFailedGrabs").unwrap_or(0),
                avg_response_ms: s.i("averageResponseTime").unwrap_or(0),
            })
        })
        .collect())
}

/// PUT /indexer/{id} with the indexer's own resource and only "enable" changed.
pub async fn set_enabled(api: &Api, i: &Indexer, on: bool) -> Result<()> {
    api.put_json(&format!("/indexer/{}", i.id), &with(&i.raw, "enable", json!(on))).await?;
    Ok(())
}

/// POST /indexer/test. None when it passed, or Prowlarr's reasons when it didn't.
pub async fn test(api: &Api, i: &Indexer) -> Result<Option<String>> {
    match api.post_json_slow("/indexer/test", &i.raw).await {
        Ok(_) => Ok(None),
        Err(e) => match e.downcast_ref::<ApiError>() {
            Some(a) => {
                let reasons: Vec<String> = serde_json::from_str::<Value>(&a.body).map(|v| v.items().iter().filter_map(|x| x.s("errorMessage")).collect()).unwrap_or_default();
                Ok(Some(if reasons.is_empty() { format!("HTTP {}", a.status) } else { reasons.join("\n") }))
            }
            None => Err(e),
        },
    }
}

/// Searches every enabled indexer; slow indexers make this take a while.
pub async fn search(api: &Api, query: &str) -> Result<Vec<SearchResult>> {
    let v = api.get_slow(&format!("/search?query={}&type=search&limit=100", enc(query.trim()))).await?;
    Ok(v.items()
        .iter()
        .filter_map(|o| {
            Some(SearchResult {
                raw: o.clone(),
                guid: o.s("guid")?,
                indexer_id: o.i("indexerId").unwrap_or(0),
                indexer: o.s("indexer"),
                title: o.s("title").unwrap_or_default(),
                size: o.i("size").unwrap_or(0),
                age_hours: o.f("ageHours"),
                seeders: o.i("seeders"),
                leechers: o.i("leechers"),
                grabs: o.i("grabs"),
                protocol: o.s("protocol"),
                categories: o.a("categories").iter().filter_map(|c| c.s("name")).collect(),
            })
        })
        .collect())
}

/// Sends a search result to the download client configured in Prowlarr.
pub async fn grab(api: &Api, r: &SearchResult) -> Result<()> {
    api.post_json_slow("/search", &json!({ "guid": r.guid, "indexerId": r.indexer_id })).await?;
    Ok(())
}
