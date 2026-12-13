// SPDX-License-Identifier: GPL-3.0-only
//! Cleanuparr API (CleanuparrApi.kt). Stats come from /api/v2/stats; the deprecated v1 endpoint is never used.
//! (Some fields are kept for parity with the Android models and other screens.)
#![allow(dead_code)]

use anyhow::Result;
use serde_json::Value;

use crate::api::{Api, J};
use crate::fmt;

#[derive(Clone, Debug)]
pub struct ClientHealth {
    pub name: String,
    pub kind: Option<String>,
    pub healthy: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CleanupStats {
    pub hours: i64,
    pub events: i64,
    pub events_by_severity: Vec<(String, i64)>,
    pub strikes: i64,
    pub strikes_by_type: Vec<(String, i64)>,
    pub recovered: i64,
    pub removals: i64,
    pub removals_by_reason: Vec<(String, i64)>,
    pub job_runs: i64,
    pub jobs_completed: i64,
    pub jobs_failed: i64,
    pub download_clients: Vec<ClientHealth>,
    pub arr_instances: Vec<ClientHealth>,
}

#[derive(Clone, Debug)]
pub struct CleanupEvent {
    pub id: String,
    pub time: Option<i64>,
    pub kind: String,
    pub message: String,
    pub severity: String,
}

#[derive(Clone, Debug)]
pub struct Strike {
    pub id: String,
    pub kind: String,
    pub time: Option<i64>,
    pub title: String,
    pub dry_run: bool,
}

#[derive(Clone, Debug)]
pub struct CleanupJob {
    pub job_type: String,
    pub name: String,
    pub status: String,
    pub schedule: Option<String>,
    pub next: Option<i64>,
    pub previous: Option<i64>,
}

impl CleanupJob {
    /// Cleanuparr refuses to run its Seeker job by hand.
    pub fn can_trigger(&self) -> bool {
        !self.job_type.eq_ignore_ascii_case("Seeker")
    }
}

fn counts(o: &Value) -> Vec<(String, i64)> {
    o.as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_i64().or_else(|| v.as_str()?.parse().ok())?))).collect()).unwrap_or_default()
}

fn health(list: &[Value]) -> Vec<ClientHealth> {
    list.iter()
        .map(|h| ClientHealth {
            name: h.s("name").or_else(|| h.s("clientName")).unwrap_or_default(),
            kind: h.s("type").or_else(|| h.s("clientTypeName")),
            healthy: h.b("isHealthy").unwrap_or(false),
            error: h.s("errorMessage"),
        })
        .collect()
}

pub async fn stats(api: &Api, hours: i64) -> Result<CleanupStats> {
    let o = api.get(&format!("/v2/stats?hours={hours}")).await?;
    let (ev, st, rm, jobs, hl) = (o.o("events"), o.o("strikes"), o.o("removals"), o.o("jobs"), o.o("health"));
    Ok(CleanupStats {
        hours: o.i("timeframeHours").unwrap_or(hours),
        events: ev.i("total").unwrap_or(0),
        events_by_severity: counts(ev.o("bySeverity")),
        strikes: st.i("total").unwrap_or(0),
        strikes_by_type: counts(st.o("byType")),
        recovered: st.i("recovered").unwrap_or(0),
        removals: rm.i("total").unwrap_or(0),
        removals_by_reason: counts(rm.o("byReason")),
        job_runs: jobs.i("total").unwrap_or(0),
        jobs_completed: jobs.i("completed").unwrap_or(0),
        jobs_failed: jobs.i("failed").unwrap_or(0),
        download_clients: health(hl.a("downloadClients")),
        arr_instances: health(hl.a("arrInstances")),
    })
}

pub async fn events(api: &Api, page: i64, page_size: i64) -> Result<(Vec<CleanupEvent>, i64)> {
    let o = api.get(&format!("/events?page={page}&pageSize={page_size}")).await?;
    let items: Vec<CleanupEvent> = o
        .a("items")
        .iter()
        .map(|e| CleanupEvent {
            id: e.s("id").unwrap_or_default(),
            time: fmt::instant(e.s("timestamp").as_deref()),
            kind: e.s("eventType").unwrap_or_default(),
            message: e.s("message").unwrap_or_default(),
            severity: e.s("severity").unwrap_or_default(),
        })
        .collect();
    let total = o.i("totalCount").unwrap_or(items.len() as i64);
    Ok((items, total))
}

pub async fn recent_strikes(api: &Api, count: i64) -> Result<Vec<Strike>> {
    Ok(api
        .get(&format!("/strikes/recent?count={count}"))
        .await?
        .items()
        .iter()
        .map(|s| Strike {
            id: s.s("id").unwrap_or_default(),
            kind: s.s("type").unwrap_or_default(),
            time: fmt::instant(s.s("createdAt").as_deref()),
            title: s.s("title").unwrap_or_default(),
            dry_run: s.b("isDryRun").unwrap_or(false),
        })
        .collect())
}

pub async fn jobs(api: &Api) -> Result<Vec<CleanupJob>> {
    Ok(api
        .get("/jobs")
        .await?
        .items()
        .iter()
        .map(|j| CleanupJob {
            job_type: j.s("jobType").or_else(|| j.s("name")).unwrap_or_default(),
            name: j.s("name").or_else(|| j.s("jobType")).unwrap_or_default(),
            status: j.s("status").unwrap_or_default(),
            schedule: j.s("schedule"),
            next: fmt::instant(j.s("nextRunTime").as_deref()),
            previous: fmt::instant(j.s("previousRunTime").as_deref()),
        })
        .collect())
}

/// Runs a job once now (POST /api/jobs/{type}/trigger, no body).
pub async fn trigger(api: &Api, job_type: &str) -> Result<()> {
    api.post_empty(&format!("/jobs/{job_type}/trigger")).await?;
    Ok(())
}

/// Download client health as Cleanuparr sees it.
pub async fn client_health(api: &Api) -> Result<Vec<ClientHealth>> {
    Ok(health(api.get("/health").await?.items()))
}
