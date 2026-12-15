// SPDX-License-Identifier: GPL-3.0-only
//! arrctrl:// links from other apps (DeepLink.kt, OpenLinkScreen.kt):
//! - arrctrl://movie?tmdb=<id> opens the movie in Radarr, or Add movie looked up by that TMDB id.
//! - arrctrl://series?tvdb=<id>&tmdb=<id> opens the series in Sonarr, or Add series.
//!
//! Everything else is ignored: other hosts, paths, user info, ports, fragments, unknown or repeated
//! parameters, and ids that aren't plain positive numbers. A link only opens a screen (after the app
//! lock); it never adds, searches or changes anything by itself.

use adw::prelude::*;

use crate::api::{Api, J};
use crate::data::servers::{self, Server, ServiceType};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

/// The target for a valid link ("link/movie/<tmdb>" or "link/series/<tvdb>/<tmdb>"), or None.
pub fn parse(uri: &str) -> Option<String> {
    let u = url::Url::parse(uri).ok()?;
    if !u.scheme().eq_ignore_ascii_case("arrctrl") || u.cannot_be_a_base() {
        return None;
    }
    if !u.username().is_empty() || u.password().is_some() || u.port().is_some() || u.fragment().is_some() {
        return None;
    }
    if !u.path().is_empty() && u.path() != "/" {
        return None;
    }
    let host = u.host_str()?.to_lowercase();
    let pairs: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    // The id, 0 when given empty, None when invalid or repeated.
    let id = |name: &str| -> Option<i64> {
        let vals: Vec<&String> = pairs.iter().filter(|(k, _)| k == name).map(|(_, v)| v).collect();
        if vals.len() != 1 {
            return None;
        }
        let v = vals[0];
        if v.is_empty() {
            return Some(0);
        }
        let ok = v.len() <= 10 && v.chars().all(|c| c.is_ascii_digit()) && !v.starts_with('0');
        v.parse::<i64>().ok().filter(|n| ok && *n <= i32::MAX as i64)
    };
    let names: std::collections::BTreeSet<&str> = pairs.iter().map(|(k, _)| k.as_str()).collect();
    match host.as_str() {
        "movie" => {
            if names != ["tmdb"].into_iter().collect() {
                return None;
            }
            id("tmdb").filter(|n| *n > 0).map(|n| format!("link/movie/{n}"))
        }
        "series" => {
            if names.is_empty() || !names.iter().all(|n| *n == "tvdb" || *n == "tmdb") {
                return None;
            }
            let tvdb = if names.contains("tvdb") { id("tvdb")? } else { 0 };
            let tmdb = if names.contains("tmdb") { id("tmdb")? } else { 0 };
            if tvdb == 0 && tmdb == 0 { None } else { Some(format!("link/series/{tvdb}/{tmdb}")) }
        }
        _ => None,
    }
}

async fn find(s: Server, movie: bool, tmdb: i64, tvdb: i64) -> anyhow::Result<Option<i64>> {
    let api = Api::new(&s);
    if movie {
        return Ok(api.get(&format!("/movie?tmdbId={tmdb}")).await?.items().first().and_then(|m| m.i("id")));
    }
    if tvdb > 0 {
        if let Some(id) = api.get(&format!("/series?tvdbId={tvdb}")).await?.items().first().and_then(|m| m.i("id")) {
            return Ok(Some(id));
        }
    }
    if tmdb > 0 {
        // Sonarr has no filter for TMDB ids, so the whole list.
        return Ok(api.get("/series").await?.items().iter().find(|m| m.i("tmdbId") == Some(tmdb)).and_then(|m| m.i("id")));
    }
    Ok(None)
}

pub fn open(win: &Window, kind: &str, tmdb: i64, tvdb: i64) {
    let movie = kind == "movie";
    let stype = if movie { ServiceType::Radarr } else { ServiceType::Sonarr };
    let list = servers::of_type(stype);
    let body = widgets::column();
    let (page, _) = widgets::page(if movie { t("Opening movie") } else { t("Opening series") }, &widgets::scroll(&body));
    win.push(&page);
    if list.is_empty() {
        let w = win.clone();
        body.append(&widgets::empty_with_button("network-offline-symbolic", &f("No {a0} server yet", &[("a0", &stype.label())]), None, &f("Add {a0}", &[("a0", &stype.label())]), move || {
            w.pop();
            crate::ui::server_edit::open_new(&w, stype, Default::default());
        }));
        return;
    }
    body.append(&widgets::loading());
    let term = if movie { format!("tmdb:{tmdb}") } else if tvdb > 0 { format!("tvdb:{tvdb}") } else { format!("tmdb:{tmdb}") };
    let add = {
        let (w, term) = (win.clone(), term.clone());
        move |s: &Server| {
            // Replaces this screen, so back goes to where you were before the link.
            w.pop();
            if movie { crate::ui::movies::open_add(&w, &s.id, Some(term.clone())) } else { crate::ui::series::open_add(&w, &s.id, Some(term.clone())) }
        }
    };
    let w = win.clone();
    rt::spawn_local(async move {
        let mut failure = None;
        for s in &list {
            match rt::run(find(s.clone(), movie, tmdb, tvdb)).await {
                Ok(Some(id)) => {
                    w.pop();
                    if movie { crate::ui::movies::open_movie(&w, &s.id, id) } else { crate::ui::series::open_series(&w, &s.id, id) }
                    return;
                }
                Ok(None) => {}
                Err(e) => failure = Some((s.clone(), e)),
            }
        }
        while let Some(c) = body.first_child() {
            body.remove(&c);
            crate::ui::release::removed(&c);
        }
        match (failure, list.len()) {
            // Every server failed: say why instead of offering to add something that may already be there.
            (Some((s, e)), 1) => body.append(&widgets::empty("dialog-error-symbolic", &s.display_name(), Some(&crate::ui::util::humanize(&e)))),
            (_, 1) => add(&list[0]),
            _ => {
                let l = widgets::text(if movie { t("Not in any of your Radarr servers yet.") } else { t("Not in any of your Sonarr servers yet.") }, &[]);
                l.set_margin_start(20);
                l.set_margin_end(20);
                l.set_margin_top(8);
                body.append(&l);
                let g = Group::new(Some(t("Add it to")));
                for s in list {
                    let (add, s2) = (add.clone(), s.clone());
                    g.add(&widgets::nav_row(&s.display_name(), Some(&s.url), Some(s.kind.icon()), move || add(&s2)));
                }
                body.append(&g.root);
            }
        }
    });
}
