// SPDX-License-Identifier: GPL-3.0-only
//! autobrr API (AutobrrApi.kt). Never reads or shows the IRC and channel passwords it also returns.
//! (Some fields are kept for parity with the Android models and other screens.)
#![allow(dead_code)]

use anyhow::Result;
use serde_json::{Value, json};

use crate::api::{Api, J};
use crate::fmt;

#[derive(Clone, Debug)]
pub struct AutobrrFilter {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub priority: i64,
}

#[derive(Clone, Debug)]
pub struct AutobrrAction {
    /// PUSH_APPROVED, PUSH_REJECTED, PUSH_ERROR or PENDING
    pub status: String,
    pub action: Option<String>,
    pub client: Option<String>,
    pub rejections: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct AutobrrRelease {
    pub id: i64,
    pub name: String,
    pub title: Option<String>,
    pub indexer: Option<String>,
    pub filter: Option<String>,
    pub filter_status: String,
    pub rejections: Vec<String>,
    pub size: i64,
    pub time: Option<i64>,
    pub actions: Vec<AutobrrAction>,
}

impl AutobrrRelease {
    /// The outcome worth showing: an action error, a push, a rejection, or still pending.
    pub fn outcome(&self) -> &'static str {
        let any = |s: &str| self.actions.iter().any(|a| a.status == s);
        if any("PUSH_ERROR") {
            "PUSH_ERROR"
        } else if any("PUSH_APPROVED") {
            "PUSH_APPROVED"
        } else if any("PUSH_REJECTED") {
            "PUSH_REJECTED"
        } else if self.filter_status == "FILTER_REJECTED" {
            "FILTER_REJECTED"
        } else if self.filter_status == "FILTER_APPROVED" {
            "FILTER_APPROVED"
        } else {
            "PENDING"
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AutobrrStats {
    pub total: i64,
    pub filtered: i64,
    pub filter_rejected: i64,
    pub approved: i64,
    pub rejected: i64,
    pub errors: i64,
}

#[derive(Clone, Debug)]
pub struct IrcChannel {
    pub name: String,
    pub enabled: bool,
    pub monitoring: bool,
    pub last_announce: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct IrcNetwork {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    pub server: String,
    pub port: i64,
    pub connected: bool,
    pub healthy: bool,
    pub connected_since: Option<i64>,
    pub nick: Option<String>,
    pub errors: Vec<String>,
    pub channels: Vec<IrcChannel>,
}

/// Go's zero time ("0001-01-01…") means "never".
fn time(s: Option<String>) -> Option<i64> {
    fmt::instant(s.as_deref()).filter(|t| *t > 0)
}

pub async fn filters(api: &Api) -> Result<Vec<AutobrrFilter>> {
    let mut v: Vec<AutobrrFilter> = api
        .get("/filters")
        .await?
        .items()
        .iter()
        .filter_map(|o| Some(AutobrrFilter { id: o.i("id")?, name: o.s("name").unwrap_or_default(), enabled: o.b("enabled").unwrap_or(false), priority: o.i("priority").unwrap_or(0) }))
        .collect();
    v.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

pub async fn set_filter_enabled(api: &Api, id: i64, on: bool) -> Result<()> {
    api.put_json(&format!("/filters/{id}/enabled"), &json!({ "enabled": on })).await?;
    Ok(())
}

pub async fn releases(api: &Api, offset: usize, limit: usize) -> Result<(Vec<AutobrrRelease>, i64)> {
    let o = api.get(&format!("/release?limit={limit}&offset={offset}")).await?;
    let items: Vec<AutobrrRelease> = o
        .a("data")
        .iter()
        .filter_map(|r| {
            let ix = r.o("indexer");
            Some(AutobrrRelease {
                id: r.i("id")?,
                name: r.s("name").or_else(|| r.s("title")).unwrap_or_default(),
                title: r.s("title"),
                indexer: ix.s("name").or_else(|| ix.s("identifier")),
                filter: r.s("filter"),
                filter_status: r.s("filter_status").unwrap_or_default(),
                rejections: r.strs("rejections"),
                size: r.i("size").unwrap_or(0),
                time: time(r.s("timestamp")),
                actions: r
                    .a("action_status")
                    .iter()
                    .map(|a| AutobrrAction { status: a.s("status").unwrap_or_default(), action: a.s("action"), client: a.s("client"), rejections: a.strs("rejections") })
                    .collect(),
            })
        })
        .collect();
    let total = o.i("count").unwrap_or(items.len() as i64);
    Ok((items, total))
}

pub async fn stats(api: &Api) -> Result<AutobrrStats> {
    let o = api.get("/release/stats").await?;
    let g = |k: &str| o.i(k).unwrap_or(0);
    Ok(AutobrrStats {
        total: g("total_count"),
        filtered: g("filtered_count"),
        filter_rejected: g("filter_rejected_count"),
        approved: g("push_approved_count"),
        rejected: g("push_rejected_count"),
        errors: g("push_error_count"),
    })
}

pub async fn irc(api: &Api) -> Result<Vec<IrcNetwork>> {
    Ok(api
        .get("/irc")
        .await?
        .items()
        .iter()
        .filter_map(|n: &Value| {
            Some(IrcNetwork {
                id: n.i("id")?,
                name: n.s("name").unwrap_or_default(),
                enabled: n.b("enabled").unwrap_or(false),
                server: n.s("server").unwrap_or_default(),
                port: n.i("port").unwrap_or(0),
                connected: n.b("connected").unwrap_or(false),
                healthy: n.b("healthy").unwrap_or(false),
                connected_since: time(n.s("connected_since")),
                nick: n.s("current_nick").or_else(|| n.s("nick")),
                errors: n.strs("connection_errors"),
                channels: n
                    .a("channels")
                    .iter()
                    .map(|c| IrcChannel { name: c.s("name").unwrap_or_default(), enabled: c.b("enabled").unwrap_or(false), monitoring: c.b("monitoring").unwrap_or(false), last_announce: time(c.s("last_announce")) })
                    .collect(),
            })
        })
        .collect())
}
