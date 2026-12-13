// SPDX-License-Identifier: GPL-3.0-only
//! System health of every server (HealthScreen.kt checkHealth, ProwlarrApi.kt arrHealth/arrDiskSpace):
//! the *arr apps' own health checks and disks, Bazarr's health, autobrr's IRC networks, Cleanuparr's
//! download clients, and whether qBittorrent answers.

use serde_json::Value;

use crate::api::test::{self, TestResult, classify};
use crate::api::{Api, J};
use crate::data::servers::{Server, ServiceType};
use crate::i18n::f;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Notice,
}

/// One problem from any service, in a common shape.
#[derive(Clone, Debug)]
pub struct HealthProblem {
    pub severity: Severity,
    pub message: String,
    pub source: Option<String>,
    pub wiki_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiskSpace {
    pub path: String,
    pub label: Option<String>,
    pub free: i64,
    pub total: i64,
}

impl DiskSpace {
    pub fn free_fraction(&self) -> f64 {
        if self.total <= 0 { 1.0 } else { self.free as f64 / self.total as f64 }
    }
    /// Less than `percent` % free.
    pub fn is_low(&self, percent: u32) -> bool {
        self.total > 0 && self.free_fraction() * 100.0 < percent as f64
    }
}

/// What one server reported: its problems and (Radarr, Sonarr, Lidarr) its disks. `failure` when it
/// couldn't be reached.
#[derive(Clone, Debug)]
pub struct ServerHealth {
    pub server: Server,
    pub failure: Option<TestResult>,
    pub problems: Vec<HealthProblem>,
    pub disks: Vec<DiskSpace>,
}

impl ServerHealth {
    pub fn low_disks(&self, percent: u32) -> Vec<&DiskSpace> {
        self.disks.iter().filter(|d| d.is_low(percent)).collect()
    }
    /// Problems worth counting: failures, errors and warnings, and low disks.
    pub fn problem_count(&self, percent: u32) -> usize {
        self.problems.iter().filter(|p| p.severity != Severity::Notice).count() + self.low_disks(percent).len() + usize::from(self.failure.is_some())
    }
}

fn severity(t: &str) -> Severity {
    match t.to_lowercase().as_str() {
        "error" => Severity::Error,
        "warning" => Severity::Warning,
        _ => Severity::Notice,
    }
}

fn data(v: &Value) -> &[Value] {
    match v.get("data") {
        Some(d) => d.items(),
        None => v.items(),
    }
}

async fn arr_disks(api: &Api) -> Vec<DiskSpace> {
    api.get("/diskspace")
        .await
        .map(|v| v.items().iter().filter_map(|o| Some(DiskSpace { path: o.s("path")?, label: o.s("label"), free: o.i("freeSpace").unwrap_or(0), total: o.i("totalSpace").unwrap_or(0) })).collect())
        .unwrap_or_default()
}

async fn check_one(s: Server) -> ServerHealth {
    let api = Api::new(&s);
    let r: anyhow::Result<ServerHealth> = async {
        let mut h = ServerHealth { server: s.clone(), failure: None, problems: vec![], disks: vec![] };
        match s.kind {
            ServiceType::Radarr | ServiceType::Sonarr | ServiceType::Lidarr | ServiceType::Prowlarr => {
                let (issues, disks) = tokio::join!(api.get("/health"), async { if s.kind == ServiceType::Prowlarr { vec![] } else { arr_disks(&api).await } });
                for o in issues?.items() {
                    let t = o.s("type").unwrap_or_else(|| "warning".into());
                    if t != "ok" {
                        h.problems.push(HealthProblem { severity: severity(&t), message: o.s("message").unwrap_or_default(), source: o.s("source"), wiki_url: o.s("wikiUrl") });
                    }
                }
                h.disks = disks;
            }
            ServiceType::Bazarr => {
                let v = api.get("/system/health").await?;
                for o in data(&v) {
                    h.problems.push(HealthProblem { severity: Severity::Warning, message: o.s("issue").unwrap_or_default(), source: o.s("object"), wiki_url: None });
                }
            }
            ServiceType::Autobrr => {
                for n in api.get("/irc").await?.items().iter().filter(|n| n.b("enabled").unwrap_or(false)) {
                    let name = n.s("name").unwrap_or_default();
                    let p = |sev, message| HealthProblem { severity: sev, message, source: None, wiki_url: None };
                    if !n.b("connected").unwrap_or(false) {
                        h.problems.push(p(Severity::Error, f("IRC network {a0} is disconnected", &[("a0", &name)])));
                    } else if !n.b("healthy").unwrap_or(false) {
                        h.problems.push(p(Severity::Warning, f("IRC network {a0} is unhealthy", &[("a0", &name)])));
                    }
                    for c in n.a("channels").iter().filter(|c| c.b("enabled").unwrap_or(false) && !c.b("monitoring").unwrap_or(false)) {
                        h.problems.push(p(Severity::Warning, f("Not monitoring {a0} on {a1}", &[("a0", &c.s("name").unwrap_or_default()), ("a1", &name)])));
                    }
                }
            }
            ServiceType::Cleanuparr => {
                for c in api.get("/health").await?.items().iter().filter(|c| !c.b("isHealthy").unwrap_or(false)) {
                    h.problems.push(HealthProblem {
                        severity: Severity::Error,
                        message: c.s("errorMessage").unwrap_or_else(|| crate::i18n::t("Can't reach this client").into()),
                        source: c.s("name").or_else(|| c.s("clientName")),
                        wiki_url: None,
                    });
                }
            }
            ServiceType::Qbittorrent => {
                let r = test::run(s.clone(), false).await;
                h.failure = (!r.is_ok()).then_some(r);
            }
        }
        Ok(h)
    }
    .await;
    r.unwrap_or_else(|e| ServerHealth { server: s, failure: Some(classify(&e)), problems: vec![], disks: vec![] })
}

/// Asks every server about its health, all at once (on Tokio). `disk_warn_percent` is the System
/// health threshold; use [ServerHealth::low_disks] with it.
pub async fn check_health(servers: Vec<Server>, disk_warn_percent: u32) -> Vec<ServerHealth> {
    let _ = disk_warn_percent;
    futures_util::future::join_all(servers.into_iter().map(check_one)).await
}
