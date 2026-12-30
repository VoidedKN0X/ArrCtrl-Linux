// SPDX-License-Identifier: GPL-3.0-only
//! A season (SeasonScreen.kt): its episodes with air dates and monitoring, season search
//! (automatic and interactive), and an episode sheet with the file, searches, subtitles and delete.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;

use super::season_name;
use crate::api::sonarr::{self, Episode, EpisodeFile, Series};
use crate::api::Api;
use crate::data::servers::{self, Server};
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::{widgets as w, window::Window};

type Fut = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>;

#[derive(Default)]
struct Data {
    series: Option<Series>,
    episodes: Option<Vec<Episode>>,
    queued: HashSet<i64>,
}

pub fn open(win: &Window, server_id: &str, series_id: i64, season: i64) {
    let Some(server) = servers::by_id(server_id) else {
        let (p, _) = w::page("", &w::empty("dialog-error-symbolic", t("This server no longer exists."), None));
        win.push(&p);
        return;
    };
    let stack = gtk::Stack::new();
    stack.add_named(&w::loading(), Some("loading"));
    let (page, header) = w::page(&season_name(season), &stack);
    let data = Rc::new(RefCell::new(Data::default()));
    let reload: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let base = Api::new(&server);
    let act = {
        let (win, reload) = (win.clone(), reload.clone());
        Rc::new(move |done: &'static str, fut: Fut| {
            let r = reload.clone();
            w::act(&win, fut, done, move || if let Some(r) = r.borrow().clone() { r() });
        })
    };
    let title = {
        let data = data.clone();
        move || data.borrow().series.as_ref().map(|s| format!("{} · {}", s.title, season_name(season))).unwrap_or_else(|| season_name(season))
    };

    // Header: search the season, interactive season search, and a menu.
    {
        let (win2, a, api) = (win.clone(), act.clone(), base.clone());
        let more = w::icon_button("view-more-symbolic", t("More actions"), {
            let data = data.clone();
            move |_| {
                let d = data.borrow();
                let mut opts: Vec<(&str, String)> = vec![];
                let info = d.series.as_ref().and_then(|s| s.seasons.iter().find(|x| x.number == season).cloned());
                if let Some(i) = &info {
                    opts.push(("season", if i.monitored { t("Unmonitor") } else { t("Monitor") }.into()));
                }
                let eps: Vec<i64> = d.episodes.clone().unwrap_or_default().iter().map(|e| e.id).collect();
                if !eps.is_empty() {
                    opts.push(("all-on", t("Monitor every episode").into()));
                    opts.push(("all-off", t("Unmonitor every episode").into()));
                }
                let raw = d.series.as_ref().map(|s| s.raw.clone());
                let (a, api) = (a.clone(), api.clone());
                w::choose(&win2, t("More actions"), None, opts, None, move |o| {
                    let (api, eps, raw) = (api.clone(), eps.clone(), raw.clone());
                    match o {
                        "season" => {
                            let on = !info.as_ref().is_some_and(|i| i.monitored);
                            if let Some(raw) = raw {
                                a(if on { t("Monitored") } else { t("Unmonitored") }, Box::pin(async move { sonarr::set_season_monitored(&api, raw, season, on).await }));
                            }
                        }
                        x => {
                            let on = x == "all-on";
                            a(t("Saved"), Box::pin(async move { sonarr::set_episodes_monitored(&api, eps, on).await }));
                        }
                    }
                });
            }
        });
        header.pack_end(&more);
        let (win2, server2, title2) = (win.clone(), server.clone(), title.clone());
        header.pack_end(&w::icon_button("edit-find-symbolic", t("Interactive season search"), move |_| {
            crate::ui::releases::open(&win2, server2.clone(), title2(), format!("/release?seriesId={series_id}&seasonNumber={season}"));
        }));
        let (win2, a, api) = (win.clone(), act.clone(), base.clone());
        header.pack_end(&w::icon_button("system-search-symbolic", t("Search season"), move |_| {
            let (a, api) = (a.clone(), api.clone());
            w::confirm(&win2, &f("Search {a0}?", &[("a0", &season_name(season))]), Some(t("Sonarr looks for a season pack first, then for the missing monitored episodes one by one.")), t("Search season"), false, move || {
                let api = api.clone();
                a(t("Search started"), Box::pin(async move { sonarr::search_season(&api, series_id, season).await }));
            });
        }));
    }

    let load: Rc<dyn Fn()> = {
        let (win, server, stack, page, data, act) = (win.clone(), server.clone(), stack.clone(), page.clone(), data.clone(), act.clone());
        let reload = reload.clone();
        Rc::new(move || {
            let api = Api::new(&server);
            let (win, server, stack, page, data, act, reload) = (win.clone(), server.clone(), stack.clone(), page.clone(), data.clone(), act.clone(), reload.clone());
            let title = title.clone();
            rt::spawn_local(async move {
                let (s, e, q) = rt::run(async move { futures_util::join!(sonarr::series(&api, series_id), sonarr::episodes(&api, series_id), sonarr::queued(&api)) }).await;
                {
                    let mut d = data.borrow_mut();
                    if let Ok(Some(s)) = s {
                        d.series = Some(s);
                    }
                    if let Ok((_, eps)) = q {
                        d.queued = eps;
                    }
                }
                page.set_title(&title());
                let body: gtk::Widget = match e {
                    Ok(list) => {
                        let list: Vec<Episode> = list.into_iter().filter(|x| x.season == season).collect();
                        data.borrow_mut().episodes = Some(list);
                        body(&win, &server, &data, act.clone())
                    }
                    Err(err) if data.borrow().episodes.is_none() => {
                        let r = reload.clone();
                        w::error_view(&err, move || if let Some(r) = r.borrow().clone() { r() }).upcast()
                    }
                    Err(err) => {
                        win.toast(&crate::ui::util::humanize(&err));
                        return;
                    }
                };
                if let Some(old) = stack.child_by_name("body") {
                    stack.remove(&old);
                }
                stack.add_named(&body, Some("body"));
                stack.set_visible_child_name("body");
            });
        })
    };
    reload.replace(Some(load.clone()));
    // The closure holds itself through reload: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&stack, { let c = reload.clone(); move || drop(c.take()) });
    page.connect_shown(move |_| load());
    win.push(&page);
}

fn status_icon(e: &Episode, downloading: bool) -> gtk::Image {
    let (icon, tip, css) = if downloading {
        ("folder-download-symbolic", t("Downloading"), "accent-text")
    } else if e.has_file {
        ("checkbox-checked-symbolic", t("Downloaded"), "ok-text")
    } else if !e.aired() {
        ("alarm-symbolic", t("Not aired yet"), "dim-label")
    } else if e.monitored {
        ("dialog-warning-symbolic", t("Missing"), "error-text")
    } else {
        ("checkbox-symbolic", t("Missing"), "dim-label")
    };
    let i = gtk::Image::from_icon_name(icon);
    i.set_tooltip_text(Some(tip));
    i.add_css_class(css);
    i
}

fn body(win: &Window, server: &Server, data: &Rc<RefCell<Data>>, act: Rc<dyn Fn(&'static str, Fut)>) -> gtk::Widget {
    let d = data.borrow();
    let list = d.episodes.clone().unwrap_or_default();
    if list.is_empty() {
        return w::empty("dialog-information-symbolic", t("No episodes in this season"), None).upcast();
    }
    let col = w::column();
    let season = list[0].season;
    if let Some(i) = d.series.as_ref().and_then(|s| s.seasons.iter().find(|x| x.number == season)) {
        let l = w::text(
            &[Some(format!("{}/{}", i.episode_file_count, i.episode_count)), Some(i.size_on_disk).filter(|x| *x > 0).map(fmt::bytes), Some(if i.monitored { t("Monitored") } else { t("Unmonitored") }.into())]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
            &["dim-label", "heading"],
        );
        l.set_margin_start(18);
        l.set_margin_top(8);
        col.append(&l);
    }
    let g = w::Group::new(None);
    let api = Api::new(server);
    for e in list {
        let downloading = d.queued.contains(&e.id);
        let title = [Some(format!("{}.", e.number)), e.title.clone()].into_iter().flatten().collect::<Vec<_>>().join(" ");
        let sub = [Some(e.air_date.map(fmt::date).unwrap_or_else(|| t("TBA").into())), e.finale_type.as_ref().map(|_| t("Finale").to_string())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let r = w::row(&title, Some(&sub), None);
        r.set_activatable(true);
        let mon = gtk::Button::builder()
            .icon_name(if e.monitored { "starred-symbolic" } else { "non-starred-symbolic" })
            .tooltip_text(if e.monitored { t("Unmonitor") } else { t("Monitor") })
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        if e.monitored {
            mon.add_css_class("accent-text");
        }
        let (a, api2, id, on) = (act.clone(), api.clone(), e.id, !e.monitored);
        mon.connect_clicked(move |_| {
            let api = api2.clone();
            a(if on { t("Monitored") } else { t("Unmonitored") }, Box::pin(async move { sonarr::set_episodes_monitored(&api, vec![id], on).await }));
        });
        r.add_prefix(&mon);
        r.add_suffix(&status_icon(&e, downloading));
        let (win, server, series, a) = (win.clone(), server.clone(), d.series.clone(), act.clone());
        r.connect_activated(move |_| episode_sheet(&win, &server, series.clone(), e.clone(), downloading, a.clone()));
        g.add(&r);
    }
    col.append(&g.root);
    w::scroll(&col).upcast()
}

fn detail(label: &str, value: &str) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.append(&gtk::Label::builder().label(label).xalign(0.0).width_chars(14).css_classes(["dim-label", "caption"]).build());
    let v = w::text(value, &["caption"]);
    v.set_hexpand(true);
    b.append(&v);
    w::beside_or_under(&b);
    b.upcast()
}

fn file_box(f_: &EpisodeFile) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.append(&w::text(t("File"), &["heading"]));
    if let Some(p) = &f_.relative_path {
        b.append(&w::text(p, &["caption", "dim-label"]));
    }
    if let Some(q) = &f_.quality {
        b.append(&detail(t("Quality"), &if f_.cutoff_not_met { format!("{q} · {}", t("upgrade wanted")) } else { q.clone() }));
    }
    b.append(&detail(t("Size"), &fmt::bytes(f_.size)));
    let join = |v: Vec<Option<String>>| v.into_iter().flatten().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
    let video = join(vec![f_.resolution.clone(), f_.video_codec.clone(), f_.video_dynamic_range.clone()]);
    if !video.is_empty() {
        b.append(&detail(t("Video"), &video));
    }
    let audio = join(vec![f_.audio_codec.clone(), f_.audio_channels.map(|c| format!("{c:.1}")), f_.audio_languages.clone()]);
    if !audio.is_empty() {
        b.append(&detail(t("Audio"), &audio));
    }
    if let Some(s) = &f_.subtitles {
        b.append(&detail(t("Subtitles"), s));
    }
    if let Some(g) = &f_.release_group {
        b.append(&detail(t("Release group"), g));
    }
    if let Some(sc) = f_.custom_format_score.filter(|x| *x != 0) {
        b.append(&detail(t("Format score"), &if sc > 0 { format!("+{sc}") } else { sc.to_string() }));
    }
    if let Some(a) = f_.date_added {
        b.append(&detail(t("Added"), &fmt::relative(a)));
    }
    b
}

/// The episode sheet (EpisodeSheet).
fn episode_sheet(win: &Window, server: &Server, series: Option<Series>, e: Episode, downloading: bool, act: Rc<dyn Fn(&'static str, Fut)>) {
    let dialog = adw::Dialog::builder().title(e.code()).content_width(460).build();
    let api = Api::new(server);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    col.set_margin_start(20);
    col.set_margin_end(20);
    col.set_margin_bottom(20);
    col.append(&w::text(&e.code(), &["heading", "accent-text"]));
    col.append(&w::text(e.title.as_deref().unwrap_or(t("TBA")), &["title-2"]));
    let chips = adw::WrapBox::builder().child_spacing(6).line_spacing(4).build();
    chips.append(&w::chip(if e.monitored { t("Monitored") } else { t("Unmonitored") }, ""));
    if downloading {
        chips.append(&w::chip(t("Downloading"), "accent"));
    } else if e.has_file {
        chips.append(&w::chip(t("Downloaded"), "ok"));
    } else if e.aired() && e.monitored {
        chips.append(&w::chip(t("Missing"), "error"));
    } else if !e.aired() {
        chips.append(&w::chip(t("Not aired yet"), ""));
    }
    col.append(&chips);
    let meta = [e.air_date.map(fmt::date), e.runtime.map(|r| f("{a0} min", &[("a0", &r)])), e.absolute_number.map(|a| f("Absolute {a0}", &[("a0", &a)]))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    if !meta.is_empty() {
        col.append(&w::text(&meta, &["caption", "dim-label"]));
    }
    if let Some(o) = &e.overview {
        col.append(&w::text(o, &[]));
    }
    let file_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&file_slot);
    let buttons = gtk::Box::new(gtk::Orientation::Vertical, 8);
    buttons.set_margin_top(8);
    col.append(&buttons);
    let button = |label: &str, icon: &str, css: &str| {
        let b = gtk::Button::builder().child(&adw::ButtonContent::builder().label(label).icon_name(icon).build()).build();
        if !css.is_empty() {
            b.add_css_class(css);
        }
        b
    };
    let close_then = {
        let dialog = dialog.clone();
        move |a: &Rc<dyn Fn(&'static str, Fut)>, done: &'static str, fut: Fut| {
            dialog.close();
            a(done, fut);
        }
    };
    let b = button(t("Search for this episode"), "system-search-symbolic", "suggested-action");
    let (a, api2, id, ct) = (act.clone(), api.clone(), e.id, close_then.clone());
    b.connect_clicked(move |_| {
        let api = api2.clone();
        ct(&a, t("Search started"), Box::pin(async move { sonarr::search_episodes(&api, vec![id]).await }));
    });
    buttons.append(&b);
    let b = button(t("Interactive"), "edit-find-symbolic", "");
    let (win2, server2, dialog2) = (win.clone(), server.clone(), dialog.clone());
    let rtitle = format!("{} {}", series.as_ref().map(|s| s.title.clone()).unwrap_or_default(), e.code()).trim().to_string();
    b.connect_clicked(move |_| {
        dialog2.close();
        crate::ui::releases::open(&win2, server2.clone(), rtitle.clone(), format!("/release?episodeId={id}"));
    });
    buttons.append(&b);
    let on = !e.monitored;
    let b = button(if e.monitored { t("Unmonitor") } else { t("Monitor") }, if e.monitored { "non-starred-symbolic" } else { "starred-symbolic" }, "");
    let (a, api2, ct) = (act.clone(), api.clone(), close_then.clone());
    b.connect_clicked(move |_| {
        let api = api2.clone();
        ct(&a, if on { t("Monitored") } else { t("Unmonitored") }, Box::pin(async move { sonarr::set_episodes_monitored(&api, vec![id], on).await }));
    });
    buttons.append(&b);
    if let Some(s) = series.as_ref().filter(|_| e.has_file) {
        let row = crate::ui::subtitles::episode_row(win, s.id, s.tvdb_id, s.title.clone(), e.id, format!("{} · {}", s.title, e.code()));
        buttons.append(&row);
        if super::ctrl_app_installed("com.vknxworks.JellyCtrl.desktop") {
            let b = button(t("Play in JellyCtrl"), "media-playback-start-symbolic", "");
            let mut q: Vec<String> = vec!["type=episode".into()];
            for (k, v) in [("tvdb", s.tvdb_id.map(|x| x.to_string())), ("tmdb", s.tmdb_id.map(|x| x.to_string())), ("imdb", s.imdb_id.clone()), ("title", Some(s.title.clone())), ("year", s.year.map(|x| x.to_string())), ("season", Some(e.season.to_string())), ("episode", Some(e.number.to_string()))] {
                if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
                    q.push(format!("{k}={}", crate::api::enc(&v)));
                }
            }
            let uri = format!("jellyctrl://item?{}", q.join("&"));
            let win2 = win.clone();
            b.connect_clicked(move |_| super::launch_link(&win2, &uri));
            buttons.append(&b);
        }
    }
    let del = button(t("Delete file"), "user-trash-symbolic", "destructive-action");
    del.set_visible(false);
    buttons.append(&del);
    if let Some(fid) = e.file_id {
        let api2 = api.clone();
        let (slot, del2, win2, a, ct) = (file_slot.clone(), del.clone(), win.clone(), act.clone(), close_then.clone());
        let code = e.code();
        rt::spawn_local(async move {
            let api3 = api2.clone();
            let Ok(Some(file)) = rt::run(async move { sonarr::episode_file(&api3, fid).await }).await else { return };
            slot.append(&file_box(&file));
            del2.set_visible(true);
            let name = file.relative_path.clone().unwrap_or(code);
            let id = file.id;
            del2.connect_clicked(move |_| {
                let (a, ct, api) = (a.clone(), ct.clone(), api2.clone());
                w::confirm(&win2, t("Delete this file?"), Some(&name), t("Delete"), true, move || {
                    let api = api.clone();
                    ct(&a, t("File deleted"), Box::pin(async move { sonarr::delete_episode_file(&api, id).await }));
                });
            });
        });
    }
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&gtk::ScrolledWindow::builder().child(&col).propagate_natural_height(true).max_content_height(640).hscrollbar_policy(gtk::PolicyType::Never).build()));
    dialog.set_child(Some(&tv));
    crate::ui::says::says(&dialog);
    dialog.present(Some(win.widget()));
}
