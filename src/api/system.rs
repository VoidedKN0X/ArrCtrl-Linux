// SPDX-License-Identifier: GPL-3.0-only
//! The system pages Radarr, Sonarr, Lidarr and Prowlarr share (ArrSystemApi.kt): backups, updates,
//! logs, status and host config, and the Backup and ApplicationUpdate commands.

use anyhow::Result;
use serde_json::json;

use crate::api::{Api, J};
use crate::data::servers::ServiceType;
use crate::fmt;

pub const TYPES: [ServiceType; 4] = [ServiceType::Radarr, ServiceType::Sonarr, ServiceType::Lidarr, ServiceType::Prowlarr];

#[derive(Clone, Debug)]
pub struct ServerBackup {
    pub id: i64,
    pub name: String,
    /// scheduled, manual or update.
    pub kind: String,
    pub size: i64,
    pub time: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct ServerUpdate {
    pub version: String,
    pub release_date: Option<i64>,
    pub installed: bool,
    pub installable: bool,
    pub latest: bool,
    pub added: Vec<String>,
    pub fixed: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ServerVersion {
    pub version: Option<String>,
    pub branch: Option<String>,
    pub is_docker: bool,
    pub update_mechanism: Option<String>,
    pub update_message: Option<String>,
}

impl ServerVersion {
    /// The server can install an update itself when asked.
    pub fn can_install(&self) -> bool {
        !self.is_docker && matches!(self.update_mechanism.as_deref(), Some("builtIn") | Some("script"))
    }
}

#[derive(Clone, Debug)]
pub struct ServerLogEntry {
    pub id: i64,
    pub time: Option<i64>,
    pub level: String,
    pub logger: Option<String>,
    pub message: String,
    pub exception: Option<String>,
    pub exception_type: Option<String>,
}

pub async fn backups(api: &Api) -> Result<Vec<ServerBackup>> {
    let mut v: Vec<ServerBackup> = api
        .get("/system/backup")
        .await?
        .items()
        .iter()
        .filter_map(|o| Some(ServerBackup { id: o.i("id")?, name: o.s("name").unwrap_or_default(), kind: o.s("type").unwrap_or_default(), size: o.i("size").unwrap_or(0), time: fmt::instant(o.s("time").as_deref()) }))
        .collect();
    v.sort_by_key(|b| std::cmp::Reverse(b.time.unwrap_or(0)));
    Ok(v)
}

pub async fn backup_now(api: &Api) -> Result<()> {
    api.post_json("/command", &json!({ "name": "Backup" })).await?;
    Ok(())
}

pub async fn delete_backup(api: &Api, id: i64) -> Result<()> {
    api.delete(&format!("/system/backup/{id}")).await?;
    Ok(())
}

pub async fn updates(api: &Api) -> Result<Vec<ServerUpdate>> {
    Ok(api
        .get("/update")
        .await?
        .items()
        .iter()
        .filter_map(|o| {
            let ch = o.o("changes");
            Some(ServerUpdate {
                version: o.s("version")?,
                release_date: fmt::instant(o.s("releaseDate").as_deref()),
                installed: o.b("installed").unwrap_or(false),
                installable: o.b("installable").unwrap_or(false),
                latest: o.b("latest").unwrap_or(false),
                added: ch.strs("new"),
                fixed: ch.strs("fixed"),
            })
        })
        .collect())
}

pub async fn version(api: &Api) -> Result<ServerVersion> {
    let status = api.get("/system/status").await?;
    let host = api.get("/config/host").await.unwrap_or_default();
    Ok(ServerVersion {
        version: status.s("version"),
        branch: status.s("branch").or_else(|| host.s("branch")),
        is_docker: status.b("isDocker").unwrap_or(false),
        update_mechanism: host.s("updateMechanism"),
        update_message: status.s("packageUpdateMechanismMessage"),
    })
}

pub async fn install_update(api: &Api) -> Result<()> {
    api.post_json("/command", &json!({ "name": "ApplicationUpdate" })).await?;
    Ok(())
}

/// One page of the log, newest first; `level` None for everything, or info, warn, error.
pub async fn logs(api: &Api, page: i64, level: Option<&str>) -> Result<(Vec<ServerLogEntry>, i64)> {
    let filter = level.map(|l| format!("&level={l}")).unwrap_or_default();
    let body = api.get(&format!("/log?page={page}&pageSize=50&sortKey=time&sortDirection=descending{filter}")).await?;
    let items: Vec<ServerLogEntry> = body
        .a("records")
        .iter()
        .filter_map(|o| {
            Some(ServerLogEntry {
                id: o.i("id")?,
                time: fmt::instant(o.s("time").as_deref()),
                level: o.s("level").unwrap_or_default().to_lowercase(),
                logger: o.s("logger"),
                message: o.s("message").unwrap_or_default(),
                exception: o.s("exception"),
                exception_type: o.s("exceptionType"),
            })
        })
        .collect();
    let total = body.i("totalRecords").unwrap_or(items.len() as i64);
    Ok((items, total))
}
