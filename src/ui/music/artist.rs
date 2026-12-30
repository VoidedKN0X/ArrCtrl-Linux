// SPDX-License-Identifier: GPL-3.0-only
//! One Lidarr artist: artwork, actions, albums (monitor, search), settings and history (ArtistScreen.kt).

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use serde_json::json;

use crate::api::arr::{self, HistoryItem, Profile, Tag};
use crate::api::lidarr::{self, Album, Artist};
use crate::api::{Api, ApiError};
use crate::data::servers;
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::ui::window::Window;
use crate::ui::{images, widgets as w};

use super::{action_button, history_label, new_items_label, square, tags_dialog, tap_row};

struct Data {
    artist: Option<Artist>,
    albums: Vec<Album>,
    history: Vec<HistoryItem>,
    profiles: Vec<Profile>,
    metadata: Vec<Profile>,
    tags: Vec<Tag>,
}

async fn load(api: Api, id: i64) -> anyhow::Result<Data> {
    let artist = match lidarr::artist_by_id(&api, id).await {
        Ok(a) => a,
        Err(e) if e.downcast_ref::<ApiError>().is_some_and(|a| a.status == 404) => None,
        Err(e) => return Err(e),
    };
    Ok(Data {
        artist,
        albums: lidarr::albums(&api, id).await.unwrap_or_default(),
        history: lidarr::history(&api, id).await.unwrap_or_default(),
        profiles: arr::profiles(&api).await.unwrap_or_default(),
        metadata: arr::metadata_profiles(&api).await.unwrap_or_default(),
        tags: arr::tags(&api).await.unwrap_or_default(),
    })
}

pub fn open(win: &Window, server_id: &str, artist_id: i64) {
    let Some(server) = servers::by_id(server_id) else {
        let (p, _) = w::page("", &w::empty("dialog-error-symbolic", t("This server no longer exists."), None));
        win.push(&p);
        return;
    };
    let api = Api::new(&server);
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let (page, header) = w::page("", &holder);
    let show_all = Rc::new(Cell::new(false));
    let loader_cell: Rc<std::cell::RefCell<Option<Rc<w::Loader<Data>>>>> = Rc::new(std::cell::RefCell::new(None));
    let reload: Rc<dyn Fn()> = {
        let lc = loader_cell.clone();
        Rc::new(move || {
            let l = lc.borrow().clone();
            if let Some(l) = l {
                l.reload();
            }
        })
    };
    let (api2, win2, page2, reload2) = (api.clone(), win.clone(), page.clone(), reload.clone());
    let loader = w::Loader::new(move || load(api2.clone(), artist_id), move |d| build(&win2, &page2, &api, d, &show_all, &reload2));
    loader_cell.replace(Some(loader.clone()));
    holder.append(&loader.stack);
    let r = reload.clone();
    header.pack_end(&w::icon_button("view-refresh-symbolic", t("Refresh"), move |_| r()));
    let first = Cell::new(true);
    page.connect_shown(move |_| {
        if !first.replace(false) {
            reload();
        }
    });
    win.push(&page);
}

/// Runs an action, says `done`, and loads the artist again.
fn act(win: &Window, fut: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static, done: &str, reload: &Rc<dyn Fn()>) {
    let r = reload.clone();
    w::act(win, fut, done, move || r());
}

fn build(win: &Window, page: &adw::NavigationPage, api: &Api, d: Data, show_all: &Rc<Cell<bool>>, reload: &Rc<dyn Fn()>) -> gtk::Widget {
    let Some(a) = d.artist else {
        return w::empty("dialog-error-symbolic", t("This artist is no longer in Lidarr."), None).upcast();
    };
    page.set_title(&a.name);
    let server = a.server.clone();
    let col = w::column();
    col.append(&images::backdrop_faded(&server, &lidarr::fanart(a.id), 200));

    // Poster, name and what it is.
    let top = images::detail_head();
    top.append(&square(&server, &lidarr::poster(a.id, true), 110));
    let info = gtk::Box::new(gtk::Orientation::Vertical, 4);
    info.set_valign(gtk::Align::End);
    info.append(&gtk::Label::builder().label(&a.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-2"]).build());
    let genres = a.genres.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
    let meta = [a.artist_type.clone(), a.disambiguation.clone(), Some(genres).filter(|g| !g.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    if !meta.is_empty() {
        info.append(&w::text(&meta, &["dim-label", "caption"]));
    }
    let chips = adw::WrapBox::builder().child_spacing(6).line_spacing(4).build();
    chips.append(&w::chip(if a.status == "ended" { t("Ended") } else { t("Continuing") }, ""));
    if !a.monitored {
        chips.append(&w::chip(t("Unmonitored"), ""));
    }
    chips.append(&gtk::Label::builder().label(format!("{}/{}", a.track_file_count, a.track_count)).css_classes(["mono"]).build());
    info.append(&chips);
    if let (Some(n), Some(d)) = (&a.next_album, a.next_album_date) {
        info.append(&w::text(&f("Next: {a0}, {a1}", &[("a0", n), ("a1", &fmt::date(d))]), &["accent-text", "caption"]));
    }
    top.append(&info);
    col.append(&top);

    // Search monitored, Refresh, Delete.
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    actions.set_margin_start(10);
    actions.set_margin_top(8);
    let (w1, api1, id, r1) = (win.clone(), api.clone(), a.id, reload.clone());
    actions.append(&action_button("system-search-symbolic", t("Search monitored"), false, move || {
        let api = api1.clone();
        act(&w1, async move { lidarr::search_artist(&api, id).await }, t("Search started"), &r1);
    }));
    let (w2, api2, r2) = (win.clone(), api.clone(), reload.clone());
    actions.append(&action_button("view-refresh-symbolic", t("Refresh"), false, move || {
        let api = api2.clone();
        act(&w2, async move { lidarr::refresh(&api, id).await }, t("Refresh started"), &r2);
    }));
    let (w3, api3, name) = (win.clone(), api.clone(), a.name.clone());
    actions.append(&action_button("user-trash-symbolic", t("Delete"), true, move || {
        let (w4, api) = (w3.clone(), api3.clone());
        w::confirm_checks(
            &w3,
            &f("Delete {a0}?", &[("a0", &name)]),
            None,
            vec![(t("Also delete the artist's folder and files").into(), false), (t("Don't add it again from import lists").into(), false)],
            t("Delete"),
            true,
            move |c| {
                let (api, w5) = (api.clone(), w4.clone());
                let (files, excl) = (c[0], c[1]);
                w::act(&w4, async move { lidarr::delete(&api, id, files, excl).await }, t("Artist deleted"), move || w5.pop());
            },
        );
    }));
    col.append(&w::sideways(&actions));
    if let Some(o) = &a.overview {
        let l = w::text(o, &[]);
        l.set_lines(8);
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        l.set_margin_start(14);
        l.set_margin_end(14);
        l.set_margin_top(4);
        col.append(&l);
    }

    // Albums: monitored first; the rest on request.
    let albums = w::Group::new(Some(t("Albums")));
    if d.albums.is_empty() {
        albums.add(&w::row(t("No albums"), Some(t("The metadata profile may leave out this artist's releases. Try Refresh.")), None));
    } else {
        let monitored: Vec<&Album> = d.albums.iter().filter(|x| x.monitored).collect();
        let all = show_all.get();
        let shown: Vec<&Album> = if all || monitored.is_empty() { d.albums.iter().collect() } else { monitored };
        for al in &shown {
            albums.add(&album_row(win, api, al, reload));
        }
        let hidden = d.albums.len() - shown.len();
        if hidden > 0 || (all && d.albums.iter().any(|x| !x.monitored)) {
            let (sa, r) = (show_all.clone(), reload.clone());
            let sub = if !all { Some(p("{n} more album that isn't monitored", "{n} more albums that aren't monitored", hidden as i64, &[])) } else { None };
            albums.add(&w::button_row(if all { t("Show only monitored albums") } else { t("Show all albums") }, sub.as_deref(), None, move || {
                sa.set(!sa.get());
                r();
            }));
        }
    }
    col.append(&albums.root);

    // Settings.
    let set = w::Group::new(Some(t("Settings")));
    let (w5, api5, a5, r5) = (win.clone(), api.clone(), a.clone(), reload.clone());
    set.add(&w::switch_row(t("Monitored"), Some(if a.monitored { t("Lidarr looks for this artist's monitored albums") } else { t("Lidarr doesn't look for anything from this artist") }), None, a.monitored, move |on| {
        let (api, a) = (api5.clone(), a5.clone());
        act(&w5, async move { lidarr::update(&api, &a, "monitored", json!(on)).await }, if on { t("Monitored") } else { t("Unmonitored") }, &r5);
    }));
    let opts = ["all", "new", "none"].iter().map(|v| (v.to_string(), new_items_label(v))).collect();
    let (w6, api6, a6, r6) = (win.clone(), api.clone(), a.clone(), reload.clone());
    set.add(&w::choice_row(win, t("Monitor new albums"), Some("starred-symbolic"), opts, a.monitor_new_items.clone(), move |v| {
        let (api, a) = (api6.clone(), a6.clone());
        act(&w6, async move { lidarr::update(&api, &a, "monitorNewItems", json!(v)).await }, t("Saved"), &r6);
    }));
    for (title, list, current, key, icon) in [
        (t("Quality profile"), &d.profiles, a.quality_profile_id, "qualityProfileId", "emblem-system-symbolic"),
        (t("Metadata profile"), &d.metadata, a.metadata_profile_id, "metadataProfileId", "preferences-other-symbolic"),
    ] {
        let opts: Vec<(i64, String)> = list.iter().map(|x| (x.id, x.name.clone())).collect();
        let (w7, api7, a7, r7) = (win.clone(), api.clone(), a.clone(), reload.clone());
        set.add(&w::choice_row(win, title, Some(icon), opts, current, move |id| {
            let (api, a) = (api7.clone(), a7.clone());
            act(&w7, async move { lidarr::update(&api, &a, key, json!(id)).await }, t("Saved"), &r7);
        }));
    }
    let tag_names = a.tags.iter().filter_map(|id| d.tags.iter().find(|x| x.id == *id).map(|x| x.label.clone())).collect::<Vec<_>>().join(", ");
    let (w8, api8, a8, r8, tags) = (win.clone(), api.clone(), a.clone(), reload.clone(), d.tags.clone());
    set.add(&w::nav_row(t("Tags"), Some(if tag_names.is_empty() { t("None") } else { &tag_names }), Some("bookmark-new-symbolic"), move || {
        let (w9, api, a, r) = (w8.clone(), api8.clone(), a8.clone(), r8.clone());
        tags_dialog(&w8, &tags, &a8.tags, move |chosen| {
            let (api, a) = (api.clone(), a.clone());
            act(&w9, async move { lidarr::update(&api, &a, "tags", json!(chosen)).await }, t("Saved"), &r);
        });
    }));
    if let Some(path) = &a.path {
        set.add(&w::row(t("Path"), Some(path), Some("folder-symbolic")));
    }
    if a.size_on_disk > 0 {
        set.add(&w::value_row(t("Size on disk"), &fmt::bytes(a.size_on_disk)));
    }
    col.append(&set.root);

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

fn album_row(win: &Window, api: &Api, al: &Album, reload: &Rc<dyn Fn()>) -> gtk::ListBoxRow {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.set_margin_start(4);
    row.set_margin_end(12);
    row.set_margin_top(6);
    row.set_margin_bottom(6);
    let toggle = gtk::Button::builder()
        .icon_name(if al.monitored { "starred-symbolic" } else { "non-starred-symbolic" })
        .tooltip_text(if al.monitored { t("Stop monitoring album") } else { t("Monitor album") })
        .css_classes(["flat", "circular"])
        .valign(gtk::Align::Center)
        .build();
    if al.monitored {
        toggle.add_css_class("accent-text");
    }
    let (w1, api1, id, on, r1) = (win.clone(), api.clone(), al.id, !al.monitored, reload.clone());
    toggle.connect_clicked(move |_| {
        let api = api1.clone();
        act(&w1, async move { lidarr::set_albums_monitored(&api, &[id], on).await }, if on { t("Monitored") } else { t("Unmonitored") }, &r1);
    });
    row.append(&toggle);
    row.append(&square(api.server(), &lidarr::cover(al.id), 44));
    let col = gtk::Box::new(gtk::Orientation::Vertical, 3);
    col.set_hexpand(true);
    col.set_valign(gtk::Align::Center);
    col.append(&gtk::Label::builder().label(&al.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).build());
    let meta = [al.year().map(|y| y.to_string()), al.album_type.clone(), (al.track_count > 0).then(|| format!("{}/{}", al.track_file_count, al.track_count))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    col.append(&gtk::Label::builder().label(meta).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).xalign(0.0).css_classes(["mono", "dim-label", "caption"]).build());
    if al.monitored && al.track_count > 0 {
        col.append(&w::progress(al.progress(), if al.complete() { "" } else { "accent" }));
    }
    row.append(&col);
    let (w2, api2, al2, r2) = (win.clone(), api.clone(), al.clone(), reload.clone());
    tap_row(&row, move || album_sheet(&w2, &api2, &al2, &r2))
}

/// The album's details, with search and monitoring (AlbumSheet).
fn album_sheet(win: &Window, api: &Api, al: &Album, reload: &Rc<dyn Fn()>) {
    let d = adw::Dialog::builder().title(&al.title).content_width(420).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_margin_bottom(18);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    top.set_margin_start(18);
    top.set_margin_end(18);
    top.append(&square(api.server(), &lidarr::cover(al.id), 96));
    let info = gtk::Box::new(gtk::Orientation::Vertical, 4);
    info.append(&gtk::Label::builder().label(&al.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["title-3"]).build());
    if let Some(x) = &al.disambiguation {
        info.append(&w::text(x, &["dim-label", "caption"]));
    }
    let types = al.album_type.iter().chain(al.secondary_types.iter()).cloned().collect::<Vec<_>>().join(", ");
    let l1 = [al.release_date.map(fmt::date), Some(types).filter(|x| !x.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    info.append(&w::text(&l1, &["mono", "dim-label", "caption"]));
    let l2 = [
        (al.track_count > 0).then(|| f("{a0}/{a1} tracks", &[("a0", &al.track_file_count), ("a1", &al.track_count)])),
        (al.size_on_disk > 0).then(|| fmt::bytes(al.size_on_disk)),
        al.duration_ms.map(|ms| f("{a0} min", &[("a0", &(ms / 60_000))])),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    info.append(&w::text(&l2, &["mono", "caption"]));
    top.append(&info);
    body.append(&top);
    let g = w::Group::new(None);
    let (w1, api1, d1, id, r1) = (win.clone(), api.clone(), d.clone(), al.id, reload.clone());
    g.add(&w::button_row(t("Search"), Some(t("Ask your indexers for this album now")), Some("system-search-symbolic"), move || {
        let api = api1.clone();
        d1.close();
        act(&w1, async move { lidarr::search_albums(&api, &[id]).await }, t("Search started"), &r1);
    }));
    let (w2, api2, d2, r2) = (win.clone(), api.clone(), d.clone(), reload.clone());
    g.add(&w::switch_row(t("Monitored"), Some(if al.monitored { t("Lidarr looks for this album") } else { t("Lidarr doesn't look for this album") }), None, al.monitored, move |on| {
        let api = api2.clone();
        d2.close();
        act(&w2, async move { lidarr::set_albums_monitored(&api, &[id], on).await }, if on { t("Monitored") } else { t("Unmonitored") }, &r2);
    }));
    body.append(&g.root);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).child(&body).build()));
    d.set_child(Some(&tv));
    crate::ui::says::says(&d);
    d.present(Some(win.widget()));
}
