// SPDX-License-Identifier: GPL-3.0-only
//! Add movie (AddMovieScreen.kt): look a movie up by title, IMDb or TMDB id, then choose its
//! profile, folder, monitoring, availability and tags.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::api::Api;
use crate::api::arr::{self, Profile, RootFolder, Tag};
use crate::api::radarr::{self, LookupMovie};
use crate::data::servers::{self, Server};
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets as w;
use crate::ui::window::Window;

use super::page::{availability_label, tags_picker};

const MONITOR: [&str; 3] = ["movieOnly", "movieAndCollection", "none"];

fn monitor_label(v: &str) -> &'static str {
    match v {
        "movieAndCollection" => t("Movie and its collection"),
        "none" => t("None"),
        _ => t("Movie only"),
    }
}

fn title_year(title: &str, year: Option<i64>) -> String {
    match year {
        Some(y) => f("{a0} ({a1})", &[("a0", &title), ("a1", &y)]),
        None => title.to_string(),
    }
}

/// Add movie on `server_id`; `term` pre-fills the search (e.g. "tmdb:603" from a link) and runs it.
pub fn open_add(win: &Window, server_id: &str, term: Option<String>) {
    let Some(server) = servers::by_id(server_id) else {
        let (p, _) = w::page(t("Add movie"), &w::empty("dialog-error-symbolic", t("This server no longer exists."), None));
        win.push(&p);
        return;
    };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let entry = gtk::SearchEntry::builder().placeholder_text(t("Title, IMDb or TMDB id")).text(term.clone().unwrap_or_default()).margin_start(14).margin_end(14).margin_top(6).margin_bottom(6).build();
    crate::ui::hint::fits(&entry);
    body.append(&entry);
    let results = gtk::Stack::builder().vexpand(true).build();
    body.append(&results);
    let (page, _) = w::page(t("Add movie"), &body);
    win.push(&page);
    let intro = w::empty("video-x-generic-symbolic", t("Find a movie"), Some(t("Search by title, or by id: imdb:tt0111161 or tmdb:278. Results don't have posters until the movie is in Radarr.")));
    results.add_named(&intro, Some("intro"));
    let auto_pick = Rc::new(Cell::new(term.is_some()));
    let search = {
        let (win, server, results, auto_pick, entry2) = (win.clone(), server.clone(), results.clone(), auto_pick.clone(), entry.clone());
        Rc::new(move || {
            let q = entry2.text().trim().to_string();
            if q.is_empty() {
                return;
            }
            let show = {
                let results = results.clone();
                move |name: &str, wd: gtk::Widget| {
                    if let Some(o) = results.child_by_name(name) {
                        results.remove(&o);
                    }
                    results.add_named(&wd, Some(name));
                    results.set_visible_child_name(name);
                }
            };
            show("loading", w::loading());
            let api = Api::new(&server);
            let (win, server, auto_pick) = (win.clone(), server.clone(), auto_pick.clone());
            rt::spawn_local(async move {
                match rt::run(async move { radarr::lookup(&api, &q).await }).await {
                    Err(e) => show("error", w::empty("dialog-error-symbolic", &crate::ui::util::humanize(&e), None).upcast()),
                    Ok(list) if list.is_empty() => show("none", w::empty("system-search-symbolic", t("Nothing found"), None).upcast()),
                    Ok(list) => {
                        // Opened from a link with an exact id: straight to the one match.
                        if auto_pick.replace(false) && list.len() == 1 {
                            pick(&win, &server, &list[0]);
                        }
                        let g = w::Group::new(None);
                        for m in &list {
                            let meta = [m.runtime.map(|r| f("{a0} min", &[("a0", &r)])), Some(m.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", ")).filter(|s| !s.is_empty())]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(" · ");
                            let (win, server, m2) = (win.clone(), server.clone(), m.clone());
                            let r = w::button_row(&title_year(&m.title, m.year), Some(&meta), None, move || pick(&win, &server, &m2));
                            if m.in_library_id.is_some() {
                                r.add_suffix(&w::chip(t("In your library"), "ok"));
                            }
                            g.add(&r);
                        }
                        let col = w::column();
                        col.append(&g.root);
                        show("list", w::scroll(&col).upcast());
                    }
                }
            });
        })
    };
    let s2 = search.clone();
    entry.connect_activate(move |_| s2());
    if term.is_some() {
        search();
    } else {
        entry.grab_focus();
    }
}

fn pick(win: &Window, server: &Server, m: &LookupMovie) {
    if let Some(id) = m.in_library_id {
        super::open_movie(win, &server.id, id);
    } else {
        add_sheet(win, server, m);
    }
}

struct Choice {
    profiles: RefCell<Vec<Profile>>,
    folders: RefCell<Vec<RootFolder>>,
    tags: RefCell<Vec<Tag>>,
    profile: RefCell<Option<i64>>,
    folder: RefCell<Option<String>>,
    monitor: RefCell<String>,
    availability: RefCell<String>,
    chosen_tags: RefCell<Vec<i64>>,
    search_now: Cell<bool>,
}

/// The add sheet (AddMovieSheet).
fn add_sheet(win: &Window, server: &Server, m: &LookupMovie) {
    let d = adw::Dialog::builder().title(t("Add movie")).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_margin_bottom(18);
    let head = w::text(&title_year(&m.title, m.year), &["title-3"]);
    head.set_margin_start(18);
    head.set_margin_end(18);
    body.append(&head);
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
    rows.append(&w::loading());
    body.append(&rows);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(640).child(&body).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    // (Its rows come later, so it follows their height.)
    crate::ui::sheet::follow(&d, 440);
    crate::ui::says::says(&d);
    d.present(Some(win.widget()));

    let st = Rc::new(Choice {
        profiles: RefCell::new(vec![]),
        folders: RefCell::new(vec![]),
        tags: RefCell::new(vec![]),
        profile: RefCell::new(None),
        folder: RefCell::new(None),
        monitor: RefCell::new("movieOnly".into()),
        availability: RefCell::new("released".into()),
        chosen_tags: RefCell::new(vec![]),
        search_now: Cell::new(true),
    });
    let api = Api::new(server);
    let (win, server, m) = (win.clone(), server.clone(), m.clone());
    let a2 = api.clone();
    rt::spawn_local(async move {
        let (p, fo, tg) = rt::run(async move { (arr::profiles(&a2).await.unwrap_or_default(), arr::root_folders(&a2).await.unwrap_or_default(), arr::tags(&a2).await.unwrap_or_default()) }).await;
        st.profile.replace(p.first().map(|p| p.id));
        st.folder.replace(fo.first().map(|f| f.path.clone()));
        st.profiles.replace(p);
        st.folders.replace(fo);
        st.tags.replace(tg);
        while let Some(c) = rows.first_child() {
            rows.remove(&c);
            crate::ui::release::removed(&c);
        }
        let g = w::Group::new(None);
        let popts = st.profiles.borrow().iter().map(|p| (p.id, p.name.clone())).collect();
        let s = st.clone();
        g.add(&w::choice_row(&win, t("Quality profile"), None, popts, st.profile.borrow().unwrap_or(0), move |v| {
            s.profile.replace(Some(v));
        }));
        let fopts = st
            .folders
            .borrow()
            .iter()
            .map(|fo| (fo.path.clone(), match fo.free_space {
                Some(free) => format!("{} · {}", fo.path, f("{a0} free", &[("a0", &fmt::bytes(free))])),
                None => fo.path.clone(),
            }))
            .collect();
        let s = st.clone();
        g.add(&w::choice_row(&win, t("Root folder"), Some("folder-symbolic"), fopts, st.folder.borrow().clone().unwrap_or_default(), move |v| {
            s.folder.replace(Some(v));
        }));
        let s = st.clone();
        g.add(&w::choice_row(&win, t("Monitor"), None, MONITOR.iter().map(|v| (v.to_string(), monitor_label(v).to_string())).collect(), "movieOnly".to_string(), move |v| {
            s.monitor.replace(v);
        }));
        let s = st.clone();
        g.add(&w::choice_row(&win, t("Minimum availability"), None, ["announced", "inCinemas", "released"].iter().map(|v| (v.to_string(), availability_label(v).to_string())).collect(), "released".to_string(), move |v| {
            s.availability.replace(v);
        }));
        let tag_row = w::nav_row(t("Tags"), Some(t("None")), None, || {});
        {
            let (s, win, tr) = (st.clone(), win.clone(), tag_row.clone());
            tag_row.connect_activated(move |_| {
                let (s2, tr2) = (s.clone(), tr.clone());
                let all = s.tags.borrow().clone();
                let chosen = s.chosen_tags.borrow().clone();
                tags_picker(&win, &all, &chosen, move |ids| {
                    let names: Vec<String> = ids.iter().filter_map(|id| s2.tags.borrow().iter().find(|t| t.id == *id).map(|t| t.label.clone())).collect();
                    tr2.set_subtitle(&if names.is_empty() { t("None").to_string() } else { names.join(", ") });
                    s2.chosen_tags.replace(ids);
                });
            });
        }
        g.add(&tag_row);
        let s = st.clone();
        g.add(&w::switch_row(t("Start searching now"), Some(t("Look for the movie as soon as it's added")), None, true, move |on| s.search_now.set(on)));
        rows.append(&g.root);
        let (s, d2) = (st.clone(), d.clone());
        let button = w::cta(t("Add to Radarr"), None, move |b| {
            let (Some(profile), Some(folder)) = (*s.profile.borrow(), s.folder.borrow().clone()) else { return };
            b.set_sensitive(false);
            let (api, m2, s2, b2) = (api.clone(), m.clone(), s.clone(), b.clone());
            let monitor = s2.monitor.borrow().clone();
            let avail = s2.availability.borrow().clone();
            let tags = s2.chosen_tags.borrow().clone();
            let search_now = s2.search_now.get();
            let (win2, server2, d3) = (win.clone(), server.clone(), d2.clone());
            rt::spawn_local(async move {
                match rt::run(async move { radarr::add(&api, &m2, profile, &folder, &monitor, &avail, search_now, &tags).await }).await {
                    Ok(created) => {
                        d3.close();
                        win2.toast(t("Added to Radarr"));
                        match created {
                            Some(mv) => super::open_movie(&win2, &server2.id, mv.id),
                            None => win2.pop(),
                        }
                    }
                    Err(e) => {
                        b2.set_sensitive(true);
                        win2.toast(&crate::ui::util::humanize(&e));
                    }
                }
            });
        });
        button.set_margin_start(16);
        button.set_margin_end(16);
        button.set_margin_top(12);
        button.set_sensitive(st.profile.borrow().is_some() && st.folder.borrow().is_some());
        rows.append(&button);
    });
}
