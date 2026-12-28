// SPDX-License-Identifier: GPL-3.0-only
//! A movie's page (MovieScreen.kt): artwork and facts, actions, settings, file, subtitles, release
//! dates and history.

use std::rc::Rc;

use adw::prelude::*;
use serde_json::json;

use crate::api::arr::{self, HistoryItem, HistoryKind, Profile, RootFolder, Tag};
use crate::api::radarr::{self, Movie};
use crate::api::{Api, ApiError};
use crate::data::servers::{self, Server};
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets as w;
use crate::ui::window::Window;

const AVAILABILITY: [&str; 3] = ["announced", "inCinemas", "released"];

pub fn availability_label(v: &str) -> &'static str {
    match v {
        "announced" => t("Announced"),
        "inCinemas" => t("In cinemas"),
        _ => t("Released"),
    }
}

pub fn history_label(k: HistoryKind) -> &'static str {
    match k {
        HistoryKind::Grabbed => t("Grabbed"),
        HistoryKind::Imported => t("Imported"),
        HistoryKind::Failed => t("Failed"),
        HistoryKind::Deleted => t("Deleted"),
        HistoryKind::Renamed => t("Renamed"),
        HistoryKind::Ignored => t("Ignored"),
        HistoryKind::Other => t("Event"),
    }
}

/// Tag picker (TagsPicker); `on` gets the chosen ids.
pub fn tags_picker(win: &Window, all: &[Tag], chosen: &[i64], on: impl Fn(Vec<i64>) + 'static) {
    if all.is_empty() {
        w::message(win, t("Tags"), t("No tags yet. Create them in the web UI."));
        return;
    }
    let mut sorted = all.to_vec();
    sorted.sort_by_key(|t| t.label.to_lowercase());
    let checks = sorted.iter().map(|t| (t.label.clone(), chosen.contains(&t.id))).collect();
    w::confirm_checks(win, t("Tags"), None, checks, t("Save"), false, move |c| {
        on(sorted.iter().zip(c).filter(|(_, on)| *on).map(|(t, _)| t.id).collect());
    });
}

/// Whether a Ctrl app is installed (its desktop entry exists).
pub fn ctrl_app(id: &str) -> bool {
    let name = format!("applications/{id}.desktop");
    std::iter::once(gtk::glib::user_data_dir()).chain(gtk::glib::system_data_dirs()).any(|d| d.join(&name).exists())
}

/// Opens a Ctrl app's link (jellyctrl://, seerrctrl://).
pub fn open_link(win: &Window, uri: &str) {
    crate::ui::lock::expect_return();
    if gtk::gio::AppInfo::launch_default_for_uri(uri, gtk::gio::AppLaunchContext::NONE).is_err() {
        w::open_url(win, uri);
    }
}

fn q(s: &str) -> String {
    crate::api::enc(s)
}

struct Data {
    movie: Movie,
    history: Vec<HistoryItem>,
    profiles: Vec<Profile>,
    folders: Vec<RootFolder>,
    tags: Vec<Tag>,
}

pub fn open_movie(win: &Window, server_id: &str, movie_id: i64) {
    let Some(server) = servers::by_id(server_id) else {
        let (p, _) = w::page("", &w::empty("dialog-error-symbolic", t("This server no longer exists."), None));
        win.push(&p);
        return;
    };
    let stack = gtk::Stack::builder().vexpand(true).build();
    stack.add_named(&w::loading(), Some("loading"));
    let (page, _) = w::page("", &stack);
    win.push(&page);
    let ctx = Rc::new((win.clone(), server, movie_id, stack, page));
    load(&ctx);
}

type Ctx = Rc<(Window, Server, i64, gtk::Stack, adw::NavigationPage)>;

fn load(ctx: &Ctx) {
    let (_, server, id, _, _) = &**ctx;
    let api = Api::new(server);
    let id = *id;
    let ctx = ctx.clone();
    rt::spawn_local(async move {
        let r = rt::run(async move {
            let m = radarr::get(&api, id).await;
            let h = radarr::history(&api, id).await.unwrap_or_default();
            let p = arr::profiles(&api).await.unwrap_or_default();
            let fo = arr::root_folders(&api).await.unwrap_or_default();
            let tg = arr::tags(&api).await.unwrap_or_default();
            m.map(|m| m.map(|movie| Data { movie, history: h, profiles: p, folders: fo, tags: tg }))
        })
        .await;
        let (win, _, _, stack, page) = &*ctx;
        let show = |name: &str, wdg: gtk::Widget| {
            if let Some(old) = stack.child_by_name(name) {
                stack.remove(&old);
                // Never shown again: its handlers go with it (release.rs).
                crate::ui::release::removed(&old);
            }
            stack.add_named(&wdg, Some(name));
            stack.set_visible_child_name(name);
        };
        match r {
            Ok(Some(d)) => {
                page.set_title(&d.movie.title);
                show("content", build(&ctx, d));
            }
            Err(e) if e.downcast_ref::<ApiError>().map(|a| a.status) != Some(404) => {
                let c2 = ctx.clone();
                show("error", w::error_view(&e, move || load(&c2)).upcast());
            }
            _ => show("gone", w::empty("dialog-error-symbolic", t("This movie is no longer in Radarr."), None).upcast()),
        }
        let _ = win;
    });
}

/// Runs an action, toasts `done` and loads the page again.
fn act(ctx: &Ctx, done: &str, job: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static) {
    let c2 = ctx.clone();
    w::act(&ctx.0, job, done, move || load(&c2));
}

/// The text in lines of about ten letters. (A label that wraps by itself loses its last line in a row
/// that scrolls sideways: the row takes the height of one line.)
pub(crate) fn short_lines(text: &str) -> String {
    let mut out = String::new();
    let mut n = 0;
    for w in text.split(' ') {
        let len = w.chars().count();
        if n > 0 {
            out.push(if n + 1 + len > 11 { '\n' } else { ' ' });
            n = if n + 1 + len > 11 { 0 } else { n + 1 };
        }
        out.push_str(w);
        n += len;
    }
    out
}

fn action_button(icon: &str, label: &str, danger: bool, on: impl Fn() + 'static) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.set_width_request(76);
    let btn = gtk::Button::builder().icon_name(icon).tooltip_text(label).css_classes(["square-button"]).halign(gtk::Align::Center).build();
    let l = gtk::Label::builder().label(short_lines(label)).justify(gtk::Justification::Center).css_classes(["caption"]).build();
    if danger {
        btn.add_css_class("error-text");
        l.add_css_class("error-text");
    }
    btn.connect_clicked(move |_| on());
    b.append(&btn);
    b.append(&l);
    b.upcast()
}

fn build(ctx: &Ctx, d: Data) -> gtk::Widget {
    let (win, server, _, _, _) = &**ctx;
    let m = d.movie.clone();
    let body = w::column();

    // Artwork and facts.
    body.append(&crate::ui::images::backdrop_faded(server, &radarr::fanart(m.id), 200));
    let head = crate::ui::images::detail_head();
    let poster = crate::ui::images::poster_fixed(server, &radarr::poster(m.id, true), 110);
    poster.set_valign(gtk::Align::End);
    head.append(&poster);
    let facts = gtk::Box::new(gtk::Orientation::Vertical, 4);
    facts.set_valign(gtk::Align::End);
    facts.append(&w::text(&m.title, &["title-2"]));
    let line = [m.year.map(|y| y.to_string()), m.runtime.map(|r| f("{a0} min", &[("a0", &r)])), m.certification.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    if !line.is_empty() {
        facts.append(&w::text(&line, &["dim-label"]));
    }
    if !m.genres.is_empty() {
        facts.append(&w::text(&m.genres.iter().take(3).cloned().collect::<Vec<_>>().join(", "), &["dim-label", "caption"]));
    }
    let ratings = [
        m.imdb_rating.map(|r| fmt::decimal(&f("IMDb {a0}", &[("a0", &format!("{r:.1}"))]))),
        m.tmdb_rating.map(|r| fmt::decimal(&f("TMDB {a0}", &[("a0", &format!("{r:.1}"))]))),
        m.rotten_tomatoes.map(|r| f("RT {a0}%", &[("a0", &(r as i64))])),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if !ratings.is_empty() {
        facts.append(&w::text(&ratings.join("  "), &["caption", "heading"]));
    }
    let chips = adw::WrapBox::builder().child_spacing(6).line_spacing(4).build();
    chips.append(&super::badge_chip(super::badge(&m, false)));
    if !m.monitored {
        chips.append(&w::chip(t("Unmonitored"), ""));
    }
    facts.append(&chips);
    head.append(&facts);
    body.append(&head);

    // Actions.
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    actions.set_margin_start(12);
    actions.set_margin_end(12);
    actions.set_margin_top(12);
    actions.set_margin_bottom(8);
    let api = Api::new(server);
    {
        let (c, api, id) = (ctx.clone(), api.clone(), m.id);
        actions.append(&action_button("system-search-symbolic", t("Search"), false, move || {
            let api = api.clone();
            act(&c, t("Search started"), async move { radarr::search(&api, &[id]).await });
        }));
    }
    {
        let (win, server, m2) = (win.clone(), server.clone(), m.clone());
        actions.append(&action_button("edit-find-symbolic", t("Interactive"), false, move || {
            crate::ui::releases::open(&win, server.clone(), m2.title.clone(), format!("/release?movieId={}", m2.id));
        }));
    }
    {
        let (c, api, id) = (ctx.clone(), api.clone(), m.id);
        actions.append(&action_button("view-refresh-symbolic", t("Refresh"), false, move || {
            let api = api.clone();
            act(&c, t("Refresh started"), async move { radarr::refresh(&api, &[id]).await });
        }));
    }
    if m.has_file {
        let (c, api, id) = (ctx.clone(), api.clone(), m.id);
        actions.append(&action_button("document-edit-symbolic", t("Rename"), false, move || rename(&c, &api, id)));
    }
    if m.has_file && ctrl_app("com.vknxworks.JellyCtrl") {
        let mut link = format!("jellyctrl://item?type=movie");
        if let Some(id) = m.tmdb_id {
            link.push_str(&format!("&tmdb={id}"));
        }
        if let Some(id) = &m.imdb_id {
            link.push_str(&format!("&imdb={}", q(id)));
        }
        link.push_str(&format!("&title={}", q(&m.title)));
        if let Some(y) = m.year {
            link.push_str(&format!("&year={y}"));
        }
        let win = win.clone();
        actions.append(&action_button("media-playback-start-symbolic", t("Play in JellyCtrl"), false, move || open_link(&win, &link)));
    }
    if let Some(tmdb) = m.tmdb_id.filter(|_| ctrl_app("com.vknxworks.SeerrCtrl")) {
        let win = win.clone();
        actions.append(&action_button("send-to-symbolic", t("Open in SeerrCtrl"), false, move || open_link(&win, &format!("seerrctrl://movie/{tmdb}"))));
    }
    {
        let (c, api, m2) = (ctx.clone(), api.clone(), m.clone());
        actions.append(&action_button("user-trash-symbolic", t("Delete"), true, move || {
            let (c2, api) = (c.clone(), api.clone());
            let checks = vec![(t("Also delete the movie's folder and files").to_string(), false), (t("Don't add it again from import lists").to_string(), false)];
            let id = m2.id;
            w::confirm_checks(&c.0, &f("Delete {a0}?", &[("a0", &m2.title)]), None, checks, t("Delete"), true, move |ch| {
                let (api, files, excl) = (api.clone(), ch[0], ch[1]);
                let w2 = c2.0.clone();
                w::act(&c2.0, async move { radarr::delete(&api, id, files, excl).await }, t("Movie deleted"), move || w2.pop());
            });
        }));
    }
    body.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).child(&actions).build());

    if let Some(o) = &m.overview {
        let l = w::text(o, &[]);
        l.set_margin_start(18);
        l.set_margin_end(18);
        l.set_margin_top(4);
        body.append(&l);
    }

    // Settings.
    let g = w::Group::new(Some(t("Settings")));
    {
        let (c, api, m2) = (ctx.clone(), api.clone(), m.clone());
        g.add(&w::switch_row(t("Monitored"), Some(if m.monitored { t("Radarr looks for this movie and upgrades it") } else { t("Radarr leaves this movie alone") }), None, m.monitored, move |on| {
            let (api, m3) = (api.clone(), m2.clone());
            act(&c, if on { t("Monitored") } else { t("Unmonitored") }, async move { radarr::update(&api, &m3, false, vec![("monitored", json!(on))]).await });
        }));
    }
    {
        let (c, api, m2) = (ctx.clone(), api.clone(), m.clone());
        let opts = d.profiles.iter().map(|p| (p.id, p.name.clone())).collect();
        g.add(&w::choice_row(win, t("Quality profile"), None, opts, m.quality_profile_id, move |id| {
            let (api, m3) = (api.clone(), m2.clone());
            act(&c, t("Saved"), async move { radarr::update(&api, &m3, false, vec![("qualityProfileId", json!(id))]).await });
        }));
    }
    {
        let (c, api, m2) = (ctx.clone(), api.clone(), m.clone());
        let opts = AVAILABILITY.iter().map(|a| (a.to_string(), availability_label(a).to_string())).collect();
        g.add(&w::choice_row(win, t("Minimum availability"), None, opts, m.minimum_availability.clone(), move |v| {
            let (api, m3) = (api.clone(), m2.clone());
            act(&c, t("Saved"), async move { radarr::update(&api, &m3, false, vec![("minimumAvailability", json!(v))]).await });
        }));
    }
    {
        let mut paths: Vec<String> = d.folders.iter().map(|f| f.path.clone()).collect();
        if let Some(p) = &m.root_folder_path {
            if !paths.contains(p) {
                paths.push(p.clone());
            }
        }
        let opts = paths.iter().map(|p| (p.clone(), p.clone())).collect();
        let (c, api, m2) = (ctx.clone(), api.clone(), m.clone());
        g.add(&w::choice_row(win, t("Root folder"), Some("folder-symbolic"), opts, m.root_folder_path.clone().unwrap_or_default(), move |path| {
            if Some(&path) == m2.root_folder_path.as_ref() {
                return;
            }
            let dlg = adw::AlertDialog::new(Some(t("Move files?")), Some(&f("Move the movie's files to {a0} too, or only change where Radarr expects them?", &[("a0", &path)])));
            dlg.add_responses(&[("cancel", t("Cancel")), ("no", t("Don't move")), ("move", t("Move files"))]);
            dlg.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
            dlg.set_response_appearance("move", adw::ResponseAppearance::Suggested);
            dlg.set_close_response("cancel");
            let (c2, api, id) = (c.clone(), api.clone(), m2.id);
            dlg.connect_response(None, move |_, r| {
                if r == "cancel" {
                    return;
                }
                let (api, path, mv) = (api.clone(), path.clone(), r == "move");
                act(&c2, t("Saved"), async move { radarr::editor(&api, &[id], json!({ "rootFolderPath": path, "moveFiles": mv })).await });
            });
            dlg.present(Some(c.0.widget()));
        }));
    }
    {
        let names: Vec<String> = m.tags.iter().filter_map(|id| d.tags.iter().find(|t| t.id == *id).map(|t| t.label.clone())).collect();
        let shown = if names.is_empty() { t("None").to_string() } else { names.join(", ") };
        let (c, api, m2, all) = (ctx.clone(), api.clone(), m.clone(), d.tags.clone());
        g.add(&w::nav_row(t("Tags"), Some(&shown), None, move || {
            let (c2, api, m3) = (c.clone(), api.clone(), m2.clone());
            tags_picker(&c.0, &all, &m2.tags, move |chosen| {
                let (api, m4) = (api.clone(), m3.clone());
                act(&c2, t("Saved"), async move { radarr::update(&api, &m4, false, vec![("tags", json!(chosen))]).await });
            });
        }));
    }
    if let Some(p) = &m.path {
        g.add(&w::row(t("Path"), Some(p), None));
    }
    body.append(&g.root);

    // The file.
    if let Some(file) = &m.file {
        let g = w::Group::new(Some(t("File")));
        if let Some(rp) = &file.relative_path {
            let r = w::row(rp, None, None);
            r.add_css_class("dim-label");
            g.add(&r);
        }
        if let Some(qn) = &file.quality {
            g.add(&w::value_row(t("Quality"), &if file.cutoff_not_met { format!("{qn} · {}", t("upgrade wanted")) } else { qn.clone() }));
        }
        g.add(&w::value_row(t("Size"), &fmt::bytes(file.size)));
        let video = [file.resolution.clone(), file.video_codec.clone(), file.video_dynamic_range.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        if !video.is_empty() {
            g.add(&w::value_row(t("Video"), &video));
        }
        let audio = [file.audio_codec.clone(), file.audio_channels.map(|c| format!("{c:.1}")), file.audio_languages.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        if !audio.is_empty() {
            g.add(&w::value_row(t("Audio"), &audio));
        }
        for (label, v) in [(t("Subtitles"), &file.subtitles), (t("Release group"), &file.release_group), (t("Edition"), &file.edition)] {
            if let Some(v) = v {
                g.add(&w::value_row(label, v));
            }
        }
        if let Some(s) = file.custom_format_score.filter(|s| *s != 0) {
            g.add(&w::value_row(t("Format score"), &crate::ui::releases::signed(s)));
        }
        if let Some(a) = file.date_added {
            g.add(&w::value_row(t("Added"), &fmt::relative(a)));
        }
        let (c, api, fid, name) = (ctx.clone(), api.clone(), file.id, file.relative_path.clone().unwrap_or_else(|| m.title.clone()));
        let del = w::button_row(t("Delete file"), None, Some("user-trash-symbolic"), move || {
            let (c2, api) = (c.clone(), api.clone());
            w::confirm(&c.0, t("Delete this file?"), Some(&name), t("Delete"), true, move || {
                let api = api.clone();
                act(&c2, t("File deleted"), async move { radarr::delete_file(&api, fid).await });
            });
        });
        del.add_css_class("error-text");
        g.add(&del);
        body.append(&g.root);
    }

    body.append(&crate::ui::subtitles::movie_group(win, m.id, m.imdb_id.clone(), m.title.clone(), m.has_file));

    // Release dates.
    let g = w::Group::new(Some(t("Release dates")));
    let date = |v: Option<i64>| v.map(fmt::date).unwrap_or_else(|| "–".into());
    g.add(&w::value_row(t("In cinemas"), &date(m.in_cinemas)));
    g.add(&w::value_row(t("Digital"), &date(m.digital_release)));
    g.add(&w::value_row(t("Physical"), &date(m.physical_release)));
    if let Some(a) = m.added {
        g.add(&w::value_row(t("Added"), &fmt::date(a)));
    }
    body.append(&g.root);

    if !d.history.is_empty() {
        let g = w::Group::new(Some(t("History")));
        for h in d.history.iter().take(20) {
            let sub = [Some(history_label(h.kind).to_string()), h.quality.clone(), h.date.map(fmt::relative), h.reason.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            g.add(&w::row(h.release.as_deref().unwrap_or(&h.title), Some(&sub), None));
        }
        body.append(&g.root);
    }
    w::scroll(&body).upcast()
}

fn rename(ctx: &Ctx, api: &Api, id: i64) {
    let (api, c) = (api.clone(), ctx.clone());
    let a2 = api.clone();
    w::spawn(&ctx.0, async move { radarr::rename_preview(&a2, id).await }, move |items| {
        if items.is_empty() {
            w::message(&c.0, t("Rename"), t("The file already has the right name."));
            return;
        }
        let body = items.iter().map(|r| format!("{}\n→ {}", r.existing_path, r.new_path)).collect::<Vec<_>>().join("\n\n");
        let ids: Vec<i64> = items.iter().map(|r| r.movie_file_id).collect();
        let c2 = c.clone();
        w::confirm(&c.0, t("Rename"), Some(&body), t("Rename"), false, move || {
            let (api, ids) = (api.clone(), ids.clone());
            act(&c2, t("Renaming"), async move { radarr::rename(&api, id, &ids).await });
        });
    });
}

#[cfg(test)]
mod short_lines_tests {
    #[test]
    fn lines() {
        assert_eq!(super::short_lines("Search"), "Search");
        assert_eq!(super::short_lines("Afspelen in JellyCtrl"), "Afspelen in\nJellyCtrl");
        assert_eq!(super::short_lines("Lire dans JellyCtrl"), "Lire dans\nJellyCtrl");
    }
}
