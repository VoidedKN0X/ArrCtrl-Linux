// SPDX-License-Identifier: GPL-3.0-only
//! The ArrCtrl import format (ImportFormat.kt, documented in the README):
//! `{ "arrctrl": 1, "servers": [ { "type": "radarr", "url": "…", "apiKey": "…" }, … ] }` or a bare
//! list. Field names are matched loosely ("apiKey", "api_key", "apikey").

use serde_json::Value;

use crate::data::servers::{AuthKind, Server, ServiceType, urls};

pub enum Problem {
    UnknownType(String),
    BadUrl(String),
    MissingKey,
    MissingLogin,
}

pub enum Entry {
    Ok(Server),
    /// 1-based index and the problem.
    Bad(usize, Problem),
}

/// First non-blank string among `names`, compared case-insensitively.
fn field(o: &serde_json::Map<String, Value>, names: &[&str]) -> Option<String> {
    for n in names {
        for (k, v) in o {
            if k.eq_ignore_ascii_case(n) {
                let s = match v {
                    Value::String(s) => s.clone(),
                    Value::Number(x) => x.to_string(),
                    _ => continue,
                };
                if !s.trim().is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

/// None when the text isn't ArrCtrl server settings at all.
pub fn parse(text: &str) -> Option<Vec<Entry>> {
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return None;
    }
    let root: Value = serde_json::from_str(trimmed).ok()?;
    let list = match &root {
        Value::Array(a) => a.clone(),
        Value::Object(o) => o.get("servers")?.as_array()?.clone(),
        _ => return None,
    };
    let empty = serde_json::Map::new();
    Some(
        list.iter()
            .enumerate()
            .map(|(i, el)| {
                let o = el.as_object().unwrap_or(&empty);
                let raw_type = field(o, &["type", "service", "app"]).unwrap_or_default();
                let Some(kind) = ServiceType::of(&raw_type) else { return Entry::Bad(i + 1, Problem::UnknownType(raw_type)) };
                let raw_url = field(o, &["url", "address", "host"]).unwrap_or_default();
                let Some(url) = urls::normalise(&raw_url) else { return Entry::Bad(i + 1, Problem::BadUrl(raw_url)) };
                let api_key = field(o, &["apiKey", "api_key", "apikey", "key", "token"]).unwrap_or_default().trim().to_string();
                let username = field(o, &["username", "user"]).unwrap_or_default();
                let password = field(o, &["password", "pass"]).unwrap_or_default();
                if kind.auth() == AuthKind::ApiKey && api_key.is_empty() {
                    return Entry::Bad(i + 1, Problem::MissingKey);
                }
                if kind.auth() == AuthKind::Qbittorrent && api_key.is_empty() && username.is_empty() {
                    return Entry::Bad(i + 1, Problem::MissingLogin);
                }
                let cert = field(o, &["certSha256", "cert_sha256", "fingerprint"]).unwrap_or_default().replace([':', ' '], "").to_lowercase();
                let cert = if cert.len() == 64 && cert.chars().all(|c| c.is_ascii_hexdigit()) { cert } else { String::new() };
                let mut s = Server::new(kind);
                s.name = field(o, &["name"]).unwrap_or_default();
                s.url = url;
                s.username = if api_key.is_empty() { username } else { String::new() };
                s.password = if api_key.is_empty() { password } else { String::new() };
                s.api_key = api_key;
                s.cert_sha256 = cert;
                Entry::Ok(s)
            })
            .collect(),
    )
}
