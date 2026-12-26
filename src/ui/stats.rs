// SPDX-License-Identifier: GPL-3.0-only
//! Statistics (StatsScreen.kt): the size and state of every library and download client, added up
//! from what the servers already report. Nothing is stored.

use adw::prelude::*;
use serde_json::Value;

use crate::api::test::{TestResult, classify};
use crate::api::{Api, J};
use crate::data::servers::{self, Server, ServiceType};
use crate::fmt;
use crate::i18n::{f, t};
use crate::ui::widgets::{self as w, Loader};
use crate::ui::window::Window;

/// The numbers of one server, or why they couldn't be read. `bytes` is what its library takes on disk.
struct ServerStats {
    server: Server,
    stats: Vec<(&'static str, String)>,
    note: Option<String>,
    bytes: i64,
    failure: Option<TestResult>,
}

/// A whole number with the phone's thousands separator.
fn n(v: i64) -> String {
    let sep = match crate::i18n::language() {
        "nl" | "de" => ".",
        "fr" => "\u{202f}",
        _ => ",",
    };
    let s = v.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push_str(sep);
        }
        out.push(c);
    }
    if v < 0 { format!("-{out}") } else { out }
}

fn size(o: &Value) -> i64 {
    o.i("sizeOnDisk").or_else(|| o.o("statistics").i("sizeOnDisk")).unwrap_or(0)
}

/// qBittorrent GET; on 403 (session expired or never started) signs in once and tries again.
async fn qbit_get(api: &Api, path: &str) -> anyhow::Result<Value> {
    let api = &api.live()?;
    let s = api.server();
    match api.get(path).await {
        Err(e) if s.uses_login() && e.downcast_ref::<crate::api::ApiError>().is_some_and(|a| a.status == 403) => {
            let text = api.post_form("/auth/login", &[("username", &s.username), ("password", &s.password)]).await.map_err(crate::api::only_asked)?;
            anyhow::ensure!(!text.trim().to_lowercase().starts_with("fails"), crate::api::ApiError { status: 401, message: "Login failed".into(), body: String::new() });
            api.get(path).await
        }
        r => r,
    }
}

async fn stats_for(s: Server) -> Option<ServerStats> {
    let api = Api::new(&s);
    let r: anyhow::Result<Option<ServerStats>> = async {
        let s = &s;
        Ok(Some(match s.kind {
            ServiceType::Radarr => {
                let v = api.get("/movie").await?;
                let m = v.items();
                let bytes: i64 = m.iter().map(size).sum();
                let has = |o: &Value| o.b("hasFile").unwrap_or(false);
                let mon = |o: &Value| o.b("monitored").unwrap_or(false);
                ServerStats {
                    server: s.clone(),
                    stats: vec![
                        ("Movies", n(m.len() as i64)),
                        ("Downloaded", n(m.iter().filter(|o| has(o)).count() as i64)),
                        ("Missing", n(m.iter().filter(|o| mon(o) && !has(o) && o.b("isAvailable").unwrap_or(false)).count() as i64)),
                        ("On disk", fmt::bytes(bytes)),
                    ],
                    note: Some(f("{a0} monitored, {a1} not monitored. Missing counts monitored movies that are out but have no file.", &[("a0", &n(m.iter().filter(|o| mon(o)).count() as i64)), ("a1", &n(m.iter().filter(|o| !mon(o)).count() as i64))])),
                    bytes,
                    failure: None,
                }
            }
            ServiceType::Sonarr => {
                let v = api.get("/series").await?;
                let l = v.items();
                let bytes: i64 = l.iter().map(size).sum();
                let st = |o: &Value, k: &str| o.o("statistics").i(k).unwrap_or(0);
                let ended = |o: &Value| o.b("ended").unwrap_or(o.s("status").as_deref() == Some("ended"));
                ServerStats {
                    server: s.clone(),
                    stats: vec![
                        ("Series", n(l.len() as i64)),
                        ("Episodes on disk", n(l.iter().map(|o| st(o, "episodeFileCount")).sum())),
                        // Episodes Sonarr expects (aired and monitored) that have no file yet.
                        ("Missing", n(l.iter().map(|o| (st(o, "episodeCount") - st(o, "episodeFileCount")).max(0)).sum())),
                        ("On disk", fmt::bytes(bytes)),
                    ],
                    note: Some(f(
                        "{a0} continuing, {a1} ended, {a2} monitored. Missing counts aired, monitored episodes without a file.",
                        &[
                            ("a0", &n(l.iter().filter(|o| !ended(o)).count() as i64)),
                            ("a1", &n(l.iter().filter(|o| ended(o)).count() as i64)),
                            ("a2", &n(l.iter().filter(|o| o.b("monitored").unwrap_or(false)).count() as i64)),
                        ],
                    )),
                    bytes,
                    failure: None,
                }
            }
            ServiceType::Lidarr => {
                let v = api.get("/artist").await?;
                let l = v.items();
                let st = |o: &Value, k: &str| o.o("statistics").i(k).unwrap_or(0);
                let bytes: i64 = l.iter().map(|o| st(o, "sizeOnDisk")).sum();
                ServerStats {
                    server: s.clone(),
                    stats: vec![
                        ("Artists", n(l.len() as i64)),
                        ("Albums", n(l.iter().map(|o| st(o, "albumCount")).sum())),
                        ("Tracks on disk", n(l.iter().map(|o| st(o, "trackFileCount")).sum())),
                        ("On disk", fmt::bytes(bytes)),
                    ],
                    note: Some(f(
                        "{a0} monitored. {a1} tracks of monitored albums have no file.",
                        &[("a0", &n(l.iter().filter(|o| o.b("monitored").unwrap_or(false)).count() as i64)), ("a1", &n(l.iter().map(|o| (st(o, "trackCount") - st(o, "trackFileCount")).max(0)).sum()))],
                    )),
                    bytes,
                    failure: None,
                }
            }
            ServiceType::Qbittorrent => {
                let main = qbit_get(&api, "/sync/maindata?rid=0").await?;
                let torrents: Vec<&Value> = main.o("torrents").as_object().map(|m| m.values().collect()).unwrap_or_default();
                let st = main.o("server_state");
                ServerStats {
                    server: s.clone(),
                    stats: vec![
                        ("Torrents", n(torrents.len() as i64)),
                        ("Size of all torrents", fmt::bytes(torrents.iter().map(|o| o.i("size").or_else(|| o.i("total_size")).unwrap_or(0)).sum())),
                        ("Downloaded, all time", fmt::bytes(st.i("alltime_dl").unwrap_or(0))),
                        ("Uploaded, all time", fmt::bytes(st.i("alltime_ul").unwrap_or(0))),
                    ],
                    note: Some(f(
                        "All-time ratio {a0}. {a1} torrents are complete.",
                        &[("a0", &fmt::ratio(st.f("global_ratio"))), ("a1", &n(torrents.iter().filter(|o| o.f("progress").unwrap_or(0.0) >= 1.0).count() as i64))],
                    )),
                    bytes: 0,
                    failure: None,
                }
            }
            ServiceType::Prowlarr => {
                let v = api.get("/indexerstats").await?;
                let l = v.a("indexers");
                let g = |o: &Value, k: &str| o.i(k).unwrap_or(0);
                let top = l.iter().max_by_key(|o| g(o, "numberOfGrabs")).filter(|o| g(o, "numberOfGrabs") > 0);
                ServerStats {
                    server: s.clone(),
                    stats: vec![
                        ("Indexers used", n(l.len() as i64)),
                        ("Searches", n(l.iter().map(|o| g(o, "numberOfQueries") + g(o, "numberOfRssQueries")).sum())),
                        ("Grabs", n(l.iter().map(|o| g(o, "numberOfGrabs")).sum())),
                        ("Failed searches", n(l.iter().map(|o| g(o, "numberOfFailedQueries")).sum())),
                    ],
                    note: top.map(|o| f("Most grabs: {a0} ({a1}). Prowlarr counts these over the period it keeps history for.", &[("a0", &o.s("indexerName").unwrap_or_default()), ("a1", &n(g(o, "numberOfGrabs")))])),
                    bytes: 0,
                    failure: None,
                }
            }
            // Bazarr, autobrr and Cleanuparr have their own pages with their own numbers.
            _ => return Ok(None),
        }))
    }
    .await;
    r.unwrap_or_else(|e| Some(ServerStats { server: s, stats: vec![], note: None, bytes: 0, failure: Some(classify(&e)) }))
}

/// A number tile (StatTile): no box since Pulse, the value (titleLarge) over a small muted label.
fn tile(label: &str, value: &str) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    b.add_css_class("stat-tile");
    b.set_hexpand(true);
    b.append(&gtk::Label::builder().label(value).xalign(0.0).css_classes(["stat-value"]).build());
    b.append(&gtk::Label::builder().label(label).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["stat-label"]).build());
    b
}

fn tiles(items: &[(String, String)]) -> gtk::Grid {
    // Two tiles a row, so the numbers stay readable on a narrow phone.
    let g = gtk::Grid::builder().column_spacing(8).row_spacing(8).column_homogeneous(true).margin_start(20).margin_end(20).margin_top(6).build();
    for (i, (l, v)) in items.iter().enumerate() {
        g.attach(&tile(l, v), (i % 2) as i32, (i / 2) as i32, 1, 1);
    }
    g
}

pub fn open(win: &Window) {
    let list = servers::all();
    let loader = Loader::new(
        move || {
            let list = list.clone();
            async move { Ok(futures_util::future::join_all(list.into_iter().map(stats_for)).await.into_iter().flatten().collect::<Vec<_>>()) }
        },
        move |results: Vec<ServerStats>| {
            if results.is_empty() {
                return w::empty("dialog-information-symbolic", t("Nothing to count yet"), Some(t("Statistics are shown for Radarr, Sonarr, Lidarr, qBittorrent and Prowlarr. Add one under your profile picture."))).upcast();
            }
            let col = w::column();
            let libraries: Vec<&ServerStats> = results.iter().filter(|r| r.failure.is_none() && r.server.kind.is_media_arr()).collect();
            if libraries.len() > 1 {
                col.append(&tiles(&[
                    (t("On disk, all libraries").into(), fmt::bytes(libraries.iter().map(|r| r.bytes).sum())),
                    (t("Libraries").into(), n(libraries.len() as i64)),
                ]));
            }
            for r in &results {
                if let Some(e) = &r.failure {
                    col.append(&crate::ui::health::server_error(&r.server, e));
                    continue;
                }
                let head = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                head.set_margin_start(18);
                head.set_margin_top(18);
                head.append(&gtk::Image::from_icon_name(r.server.kind.icon()));
                head.append(&gtk::Label::builder().label(r.server.display_name()).css_classes(["heading"]).build());
                col.append(&head);
                let items: Vec<(String, String)> = r.stats.iter().map(|(l, v)| (t(l).to_string(), v.clone())).collect();
                col.append(&tiles(&items));
                if let Some(note) = &r.note {
                    let l = w::text(note, &["dim-label", "caption"]);
                    l.set_margin_start(18);
                    l.set_margin_end(18);
                    l.set_margin_top(6);
                    col.append(&l);
                }
            }
            w::scroll(&col).upcast()
        },
    );
    let (page, header) = w::page(t("Statistics"), &loader.stack);
    let l = loader.clone();
    header.pack_end(&w::icon_button("view-refresh-symbolic", t("Retry"), move |_| l.reload()));
    let l = loader.clone();
    servers::watch(&loader.stack, move || l.reload());
    win.push(&page);
}
