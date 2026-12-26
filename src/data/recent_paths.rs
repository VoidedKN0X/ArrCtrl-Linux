// SPDX-License-Identifier: GPL-3.0-only
//! Folders you recently moved torrents to (qBittorrent → Set location), newest first, per server
//! (RecentPaths.kt). Kept on the phone only; forgotten with "Forgot PIN?" or when the server is removed.

use std::collections::HashMap;

const MAX: usize = 8;

pub fn path() -> std::path::PathBuf {
    crate::data::prefs::dir().join("recent_paths.json")
}

fn read() -> HashMap<String, Vec<String>> {
    crate::intact::load(&path())
}

fn write(m: &HashMap<String, Vec<String>>) {
    if let Ok(j) = serde_json::to_vec_pretty(m) {
        let _ = crate::intact::write(&path(), &j);
    }
}

pub fn get(server_id: &str) -> Vec<String> {
    read().remove(server_id).unwrap_or_default()
}

pub fn add(server_id: &str, folder: &str) {
    let p = folder.trim();
    if p.is_empty() {
        return;
    }
    let mut m = read();
    let list = m.entry(server_id.to_string()).or_default();
    list.retain(|x| x != p);
    list.insert(0, p.to_string());
    list.truncate(MAX);
    write(&m);
}

pub fn remove(server_id: &str, folder: &str) {
    let mut m = read();
    if let Some(list) = m.get_mut(server_id) {
        list.retain(|x| x != folder);
    }
    write(&m);
}

pub fn prune_one(server_id: &str) {
    let mut m = read();
    if m.remove(server_id).is_some() {
        write(&m);
    }
}
