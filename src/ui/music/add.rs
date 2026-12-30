// SPDX-License-Identifier: GPL-3.0-only
//! Add artist (AddArtistScreen.kt): look up by name or MusicBrainz id, then choose profiles,
//! root folder, monitoring and tags.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::Api;
use crate::api::arr::{self, Profile, RootFolder, Tag};
use crate::api::lidarr::{self, AddOptions, LookupArtist};
use crate::data::servers;
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets as w;
use crate::ui::window::Window;

use super::{new_items_label, tags_dialog, tap_row};

/// Lidarr's monitor options when adding an artist (MonitorTypes), in the web UI's order.
const MONITOR: [&str; 7] = ["all", "future", "missing", "existing", "first", "latest", "none"];

fn monitor_label(v: &str) -> String {
    match v {
        "future" => t("Future albums"),
        "missing" => t("Missing albums"),
        "existing" => t("Existing albums"),
        "first" => t("First album"),
        "latest" => t("Latest album"),
        "none" => t("None"),
        _ => t("All albums"),
    }
    .into()
}

pub fn open(win: &Window, server_id: &str) {
    let Some(server) = servers::by_id(server_id) else {
        let (p, _) = w::page(t("Add artist"), &w::empty("dialog-error-symbolic", t("This server no longer exists."), None));
        win.push(&p);
        return;
    };
    let api = Api::new(&server);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let entry = gtk::SearchEntry::builder().placeholder_text(t("Artist name")).margin_start(14).margin_end(14).margin_top(8).margin_bottom(8).build();
    crate::ui::hint::fits(&entry);
    let results = gtk::Box::new(gtk::Orientation::Vertical, 0);
    results.set_vexpand(true);
    results.append(&w::empty("folder-music-symbolic", t("Find an artist"), Some(t("Search by name, or by MusicBrainz id: lidarr:<id> or mbid:<id>. Results don't have pictures until the artist is in Lidarr."))));
    body.append(&entry);
    body.append(&results);
    let (page, _) = w::page(t("Add artist"), &body);
    let (api2, win2, sid) = (api.clone(), win.clone(), server.id.clone());
    entry.connect_activate(move |e| {
        let term = e.text().trim().to_string();
        if term.is_empty() {
            return;
        }
        while let Some(c) = results.first_child() {
            results.remove(&c);
            crate::ui::release::removed(&c);
        }
        results.append(&w::loading());
        let (api, results, win, sid) = (api2.clone(), results.clone(), win2.clone(), sid.clone());
        rt::spawn_local(async move {
            let a2 = api.clone();
            let r = rt::run(async move { lidarr::lookup(&a2, &term).await }).await;
            while let Some(c) = results.first_child() {
                results.remove(&c);
                crate::ui::release::removed(&c);
            }
            match r {
                Err(e) => results.append(&w::empty("dialog-error-symbolic", &crate::ui::util::humanize(&e), None)),
                Ok(list) if list.is_empty() => results.append(&w::empty("system-search-symbolic", t("Nothing found"), None)),
                Ok(list) => {
                    let lb = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list", "group-body"]).build();
                    for a in list {
                        let b = gtk::Box::new(gtk::Orientation::Vertical, 3);
                        b.set_margin_start(14);
                        b.set_margin_end(14);
                        b.set_margin_top(10);
                        b.set_margin_bottom(10);
                        b.append(&gtk::Label::builder().label(&a.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["heading"]).build());
                        let g = a.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                        let meta = [a.artist_type.clone(), a.disambiguation.clone(), Some(g).filter(|x| !x.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                        if !meta.is_empty() {
                            b.append(&w::text(&meta, &["dim-label", "caption"]));
                        }
                        if let Some(o) = &a.overview {
                            let l = w::text(o, &["caption"]);
                            l.set_lines(3);
                            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
                            b.append(&l);
                        }
                        if a.in_library_id.is_some() {
                            let c = w::chip(t("In your library"), "ok");
                            c.set_halign(gtk::Align::Start);
                            b.append(&c);
                        }
                        let (win, api, sid) = (win.clone(), api.clone(), sid.clone());
                        lb.append(&tap_row(&b, move || match a.in_library_id {
                            Some(id) => super::open_artist(&win, &sid, id),
                            None => add_sheet(&win, &api, &a),
                        }));
                    }
                    let col = w::column();
                    col.append(&lb);
                    results.append(&w::scroll(&col));
                }
            }
        });
    });
    win.push(&page);
    entry.grab_focus();
}

struct Choices {
    profiles: Vec<Profile>,
    metadata: Vec<Profile>,
    folders: Vec<RootFolder>,
    tags: Vec<Tag>,
}

fn add_sheet(win: &Window, api: &Api, a: &LookupArtist) {
    let d = adw::Dialog::builder().title(&a.name).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_margin_bottom(18);
    body.append(&w::loading());
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(640).child(&body).build()));
    d.set_child(Some(&tv));
    // (Its rows come later, so it follows their height.)
    crate::ui::sheet::follow(&d, 440);
    crate::ui::says::says(&d);
    d.present(Some(win.widget()));
    let (win, api, a, d) = (win.clone(), api.clone(), a.clone(), d.clone());
    let api2 = api.clone();
    w::spawn(
        &win.clone(),
        async move {
            Ok(Choices {
                profiles: arr::profiles(&api2).await.unwrap_or_default(),
                metadata: arr::metadata_profiles(&api2).await.unwrap_or_default(),
                folders: arr::root_folders(&api2).await.unwrap_or_default(),
                tags: arr::tags(&api2).await.unwrap_or_default(),
            })
        },
        move |c| {
            while let Some(x) = body.first_child() {
                body.remove(&x);
                crate::ui::release::removed(&x);
            }
            let opts = Rc::new(RefCell::new(AddOptions {
                quality_profile_id: c.profiles.first().map(|p| p.id).unwrap_or(0),
                metadata_profile_id: c.metadata.first().map(|p| p.id).unwrap_or(0),
                root_folder_path: c.folders.first().map(|f| f.path.clone()).unwrap_or_default(),
                monitor: "all".into(),
                monitor_new_items: "all".into(),
                search_missing: true,
                tags: vec![],
            }));
            let g = w::Group::new(None);
            let o = opts.borrow();
            let o1 = opts.clone();
            g.add(&w::choice_row(&win, t("Quality profile"), Some("emblem-system-symbolic"), c.profiles.iter().map(|p| (p.id, p.name.clone())).collect(), o.quality_profile_id, move |v| o1.borrow_mut().quality_profile_id = v));
            let o2 = opts.clone();
            g.add(&w::choice_row(&win, t("Metadata profile"), Some("preferences-other-symbolic"), c.metadata.iter().map(|p| (p.id, p.name.clone())).collect(), o.metadata_profile_id, move |v| o2.borrow_mut().metadata_profile_id = v));
            let folders = c
                .folders
                .iter()
                .map(|x| (x.path.clone(), match x.free_space {
                    Some(fs) => f("{a0} · {a1}", &[("a0", &x.path), ("a1", &f("{a0} free", &[("a0", &fmt::bytes(fs))]))]),
                    None => x.path.clone(),
                }))
                .collect();
            let o3 = opts.clone();
            g.add(&w::choice_row(&win, t("Root folder"), Some("folder-symbolic"), folders, o.root_folder_path.clone(), move |v| o3.borrow_mut().root_folder_path = v));
            let o4 = opts.clone();
            g.add(&w::choice_row(&win, t("Monitor"), Some("view-reveal-symbolic"), MONITOR.iter().map(|v| (v.to_string(), monitor_label(v))).collect(), "all".to_string(), move |v| o4.borrow_mut().monitor = v));
            let o5 = opts.clone();
            g.add(&w::choice_row(&win, t("Monitor new albums"), Some("starred-symbolic"), ["all", "new", "none"].iter().map(|v| (v.to_string(), new_items_label(v))).collect(), "all".to_string(), move |v| o5.borrow_mut().monitor_new_items = v));
            let tags_row = w::nav_row(t("Tags"), Some(t("None")), Some("user-bookmarks-symbolic"), || {});
            let (o6, w6, all_tags, tr) = (opts.clone(), win.clone(), c.tags.clone(), tags_row.clone());
            tags_row.connect_activated(move |_| {
                let (o7, tr, at) = (o6.clone(), tr.clone(), all_tags.clone());
                let cur = o6.borrow().tags.clone();
                tags_dialog(&w6, &all_tags, &cur, move |chosen| {
                    let names = chosen.iter().filter_map(|id| at.iter().find(|x| x.id == *id).map(|x| x.label.clone())).collect::<Vec<_>>().join(", ");
                    tr.set_subtitle(&gtk::glib::markup_escape_text(if names.is_empty() { t("None") } else { &names }));
                    o7.borrow_mut().tags = chosen;
                });
            });
            g.add(&tags_row);
            let o8 = opts.clone();
            g.add(&w::switch_row(t("Search for missing albums"), Some(t("Start searching as soon as the artist is added")), None, true, move |on| o8.borrow_mut().search_missing = on));
            drop(o);
            body.append(&g.root);
            let ready = !c.profiles.is_empty() && !c.metadata.is_empty() && !c.folders.is_empty();
            let (w9, api9, a9, d9, o9) = (win.clone(), api.clone(), a.clone(), d.clone(), opts.clone());
            let btn = w::cta(t("Add to Lidarr"), None, move |b| {
                b.set_sensitive(false);
                let (api, a, w10, d10, b2) = (api9.clone(), a9.clone(), w9.clone(), d9.clone(), b.clone());
                let o = o9.borrow();
                let opts = AddOptions {
                    quality_profile_id: o.quality_profile_id,
                    metadata_profile_id: o.metadata_profile_id,
                    root_folder_path: o.root_folder_path.clone(),
                    monitor: o.monitor.clone(),
                    monitor_new_items: o.monitor_new_items.clone(),
                    search_missing: o.search_missing,
                    tags: o.tags.clone(),
                };
                let sid = api.server().id.clone();
                rt::spawn_local(async move {
                    match rt::run(async move { lidarr::add(&api, &a, &opts).await }).await {
                        Ok(id) => {
                            w10.toast(t("Added to Lidarr"));
                            d10.close();
                            match id {
                                Some(id) => super::open_artist(&w10, &sid, id),
                                None => w10.pop(),
                            }
                        }
                        Err(e) => {
                            b2.set_sensitive(true);
                            w10.toast(&crate::ui::util::humanize(&e));
                        }
                    }
                });
            });
            btn.set_sensitive(ready);
            btn.set_margin_start(18);
            btn.set_margin_end(18);
            body.append(&btn);
        },
    );
}
