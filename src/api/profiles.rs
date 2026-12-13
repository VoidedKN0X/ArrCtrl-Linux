// SPDX-License-Identifier: GPL-3.0-only
//! Quality profiles and custom formats of Radarr, Sonarr and Lidarr (ArrProfilesApi.kt, ProfileEdits.kt).
//! Resources stay the server's own JSON and are changed field by field, so everything the app doesn't
//! show goes back untouched.

use anyhow::Result;
use serde_json::{Value, json};

use crate::api::{Api, ApiError, Body, J};
use crate::data::servers::ServiceType;

pub const TYPES: [ServiceType; 3] = [ServiceType::Radarr, ServiceType::Sonarr, ServiceType::Lidarr];

/// The server refused a change and said why (its validation messages).
#[derive(Debug)]
pub struct ServerRefused(pub Vec<String>);
impl std::fmt::Display for ServerRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.join("\n"))
    }
}
impl std::error::Error for ServerRefused {}

fn by_name(mut v: Vec<Value>) -> Vec<Value> {
    v.sort_by_key(|o| o.s("name").unwrap_or_default().to_lowercase());
    v
}

pub async fn quality_profiles(api: &Api) -> Result<Vec<Value>> {
    Ok(by_name(api.get("/qualityprofile").await?.items().to_vec()))
}

pub async fn custom_formats(api: &Api) -> Result<Vec<Value>> {
    Ok(by_name(api.get("/customformat").await?.items().to_vec()))
}

pub async fn custom_format_schema(api: &Api) -> Result<Vec<Value>> {
    Ok(api.get("/customformat/schema").await?.items().to_vec())
}

/// Sends a change; a 400 with validation messages becomes [ServerRefused].
async fn write(api: &Api, method: reqwest::Method, path: &str, body: &Value) -> Result<Value> {
    match api.send(method, path, Body::Json(body.clone()), false).await {
        Ok(v) => Ok(if v.is_object() { v } else { body.clone() }),
        Err(e) => {
            if let Some(a) = e.downcast_ref::<ApiError>() {
                let json: Value = serde_json::from_str(&a.body).unwrap_or(Value::Null);
                let reasons: Vec<String> = match &json {
                    Value::Array(l) => l.iter().filter_map(|o| o.s("errorMessage")).collect(),
                    Value::Object(_) => json.s("message").or_else(|| json.s("errorMessage")).into_iter().collect(),
                    _ => vec![],
                };
                if a.status == 400 && !reasons.is_empty() {
                    return Err(ServerRefused(reasons.into_iter().take(5).collect()).into());
                }
            }
            Err(e)
        }
    }
}

pub async fn save_quality_profile(api: &Api, profile: &Value) -> Result<Value> {
    let id = profile.i("id").ok_or_else(|| anyhow::anyhow!("profile without an id"))?;
    write(api, reqwest::Method::PUT, &format!("/qualityprofile/{id}"), profile).await
}

/// PUT for an existing format, POST for a new one.
pub async fn save_custom_format(api: &Api, format: &Value) -> Result<Value> {
    match format.i("id").filter(|i| *i > 0) {
        Some(id) => write(api, reqwest::Method::PUT, &format!("/customformat/{id}"), format).await,
        None => write(api, reqwest::Method::POST, "/customformat", format).await,
    }
}

pub async fn delete_custom_format(api: &Api, id: i64) -> Result<()> {
    api.delete(&format!("/customformat/{id}")).await?;
    Ok(())
}

// ---------------------------------------------------------------- edits

/// One row of a quality profile: a quality, or a group that counts as one.
#[derive(Clone, Debug, PartialEq)]
pub struct QualityRow {
    /// Position in "items" (lowest quality first, as the server keeps it).
    pub index: usize,
    pub name: String,
    pub allowed: bool,
    /// What "cutoff" holds when this row is the one to upgrade until.
    pub cutoff_id: i64,
    pub members: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormatScore {
    pub format_id: i64,
    pub name: String,
    pub score: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileProblem {
    NameBlank,
    NothingAllowed,
    CutoffNotAllowed,
}

pub fn set(v: &mut Value, key: &str, value: Value) {
    if let Value::Object(m) = v {
        m.insert(key.into(), value);
    }
}

pub fn quality_rows(profile: &Value) -> Vec<QualityRow> {
    profile
        .a("items")
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            let members: Vec<String> = o.a("items").iter().filter_map(|m| m.o("quality").s("name")).collect();
            if !o.a("items").is_empty() {
                Some(QualityRow { index: i, name: o.s("name").unwrap_or_else(|| members.join(" / ")), allowed: o.b("allowed").unwrap_or(false), cutoff_id: o.i("id")?, members })
            } else {
                let q = o.o("quality");
                Some(QualityRow { index: i, name: q.s("name")?, allowed: o.b("allowed").unwrap_or(false), cutoff_id: q.i("id")?, members: vec![] })
            }
        })
        .collect()
}

/// Allows or disallows the row at `index`; the qualities inside a group follow the group.
pub fn set_allowed(profile: &mut Value, index: usize, allowed: bool) {
    if let Some(item) = profile.get_mut("items").and_then(|i| i.get_mut(index)) {
        set(item, "allowed", json!(allowed));
        if let Some(Value::Array(inner)) = item.get_mut("items") {
            for el in inner.iter_mut() {
                set(el, "allowed", json!(allowed));
            }
        }
    }
}

pub fn format_scores(profile: &Value) -> Vec<FormatScore> {
    profile.a("formatItems").iter().filter_map(|o| Some(FormatScore { format_id: o.i("format")?, name: o.s("name").unwrap_or_default(), score: o.i("score").unwrap_or(0) })).collect()
}

pub fn set_format_score(profile: &mut Value, format_id: i64, score: i64) {
    if let Some(Value::Array(l)) = profile.get_mut("formatItems") {
        for el in l.iter_mut().filter(|e| e.i("format") == Some(format_id)) {
            set(el, "score", json!(score));
        }
    }
}

/// What the server would refuse, checked before sending.
pub fn problem(profile: &Value) -> Option<ProfileProblem> {
    let rows = quality_rows(profile);
    if profile.s("name").is_none_or(|n| n.trim().is_empty()) {
        Some(ProfileProblem::NameBlank)
    } else if !rows.iter().any(|r| r.allowed) {
        Some(ProfileProblem::NothingAllowed)
    } else if !rows.iter().any(|r| r.allowed && Some(r.cutoff_id) == profile.i("cutoff")) {
        Some(ProfileProblem::CutoffNotAllowed)
    } else {
        None
    }
}

pub fn new_format() -> Value {
    json!({ "name": "", "includeCustomFormatWhenRenaming": false, "specifications": [] })
}

/// Adds a condition from the schema, named after its kind until renamed.
pub fn add_spec(format: &mut Value, schema: &Value) {
    let mut spec = schema.clone();
    if let Value::Object(m) = &mut spec {
        m.remove("presets");
        m.remove("id");
    }
    let name = schema.s("name").or_else(|| schema.s("implementationName")).or_else(|| schema.s("implementation")).unwrap_or_default();
    set(&mut spec, "name", json!(name));
    match format.get_mut("specifications") {
        Some(Value::Array(l)) => l.push(spec),
        _ => set(format, "specifications", json!([spec])),
    }
}

pub fn remove_spec(format: &mut Value, index: usize) {
    if let Some(Value::Array(l)) = format.get_mut("specifications") {
        if index < l.len() {
            l.remove(index);
        }
    }
}

pub fn set_field(spec: &mut Value, field: &str, value: Value) {
    if let Some(Value::Array(l)) = spec.get_mut("fields") {
        for el in l.iter_mut().filter(|e| e.s("name").as_deref() == Some(field)) {
            set(el, "value", value.clone());
        }
    }
}

/// A typed number for a "number" field: whole numbers stay whole unless the field is a decimal one.
pub fn number(text: &str, is_float: bool) -> Option<Value> {
    let t = text.trim().replace(',', ".");
    if t.is_empty() {
        return None;
    }
    if !is_float {
        if let Ok(n) = t.parse::<i64>() {
            return Some(json!(n));
        }
    }
    t.parse::<f64>().ok().filter(|f| f.is_finite()).map(|f| json!(f))
}
