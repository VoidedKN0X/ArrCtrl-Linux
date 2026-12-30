// SPDX-License-Identifier: GPL-3.0-only
//! Add series (AddSeriesScreen.kt): look up by title or tvdb:id, then choose the quality profile,
//! root folder, what to monitor, series type, season folders, tags and whether to search now.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use super::{series_type_label, seasons_text, tags_picker, SERIES_TYPES};
use crate::api::arr;
use crate::api::sonarr::{self, AddOptions, LookupSeries};
use crate::api::Api;
use crate::data::servers::{self, Server};
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::{widgets as w, window::Window};

/// Sonarr's monitor options when adding a series, in the web UI's order.
const MONITOR: [&str; 9] = ["all", "future", "missing", "existing", "recent", "pilot", "firstSeason", "lastSeason", "none"];

fn monitor_label(v: &str) -> &'static str {
    match v {
        "future" => t("Future episodes"),
        "missing" => t("Missing episodes"),
        "existing" => t("Existing episodes"),
        "recent" => t("Recent episodes"),
        "pilot" => t("Pilot episode"),
        "firstSeason" => t("First season"),
        "lastSeason" => t("Last season"),
        "none" => t("None"),
        _ => t("All episodes"),
    }
}

fn title_year(title: &str, year: Option<i64>) -> String {
    match year {
        Some(y) => f("{a0} ({a1})", &[("a0", &title), ("a1", &y)]),
        None => title.to_string(),
    }
}

pub fn open(win: &Window, server_id: &str, term: Option<String>) {
    let Some(server) = servers::by_id(server_id) else {
        let (p, _) = w::page(t("Add series"), &w::empty("dialog-error-symbolic", t("This server no longer exists."), None));
        win.push(&p);
        return;
    };
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let entry = gtk::SearchEntry::builder().placeholder_text(t("Title or TVDB id")).text(term.clone().unwrap_or_default()).build();
    crate::ui::hint::fits(&entry);
    entry.set_margin_start(14);
    entry.set_margin_end(14);
    entry.set_margin_top(8);
    entry.set_margin_bottom(8);
    col.append(&entry);
    let results = gtk::Stack::builder().vexpand(true).build();
    results.add_named(&w::empty("tv-symbolic", t("Find a series"), Some(t("Search by title, or by id: tvdb:81189. Results don't have posters until the series is in Sonarr."))), Some("intro"));
    col.append(&results);
    let (page, _) = w::page(t("Add series"), &col);
    // A pre-filled term (from an arrctrl:// link) opens the one result straight away.
    let auto = Rc::new(Cell::new(term.is_some()));
    let search: Rc<dyn Fn()> = {
        let (win, server, entry, results, auto) = (win.clone(), server.clone(), entry.clone(), results.clone(), auto.clone());
        Rc::new(move || {
            let q = entry.text().trim().to_string();
            if q.is_empty() {
                return;
            }
            set(&results, &w::loading());
            let api = Api::new(&server);
            let (win, server, results, auto) = (win.clone(), server.clone(), results.clone(), auto.clone());
            rt::spawn_local(async move {
                match rt::run(async move { sonarr::lookup(&api, q).await }).await {
                    Err(e) => set(&results, &w::empty("dialog-error-symbolic", &crate::ui::util::humanize(&e), None)),
                    Ok(list) if list.is_empty() => set(&results, &w::empty("system-search-symbolic", t("Nothing found"), None)),
                    Ok(list) => {
                        if auto.replace(false) && list.len() == 1 {
                            pick(&win, &server, &list[0]);
                        }
                        let g = w::Group::new(None);
                        for s in list {
                            let meta = [s.network.clone(), Some(s.season_count).filter(|n| *n > 0).map(seasons_text), s.status.as_ref().map(|x| if x == "ended" { t("Ended") } else { t("Continuing") }.to_string())]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(" · ");
                            let r = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(&title_year(&s.title, s.year))).activatable(true).build();
                            let sub = [Some(meta).filter(|m| !m.is_empty()), s.overview.as_ref().map(|o| o.chars().take(220).collect::<String>())].into_iter().flatten().collect::<Vec<_>>().join("\n");
                            if !sub.is_empty() {
                                r.set_subtitle(&gtk::glib::markup_escape_text(&sub));
                            }
                            r.set_subtitle_lines(4);
                            if s.in_library_id.is_some() {
                                r.add_suffix(&w::chip(t("In your library"), "ok"));
                            }
                            let (win, server) = (win.clone(), server.clone());
                            r.connect_activated(move |_| pick(&win, &server, &s));
                            g.add(&r);
                        }
                        set(&results, &w::scroll(&g.root));
                    }
                }
            });
        })
    };
    let s2 = search.clone();
    entry.connect_activate(move |_| s2());
    win.push(&page);
    if term.is_some() {
        search();
    } else {
        entry.grab_focus();
    }
}

fn set(stack: &gtk::Stack, child: &impl IsA<gtk::Widget>) {
    if let Some(old) = stack.child_by_name("body") {
        stack.remove(&old);
    }
    stack.add_named(child, Some("body"));
    stack.set_visible_child_name("body");
}

fn pick(win: &Window, server: &Server, s: &LookupSeries) {
    match s.in_library_id {
        Some(id) => super::detail::open(win, &server.id, id),
        None => add_sheet(win, server, s.clone()),
    }
}

struct Choices {
    profile: Option<i64>,
    folder: Option<String>,
    monitor: String,
    series_type: String,
    season_folder: bool,
    search_missing: bool,
    search_cutoff: bool,
    tags: Vec<i64>,
}

/// The add sheet (AddSeriesSheet).
fn add_sheet(win: &Window, server: &Server, s: LookupSeries) {
    let dialog = adw::Dialog::builder().title(t("Add series")).build();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    col.set_margin_bottom(16);
    let head = w::text(&title_year(&s.title, s.year), &["title-2"]);
    head.set_margin_start(20);
    head.set_margin_end(20);
    col.append(&head);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&w::loading());
    col.append(&body);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&gtk::ScrolledWindow::builder().child(&col).propagate_natural_height(true).max_content_height(680).hscrollbar_policy(gtk::PolicyType::Never).build()));
    dialog.set_child(Some(&tv));
    // (Its rows come later, so it follows their height.)
    crate::ui::sheet::follow(&dialog, 460);
    crate::ui::says::says(&dialog);
    dialog.present(Some(win.widget()));

    let api = Api::new(server);
    let (win, server, dialog) = (win.clone(), server.clone(), dialog.clone());
    rt::spawn_local(async move {
        let a2 = api.clone();
        let (p, fo, tg) = rt::run(async move { futures_util::join!(arr::profiles(&a2), arr::root_folders(&a2), arr::tags(&a2)) }).await;
        let (profiles, folders, tags) = (p.unwrap_or_default(), fo.unwrap_or_default(), tg.unwrap_or_default());
        let c = Rc::new(RefCell::new(Choices {
            profile: profiles.first().map(|x| x.id),
            folder: folders.first().map(|x| x.path.clone()),
            monitor: "all".into(),
            series_type: "standard".into(),
            season_folder: true,
            search_missing: true,
            search_cutoff: false,
            tags: vec![],
        }));
        while let Some(x) = body.first_child() {
            body.remove(&x);
            crate::ui::release::removed(&x);
        }
        let g = w::Group::new(None);
        let c2 = c.clone();
        g.add(&w::choice_row(&win, t("Quality profile"), None, profiles.iter().map(|x| (Some(x.id), x.name.clone())).collect(), c.borrow().profile, move |v| c2.borrow_mut().profile = v));
        let c2 = c.clone();
        g.add(&w::choice_row(
            &win,
            t("Root folder"),
            None,
            folders
                .iter()
                .map(|x| (Some(x.path.clone()), match x.free_space {
                    Some(free) => f("{a0} · {a1}", &[("a0", &x.path), ("a1", &f("{a0} free", &[("a0", &fmt::bytes(free))]))]),
                    None => x.path.clone(),
                }))
                .collect(),
            c.borrow().folder.clone(),
            move |v| c2.borrow_mut().folder = v,
        ));
        let c2 = c.clone();
        g.add(&w::choice_row(&win, t("Monitor"), None, MONITOR.iter().map(|x| (x.to_string(), monitor_label(x).to_string())).collect(), "all".to_string(), move |v| c2.borrow_mut().monitor = v));
        let c2 = c.clone();
        g.add(&w::choice_row(&win, t("Series type"), None, SERIES_TYPES.iter().map(|x| (x.to_string(), series_type_label(x).to_string())).collect(), "standard".to_string(), move |v| c2.borrow_mut().series_type = v));
        let c2 = c.clone();
        g.add(&w::switch_row(t("Season folders"), Some(t("Keep each season in its own folder")), None, true, move |on| c2.borrow_mut().season_folder = on));
        let tags_row = w::row(t("Tags"), Some(t("None")), None);
        tags_row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        tags_row.set_activatable(true);
        let (c2, win2, all) = (c.clone(), win.clone(), tags.clone());
        tags_row.connect_activated(move |row| {
            let (c3, row, all2) = (c2.clone(), row.clone(), all.clone());
            let cur = c2.borrow().tags.clone();
            tags_picker(&win2, &all, &cur, move |chosen| {
                let labels = chosen.iter().filter_map(|id| all2.iter().find(|x| x.id == *id).map(|x| x.label.clone())).collect::<Vec<_>>().join(", ");
                row.set_subtitle(&gtk::glib::markup_escape_text(if labels.is_empty() { t("None") } else { &labels }));
                c3.borrow_mut().tags = chosen;
            });
        });
        g.add(&tags_row);
        let c2 = c.clone();
        g.add(&w::switch_row(t("Search for missing episodes"), Some(t("Start looking as soon as the series is added")), None, true, move |on| c2.borrow_mut().search_missing = on));
        let c2 = c.clone();
        g.add(&w::switch_row(t("Search for upgrades"), Some(t("Also look for better versions of episodes below the quality cutoff")), None, false, move |on| c2.borrow_mut().search_cutoff = on));
        body.append(&g.root);
        let (win2, server2) = (win.clone(), server.clone());
        let button = w::cta(t("Add to Sonarr"), None, move |b| {
            let ch = c.borrow();
            let (Some(p), Some(fo)) = (ch.profile, ch.folder.clone()) else { return };
            b.set_sensitive(false);
            let o = AddOptions {
                quality_profile_id: p,
                root_folder_path: fo,
                monitor: ch.monitor.clone(),
                series_type: ch.series_type.clone(),
                season_folder: ch.season_folder,
                search_missing: ch.search_missing,
                search_cutoff: ch.search_cutoff,
                tags: ch.tags.clone(),
            };
            let (api, raw, win3, server3, dialog2, b2) = (api.clone(), s.raw.clone(), win2.clone(), server2.clone(), dialog.clone(), b.clone());
            rt::spawn_local(async move {
                match rt::run(async move { sonarr::add(&api, raw, o).await }).await {
                    Ok(id) => {
                        win3.toast(t("Added to Sonarr"));
                        dialog2.close();
                        win3.pop();
                        if let Some(id) = id {
                            super::detail::open(&win3, &server3.id, id);
                        }
                    }
                    Err(e) => {
                        b2.set_sensitive(true);
                        win3.toast(&crate::ui::util::humanize(&e));
                    }
                }
            });
        });
        button.set_margin_start(20);
        button.set_margin_end(20);
        button.set_margin_top(12);
        button.set_sensitive(c_ready(&profiles, &folders));
        body.append(&button);
    });
}

fn c_ready(p: &[arr::Profile], f_: &[arr::RootFolder]) -> bool {
    !p.is_empty() && !f_.is_empty()
}
