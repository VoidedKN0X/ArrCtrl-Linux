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

#[cfg(test)]
mod tests {
    use super::*;

    fn one(json: &str) -> Entry {
        let mut l = parse(json).expect("a list");
        assert_eq!(l.len(), 1);
        l.remove(0)
    }

    #[test]
    fn reads_names_loosely() {
        for json in [
            r#"{"arrctrl":1,"servers":[{"type":"radarr","url":"192.168.0.10:7878/","apiKey":" k1 ","name":"Films"}]}"#,
            "\u{feff}[{\"Service\":\"Radarr\",\"ADDRESS\":\"http://192.168.0.10:7878\",\"api_key\":\"k1\",\"name\":\"Films\"}]",
        ] {
            let Entry::Ok(s) = one(json) else { panic!("refused") };
            assert_eq!((s.kind.id(), s.url.as_str(), s.api_key.as_str(), s.name.as_str()), ("radarr", "http://192.168.0.10:7878", "k1", "Films"));
        }
    }

    #[test]
    fn says_what_is_wrong_and_where() {
        let l = parse(r#"[{"type":"radar","url":"http://a.lan"},{"type":"sonarr","url":"ftp://a.lan","apiKey":"k"},{"type":"sonarr","url":"a.lan"},{"type":"qbittorrent","url":"a.lan"},5]"#).unwrap();
        assert!(matches!(&l[0], Entry::Bad(1, Problem::UnknownType(t)) if t == "radar"));
        assert!(matches!(&l[1], Entry::Bad(2, Problem::BadUrl(u)) if u == "ftp://a.lan"));
        assert!(matches!(&l[2], Entry::Bad(3, Problem::MissingKey)));
        assert!(matches!(&l[3], Entry::Bad(4, Problem::MissingLogin)));
        assert!(matches!(&l[4], Entry::Bad(5, Problem::UnknownType(_))));
        for other in ["", "  ", "hello", "5", "{}", r#"{"servers":{}}"#] {
            assert!(parse(other).is_none(), "{other}");
        }
    }

    #[test]
    fn an_api_key_wins_over_a_password() {
        let Entry::Ok(s) = one(r#"[{"type":"qbittorrent","url":"a.lan","user":"alice","pass":"p","apiKey":"k"}]"#) else { panic!() };
        assert_eq!((s.username.as_str(), s.password.as_str(), s.api_key.as_str()), ("", "", "k"));
        let Entry::Ok(s) = one(r#"[{"type":"qbittorrent","url":"a.lan","user":"alice","pass":"p"}]"#) else { panic!() };
        assert_eq!((s.username.as_str(), s.password.as_str()), ("alice", "p"));
    }

    #[test]
    fn only_a_whole_fingerprint_is_trusted() {
        let fp = "AB:".repeat(31) + "AB";
        let with = |c: &str| match one(&format!(r#"[{{"type":"sonarr","url":"https://a.lan","apiKey":"k","certSha256":"{c}"}}]"#)) {
            Entry::Ok(s) => s.cert_sha256,
            _ => panic!(),
        };
        assert_eq!(with(&fp), "ab".repeat(32));
        assert_eq!(with(&fp[3..]), "");
        assert_eq!(with(&"zz".repeat(32)), "");
    }
}
