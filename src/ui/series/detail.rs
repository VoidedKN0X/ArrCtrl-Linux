// SPDX-License-Identifier: GPL-3.0-only
//! A series page (SeriesDetailScreen.kt): backdrop and poster, search, refresh, rename, delete,
//! seasons with progress and monitoring, the series' settings, subtitles and history.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use serde_json::json;

use super::{history_label, progress_bar, season_name, series_type_label, tags_picker, SERIES_TYPES};
use crate::api::arr::{self, HistoryItem, Profile, RootFolder, Tag};
use crate::api::sonarr::{self, Series};
use crate::api::Api;
use crate::data::servers::{self, Server};
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::{images, widgets as w, window::Window};

#[derive(Default)]
struct Data {
    series: Option<Series>,
    gone: bool,
    profiles: Vec<Profile>,
    folders: Vec<RootFolder>,
    tags: Vec<Tag>,
    history: Vec<HistoryItem>,
}

/// A round action button with a label under it (ActionButton).
fn action(icon: &str, label: &str, danger: bool, on: impl Fn() + 'static) -> gtk::Widget {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(label).css_classes(["circular"]).halign(gtk::Align::Center).build();
    if danger {
        b.add_css_class("destructive-action");
    }
    b.connect_clicked(move |_| on());
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.set_size_request(76, -1);
    col.append(&b);
    let l = gtk::Label::builder().label(crate::ui::movies::page::short_lines(label)).justify(gtk::Justification::Center).css_classes(["caption"]).build();
    if danger {
        l.add_css_class("error-text");
    }
    col.append(&l);
    col.upcast()
}

pub fn open(win: &Window, server_id: &str, series_id: i64) {
    let Some(server) = servers::by_id(server_id) else {
        let (p, _) = w::page("", &w::empty("dialog-error-symbolic", t("This server no longer exists."), None));
        win.push(&p);
        return;
    };
    let stack = gtk::Stack::new();
    stack.add_named(&w::loading(), Some("loading"));
    let (page, _) = w::page("", &stack);
    let data = Rc::new(RefCell::new(Data::default()));
    let reload: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let load: Rc<dyn Fn()> = {
        let (win, server, stack, page, data, reload) = (win.clone(), server.clone(), stack.clone(), page.clone(), data.clone(), reload.clone());
        Rc::new(move || {
            let api = Api::new(&server);
            let (win, server, stack, page, data, reload) = (win.clone(), server.clone(), stack.clone(), page.clone(), data.clone(), reload.clone());
            rt::spawn_local(async move {
                let need_lists = data.borrow().profiles.is_empty();
                let r = rt::run(async move {
                    let (s, h, tg) = futures_util::join!(sonarr::series(&api, series_id), sonarr::history(&api, series_id), arr::tags(&api));
                    let (p, fo) = if need_lists { futures_util::join!(arr::profiles(&api), arr::root_folders(&api)) } else { (Ok(vec![]), Ok(vec![])) };
                    (s, h, tg, p, fo)
                })
                .await;
                let (s, h, tg, p, fo) = r;
                {
                    let mut d = data.borrow_mut();
                    if let Ok(v) = p {
                        if !v.is_empty() {
                            d.profiles = v;
                        }
                    }
                    if let Ok(v) = fo {
                        if !v.is_empty() {
                            d.folders = v;
                        }
                    }
                    if let Ok(v) = tg {
                        d.tags = v;
                    }
                    if let Ok(v) = h {
                        d.history = v;
                    }
                }
                let again = reload.borrow().clone();
                match s {
                    Ok(Some(s)) => {
                        page.set_title(&s.title);
                        data.borrow_mut().series = Some(s);
                        if let Some(again) = again {
                            let body = build(&win, &server, &data.borrow(), again);
                            if let Some(old) = stack.child_by_name("body") {
                                stack.remove(&old);
                            }
                            stack.add_named(&body, Some("body"));
                            stack.set_visible_child_name("body");
                        }
                    }
                    Ok(None) => {
                        data.borrow_mut().gone = true;
                        if let Some(old) = stack.child_by_name("body") {
                            stack.remove(&old);
                        }
                        stack.add_named(&w::empty("dialog-error-symbolic", t("This series is no longer in Sonarr."), None), Some("body"));
                        stack.set_visible_child_name("body");
                    }
                    Err(e) if data.borrow().series.is_none() => {
                        if let Some(old) = stack.child_by_name("body") {
                            stack.remove(&old);
                        }
                        let a = again.clone();
                        stack.add_named(&w::error_view(&e, move || if let Some(a) = &a { a() }), Some("body"));
                        stack.set_visible_child_name("body");
                    }
                    Err(e) => win.toast(&crate::ui::util::humanize(&e)),
                }
            });
        })
    };
    reload.replace(Some(load.clone()));
    // The closure holds itself through reload: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&stack, { let c = reload.clone(); move || drop(c.take()) });
    // Loads when shown, and again when coming back from a season (its monitoring or files may have changed).
    page.connect_shown(move |_| load());
    win.push(&page);
}

fn build(win: &Window, server: &Server, d: &Data, reload: Rc<dyn Fn()>) -> gtk::Widget {
    let s = d.series.clone().expect("series");
    let base = Api::new(server);
    let col = w::column();
    // A change on the server, then a toast and a reload.
    let act = {
        let (win, reload) = (win.clone(), reload.clone());
        Rc::new(move |done: &'static str, fut: std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>| {
            let r = reload.clone();
            w::act(&win, fut, done, move || r());
        })
    };

    // Header: backdrop, poster and what the series is.
    col.append(&images::backdrop_faded(server, &sonarr::fanart(s.id), 200));
    let head = images::detail_head();
    let poster = images::poster_fixed(server, &sonarr::poster(s.id, true), 110);
    poster.set_valign(gtk::Align::End);
    head.append(&poster);
    let info = gtk::Box::new(gtk::Orientation::Vertical, 4);
    info.set_valign(gtk::Align::End);
    info.append(&w::text(&s.title, &["title-2"]));
    let meta = [s.year.map(|y| y.to_string()), s.network.clone(), s.runtime.map(|r| f("{a0} min", &[("a0", &r)])), s.certification.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    info.append(&w::text(&meta, &["dim-label"]));
    if !s.genres.is_empty() {
        info.append(&w::text(&s.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", "), &["dim-label", "caption"]));
    }
    if let Some(r) = s.rating {
        info.append(&w::text(&f("TVDB {a0}", &[("a0", &fmt::decimal(&format!("{r:.1}")))]), &["caption"]));
    }
    let chips = adw::WrapBox::builder().child_spacing(6).line_spacing(4).build();
    chips.append(&w::chip(if s.ended { t("Ended") } else { t("Continuing") }, ""));
    if !s.monitored {
        chips.append(&w::chip(t("Unmonitored"), ""));
    }
    chips.append(&gtk::Label::builder().label(format!("{}/{}", s.episode_file_count, s.episode_count)).css_classes(["caption", "mono"]).build());
    info.append(&chips);
    if let Some(n) = s.next_airing {
        info.append(&w::text(&f("Next episode {a0}", &[("a0", &fmt::date(n))]), &["caption", "accent-text"]));
    }
    head.append(&info);
    col.append(&head);

    // Actions.
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    actions.set_margin_start(14);
    actions.set_margin_top(12);
    {
        let (a, api) = (act.clone(), base.clone());
        let id = s.id;
        actions.append(&action("system-search-symbolic", t("Search monitored"), false, move || {
            let api = api.clone();
            a(t("Search started"), Box::pin(async move { sonarr::search_series(&api, id).await }));
        }));
        let (a, api) = (act.clone(), base.clone());
        actions.append(&action("view-refresh-symbolic", t("Refresh"), false, move || {
            let api = api.clone();
            a(t("Refresh started"), Box::pin(async move { sonarr::refresh(&api, id).await }));
        }));
    }
    if s.episode_file_count > 0 {
        let (win, api, reload) = (win.clone(), base.clone(), reload.clone());
        let id = s.id;
        actions.append(&action("document-edit-symbolic", t("Rename"), false, move || rename(&win, &api, id, reload.clone())));
    }
    if let Some(tmdb) = s.tmdb_id.filter(|_| super::ctrl_app_installed("com.vknxworks.SeerrCtrl.desktop")) {
        let win = win.clone();
        actions.append(&action("send-to-symbolic", t("Open in SeerrCtrl"), false, move || super::launch_link(&win, &format!("seerrctrl://tv/{tmdb}"))));
    }
    {
        let (win, api, title, id) = (win.clone(), base.clone(), s.title.clone(), s.id);
        actions.append(&action("user-trash-symbolic", t("Delete"), true, move || {
            let (w2, api) = (win.clone(), api.clone());
            w::confirm_checks(
                &win,
                &f("Delete {a0}?", &[("a0", &title)]),
                None,
                vec![(t("Also delete the series folder and all its episodes").into(), false), (t("Don't add it again from import lists").into(), false)],
                t("Delete"),
                true,
                move |c| {
                    let (api, w3) = (api.clone(), w2.clone());
                    w::act(&w2, async move { sonarr::delete(&api, id, c[0], c[1]).await }, t("Series deleted"), move || w3.pop());
                },
            );
        }));
    }
    col.append(&gtk::ScrolledWindow::builder().child(&actions).vscrollbar_policy(gtk::PolicyType::Never).build());
    if let Some(ov) = &s.overview {
        let l = w::text(ov, &[]);
        l.set_margin_start(18);
        l.set_margin_end(18);
        l.set_margin_top(8);
        col.append(&l);
    }

    // Seasons.
    let seasons = w::Group::new(Some(t("Seasons")));
    for season in &s.seasons {
        let pct = if season.episode_count <= 0 { 0.0 } else { (season.episode_file_count as f64 / season.episode_count as f64).clamp(0.0, 1.0) };
        let r = adw::ActionRow::builder().title(season_name(season.number)).activatable(true).build();
        r.set_subtitle(&[Some(format!("{}/{}", season.episode_file_count, season.episode_count)), Some(season.size_on_disk).filter(|x| *x > 0).map(fmt::bytes)].into_iter().flatten().collect::<Vec<_>>().join(" · "));
        let mon = gtk::Button::builder()
            .icon_name(if season.monitored { "starred-symbolic" } else { "non-starred-symbolic" })
            .tooltip_text(if season.monitored { t("Unmonitor") } else { t("Monitor") })
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        if season.monitored {
            mon.add_css_class("accent-text");
        }
        let (a, api, raw, n, on) = (act.clone(), base.clone(), s.raw.clone(), season.number, !season.monitored);
        mon.connect_clicked(move |_| {
            let (api, raw) = (api.clone(), raw.clone());
            a(if on { t("Monitored") } else { t("Unmonitored") }, Box::pin(async move { sonarr::set_season_monitored(&api, raw, n, on).await }));
        });
        r.add_prefix(&mon);
        let complete = season.episode_count > 0 && season.episode_file_count >= season.episode_count;
        let bar = progress_bar(pct, if !season.monitored { "muted" } else if complete { "accent" } else { "" });
        bar.set_size_request(70, -1);
        r.add_suffix(&bar);
        r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let (win, sid, id) = (win.clone(), server.id.clone(), s.id);
        r.connect_activated(move |_| super::season::open(&win, &sid, id, n));
        seasons.add(&r);
    }
    seasons.set_visible(!s.seasons.is_empty());
    col.append(&seasons.root);

    // Settings.
    let g = w::Group::new(Some(t("Settings")));
    {
        let (a, api, raw) = (act.clone(), base.clone(), s.raw.clone());
        g.add(&w::switch_row(t("Monitored"), Some(if s.monitored { t("Sonarr looks for monitored episodes of this series") } else { t("Sonarr leaves this series alone") }), None, s.monitored, move |on| {
            let (api, raw) = (api.clone(), raw.clone());
            a(if on { t("Monitored") } else { t("Unmonitored") }, Box::pin(async move { sonarr::update(&api, raw, vec![("monitored", json!(on))]).await }));
        }));
        let (a, api, raw) = (act.clone(), base.clone(), s.raw.clone());
        g.add(&w::choice_row(win, t("Quality profile"), None, d.profiles.iter().map(|x| (x.id, x.name.clone())).collect(), s.quality_profile_id, move |id| {
            let (api, raw) = (api.clone(), raw.clone());
            a(t("Saved"), Box::pin(async move { sonarr::update(&api, raw, vec![("qualityProfileId", json!(id))]).await }));
        }));
        let (a, api, raw) = (act.clone(), base.clone(), s.raw.clone());
        g.add(&w::choice_row(win, t("Series type"), None, SERIES_TYPES.iter().map(|x| (x.to_string(), series_type_label(x).to_string())).collect(), s.series_type.clone(), move |v| {
            let (api, raw) = (api.clone(), raw.clone());
            a(t("Saved"), Box::pin(async move { sonarr::update(&api, raw, vec![("seriesType", json!(v))]).await }));
        }));
        let (a, api, raw) = (act.clone(), base.clone(), s.raw.clone());
        g.add(&w::switch_row(t("Season folders"), Some(t("Keep each season in its own folder")), None, s.season_folder, move |on| {
            let (api, raw) = (api.clone(), raw.clone());
            a(t("Saved"), Box::pin(async move { sonarr::update(&api, raw, vec![("seasonFolder", json!(on))]).await }));
        }));
        let mut paths: Vec<String> = d.folders.iter().map(|x| x.path.clone()).collect();
        if let Some(p) = &s.root_folder_path {
            if !paths.contains(p) {
                paths.push(p.clone());
            }
        }
        let current = s.root_folder_path.clone().unwrap_or_default();
        let (win2, a, api, id) = (win.clone(), act.clone(), base.clone(), s.id);
        g.add(&w::choice_row(win, t("Root folder"), None, paths.into_iter().map(|x| (x.clone(), x)).collect(), current.clone(), move |path| {
            if path == current {
                return;
            }
            // Move the files too, or only change where Sonarr expects them?
            let d = adw::AlertDialog::new(Some(t("Move files?")), Some(&f("Move the series' files to {a0} too, or only change where Sonarr expects them?", &[("a0", &path)])));
            d.add_responses(&[("no", t("Don't move")), ("move", t("Move files"))]);
            d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
            d.set_response_appearance("move", adw::ResponseAppearance::Suggested);
            let (a, api) = (a.clone(), api.clone());
            d.connect_response(None, move |_, r| {
                let (api, path, mv) = (api.clone(), path.clone(), r == "move");
                a(t("Saved"), Box::pin(async move { sonarr::editor(&api, vec![id], json!({ "rootFolderPath": path, "moveFiles": mv })).await }));
            });
            d.present(Some(win2.widget()));
        }));
        let labels = s.tags.iter().filter_map(|id| d.tags.iter().find(|x| x.id == *id).map(|x| x.label.clone())).collect::<Vec<_>>().join(", ");
        let (win2, a, api, raw, all, cur) = (win.clone(), act.clone(), base.clone(), s.raw.clone(), d.tags.clone(), s.tags.clone());
        g.add(&w::nav_row(t("Tags"), Some(if labels.is_empty() { t("None") } else { &labels }), None, move || {
            let (a, api, raw) = (a.clone(), api.clone(), raw.clone());
            tags_picker(&win2, &all, &cur, move |chosen| {
                let (api, raw) = (api.clone(), raw.clone());
                a(t("Saved"), Box::pin(async move { sonarr::update(&api, raw, vec![("tags", json!(chosen))]).await }));
            });
        }));
        if let Some(p) = &s.path {
            g.add(&w::row(t("Path"), Some(p), None));
        }
    }
    col.append(&g.root);

    col.append(&crate::ui::subtitles::series_group(win, s.id, s.tvdb_id, s.title.clone()));

    if !d.history.is_empty() {
        let h = w::Group::new(Some(t("History")));
        for item in d.history.iter().take(25) {
            let sub = [item.detail.clone(), Some(history_label(item.kind).to_string()), item.quality.clone(), item.date.map(fmt::relative), item.reason.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            h.add(&w::row(item.release.as_deref().unwrap_or(&item.title), Some(&sub), None));
        }
        col.append(&h.root);
    }
    w::scroll(&col).upcast()
}

/// Rename preview, then rename every file that would change (SeriesRenameDialog).
fn rename(win: &Window, api: &Api, id: i64, reload: Rc<dyn Fn()>) {
    let (win2, api2) = (win.clone(), api.clone());
    let api = api.clone();
    w::spawn(win, async move { sonarr::rename_preview(&api, id).await }, move |items| {
        if items.is_empty() {
            w::message(&win2, t("Rename"), t("All files already have the right names."));
            return;
        }
        let d = adw::AlertDialog::new(Some(t("Rename")), None);
        let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
        for r in &items {
            b.append(&w::text(&r.label, &["heading"]));
            b.append(&w::text(&r.existing_path, &["caption", "dim-label"]));
            b.append(&w::text(&format!("→ {}", r.new_path), &["caption"]));
        }
        d.set_extra_child(Some(&gtk::ScrolledWindow::builder().child(&b).propagate_natural_height(true).max_content_height(400).hscrollbar_policy(gtk::PolicyType::Never).build()));
        d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Rename"))]);
        d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        d.set_close_response("cancel");
        let ids: Vec<i64> = items.iter().map(|r| r.episode_file_id).collect();
        let w3 = win2.clone();
        d.connect_response(None, move |_, r| {
            if r == "ok" {
                let (api, ids, re) = (api2.clone(), ids.clone(), reload.clone());
                w::act(&w3, async move { sonarr::rename(&api, id, ids).await }, t("Renaming"), move || re());
            }
        });
        d.present(Some(win2.widget()));
    });
}
