// SPDX-License-Identifier: GPL-3.0-only
//! Subtitles through Bazarr on movies and episodes (MediaSubtitles.kt, and the languages profile and
//! manual search parts of BazarrScreen.kt): what's there, what's missing, any other language, a
//! subtitle picked by hand, and the languages profile.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::Api;
use crate::api::bazarr::{self, BazarrLanguage, BazarrMedia, BazarrSub, SubtitleResult};
use crate::data::servers::{self, Server, ServiceType};
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::prowlarr::tool::{self, entry, entry_chips};
use crate::ui::widgets::{self, Group, Loader};
use crate::ui::window::Window;

// ---------------------------------------------------------------- which Bazarr has it (BazarrLink)

fn same(a: &str, b: &str) -> bool {
    let n = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    n(a) == n(b)
}

/// Bazarr keys items by the *arr id, so the id is checked against IMDb (movies), TVDB (series) or the
/// title, in case another Bazarr uses another Radarr or Sonarr where the same id is something else.
async fn find_movie(list: Vec<Server>, radarr_id: i64, imdb: Option<String>, title: String) -> Option<(Server, BazarrMedia)> {
    for s in list {
        let Ok(Some(m)) = bazarr::movie(&Api::new(&s), radarr_id).await else { continue };
        let ok = match (&imdb, &m.imdb_id) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => same(&m.title, &title),
        };
        if ok {
            return Some((s, m));
        }
    }
    None
}

async fn find_series(list: Vec<Server>, series_id: i64, tvdb: Option<i64>, title: String) -> Option<(Server, BazarrMedia)> {
    for s in list {
        let Ok(Some(m)) = bazarr::series(&Api::new(&s), series_id).await else { continue };
        let ok = match (tvdb, m.tvdb_id) {
            (Some(a), Some(b)) => a == b,
            _ => same(&m.title, &title),
        };
        if ok {
            return Some((s, m));
        }
    }
    None
}

fn sub_label(name: &str, hi: bool, forced: bool) -> String {
    [Some(name.to_string()), hi.then(|| t("(HI)").to_string()), forced.then(|| t("(forced)").to_string())].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

fn holder() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_visible(false);
    b
}

/// The Subtitles group on a movie page; hidden until a Bazarr server has the movie.
#[allow(dead_code)] // embedded by the movie and series pages
pub fn movie_group(win: &Window, radarr_id: i64, imdb_id: Option<String>, title: String, has_file: bool) -> gtk::Widget {
    let b = holder();
    let (w, b2) = (win.clone(), b.clone());
    let list = servers::of_type(ServiceType::Bazarr);
    let t2 = title.clone();
    rt::spawn_local(async move {
        let Some((server, m)) = rt::run(find_movie(list, radarr_id, imdb_id, t2)).await else { return };
        let g = Group::new(Some(t("Subtitles")));
        let mut seen = vec![];
        let names: Vec<String> = m
            .subtitles
            .iter()
            .filter(|s| {
                let k = (s.code.clone(), s.hi, s.forced);
                if seen.contains(&k) {
                    false
                } else {
                    seen.push(k);
                    true
                }
            })
            .map(|s| sub_label(&s.name, s.hi, s.forced))
            .collect();
        let sub = if !has_file {
            t("No file yet").to_string()
        } else if names.is_empty() {
            t("No subtitles yet").to_string()
        } else {
            names.join(", ")
        };
        let (w2, s2) = (w.clone(), server.clone());
        g.add(&widgets::nav_row(t("Manage subtitles"), Some(&sub), Some("media-view-subtitles-symbolic"), move || media_page(&w2, &s2, Some(radarr_id), None, None, title.clone())));
        if !m.missing.is_empty() {
            let r = widgets::row(t("Missing"), Some(&m.missing.iter().map(|l| sub_label(&l.display(), l.hi, l.forced)).collect::<Vec<_>>().join(", ")), Some("media-view-subtitles-symbolic"));
            r.add_css_class("error-text");
            g.add(&r);
        }
        b2.append(&g.root);
        b2.set_visible(true);
    });
    b.upcast()
}

/// The Subtitles group on a series page (languages profile and search); hidden until a Bazarr has it.
#[allow(dead_code)] // embedded by the movie and series pages
pub fn series_group(win: &Window, series_id: i64, tvdb_id: Option<i64>, title: String) -> gtk::Widget {
    let b = holder();
    fill_series_group(win, &b, series_id, tvdb_id, title);
    b.upcast()
}

fn fill_series_group(win: &Window, b: &gtk::Box, series_id: i64, tvdb_id: Option<i64>, title: String) {
    let (w, b2) = (win.clone(), b.clone());
    let list = servers::of_type(ServiceType::Bazarr);
    let t2 = title.clone();
    rt::spawn_local(async move {
        let found = rt::run(async move {
            let (s, m) = find_series(list, series_id, tvdb_id, t2).await?;
            let names = bazarr::profiles(&Api::new(&s)).await.unwrap_or_default();
            Some((s, m, names))
        })
        .await;
        while let Some(c) = b2.first_child() {
            b2.remove(&c);
            crate::ui::release::removed(&c);
        }
        let Some((server, m, profiles)) = found else { return };
        let g = Group::new(Some(t("Subtitles"))).with_footer(t("From Bazarr. Open an episode to see its subtitles or get another language."));
        let current = m.profile_id.and_then(|id| profiles.iter().find(|p| p.id == id).map(|p| p.name.clone())).unwrap_or_else(|| t("None").into());
        let api = Api::new(&server);
        let (w2, a2, b3, t3) = (w.clone(), api.clone(), b2.clone(), title.clone());
        g.add(&widgets::nav_row(t("Subtitle languages"), Some(&current), Some("preferences-desktop-locale-symbolic"), move || {
            let (w3, b4, t4) = (w2.clone(), b3.clone(), t3.clone());
            profile_dialog(&w2, &a2, None, Some(series_id), Rc::new(move || fill_series_group(&w3, &b4, series_id, tvdb_id, t4.clone())));
        }));
        let w4 = w.clone();
        g.add(&widgets::button_row(t("Search missing subtitles"), None, Some("system-search-symbolic"), move || {
            let a = api.clone();
            widgets::act(&w4, async move { bazarr::search_series(&a, series_id).await }, t("Search started"), || {});
        }));
        b2.append(&g.root);
        b2.set_visible(true);
    });
}

/// The Subtitles button for an episode; hidden until a Bazarr server has the series.
#[allow(dead_code)] // embedded by the movie and series pages
pub fn episode_row(win: &Window, series_id: i64, tvdb_id: Option<i64>, series_title: String, episode_id: i64, title: String) -> gtk::Widget {
    let btn = tool::sheet_button(t("Subtitles"), "media-view-subtitles-symbolic", false, || {});
    btn.set_visible(false);
    let (w, b2) = (win.clone(), btn.clone());
    let list = servers::of_type(ServiceType::Bazarr);
    rt::spawn_local(async move {
        let Some((server, _)) = rt::run(find_series(list, series_id, tvdb_id, series_title)).await else { return };
        b2.connect_clicked(move |_| media_page(&w, &server, None, Some(series_id), Some(episode_id), title.clone()));
        b2.set_visible(true);
    });
    btn.upcast()
}

// ---------------------------------------------------------------- the media subtitles screen

struct Media {
    media: Option<BazarrMedia>,
    profile_name: Option<String>,
}

/// Every subtitle of one movie (`radarr_id`) or episode (`series_id` + `episode_id`) through Bazarr.
pub fn media_page(win: &Window, server: &Server, radarr_id: Option<i64>, series_id: Option<i64>, episode_id: Option<i64>, title: String) {
    let api = Api::new(server);
    let holder: Rc<RefCell<Option<Rc<Loader<Media>>>>> = Rc::default();
    let reload: Rc<dyn Fn()> = {
        let h = holder.clone();
        Rc::new(move || {
            let l = h.borrow().clone();
            if let Some(l) = &l {
                l.reload();
            }
        })
    };
    let (w, a2, srv, r2, t2) = (win.clone(), api.clone(), server.clone(), reload.clone(), title.clone());
    let loader = Loader::new(
        move || {
            let api = api.clone();
            async move {
                let m = match radarr_id {
                    Some(r) => bazarr::movie(&api, r).await?,
                    None => bazarr::episode(&api, episode_id.unwrap_or(0)).await?,
                };
                // Episodes take their profile from the series.
                let pid = match radarr_id {
                    Some(_) => m.as_ref().and_then(|m| m.profile_id),
                    None => bazarr::series(&api, series_id.unwrap_or(0)).await?.and_then(|s| s.profile_id),
                };
                let name = match pid {
                    Some(id) => Some(bazarr::profiles(&api).await.ok().and_then(|p| p.into_iter().find(|x| x.id == id).map(|x| x.name)).unwrap_or_else(|| id.to_string())),
                    None => None,
                };
                Ok(Media { media: m, profile_name: name })
            }
        },
        move |d: Media| media_body(&w, &srv, &a2, radarr_id, series_id, episode_id, &t2, d, r2.clone()),
    );
    holder.replace(Some(loader.clone()));
    let (page, header) = widgets::page(&title, &loader.stack);
    let r3 = reload.clone();
    header.pack_end(&widgets::icon_button("view-refresh-symbolic", t("Refresh"), move |_| r3()));
    win.push(&page);
}

#[allow(clippy::too_many_arguments)]
fn media_body(win: &Window, server: &Server, api: &Api, radarr_id: Option<i64>, series_id: Option<i64>, episode_id: Option<i64>, title: &str, d: Media, reload: Rc<dyn Fn()>) -> gtk::Widget {
    let Some(m) = d.media else {
        return widgets::empty("media-view-subtitles-symbolic", t("Bazarr doesn't have this yet. It picks up new files from Radarr and Sonarr after a while."), None).upcast();
    };
    let body = widgets::column();
    // Searches one language now; Bazarr queues it.
    let search_language: Rc<dyn Fn(String, String, bool, bool)> = {
        let (w, a, r) = (win.clone(), api.clone(), reload.clone());
        Rc::new(move |code: String, name: String, hi: bool, forced: bool| {
            let (a, r) = (a.clone(), r.clone());
            let done = f("Bazarr is searching for {a0} subtitles. Pull down to refresh in a moment.", &[("a0", &name)]);
            widgets::act(
                &w,
                async move {
                    match radarr_id {
                        Some(id) => bazarr::search_movie_language(&a, id, &code, hi, forced).await,
                        None => bazarr::search_episode_language(&a, series_id.unwrap_or(0), episode_id.unwrap_or(0), &code, hi, forced).await,
                    }
                },
                &done,
                move || r(),
            );
        })
    };
    let g = Group::new(Some(t("Subtitles")));
    if m.subtitles.iter().any(|s| !s.embedded) {
        g.set_footer(Some(t("Tap a subtitle file to delete it. Subtitles inside the video can't be deleted.")));
    }
    if m.subtitles.is_empty() {
        let r = widgets::row(t("No subtitles yet"), None, Some("media-view-subtitles-symbolic"));
        r.add_css_class("dim-label");
        g.add(&r);
    }
    for s in &m.subtitles {
        let label = sub_label(&s.name, s.hi, s.forced);
        if s.embedded {
            g.add(&widgets::row(&label, Some(t("Inside the video file")), Some("media-view-subtitles-symbolic")));
        } else {
            let sub = [s.file_name(), s.size.map(fmt::bytes)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let (w, a, r, s2, l2) = (win.clone(), api.clone(), reload.clone(), s.clone(), label.clone());
            g.add(&widgets::button_row(&label, Some(&sub), Some("media-view-subtitles-symbolic"), move || delete_sub(&w, &a, radarr_id, series_id, episode_id, &s2, &l2, r.clone())));
        }
    }
    body.append(&g.root);
    if !m.missing.is_empty() {
        let g = Group::new(Some(t("Missing"))).with_footer(t("Wanted by the languages profile. Tap one to search for it now."));
        for l in &m.missing {
            let name = l.display();
            let r = widgets::row(&sub_label(&name, l.hi, l.forced), None, Some("media-view-subtitles-symbolic"));
            r.add_css_class("error-text");
            r.add_suffix(&gtk::Image::from_icon_name("system-search-symbolic"));
            r.set_activatable(true);
            let (sl, l2) = (search_language.clone(), l.clone());
            r.connect_activated(move |_| {
                if let Some(code) = &l2.code {
                    sl(code.clone(), l2.display(), l2.hi, l2.forced);
                }
            });
            g.add(&r);
        }
        body.append(&g.root);
    }
    let g = Group::new(Some(t("Get subtitles")));
    let (w, a, sl) = (win.clone(), api.clone(), search_language.clone());
    g.add(&widgets::nav_row(t("Search another language"), Some(t("Any language, even one that isn't in the languages profile")), Some("list-add-symbolic"), move || {
        let sl = sl.clone();
        language_picker(&w, &a, Rc::new(move |l: BazarrLanguage, hi, forced| sl(l.code.clone(), l.name.clone(), hi, forced)));
    }));
    let (w, s, t2) = (win.clone(), server.clone(), title.to_string());
    g.add(&widgets::nav_row(t("Search manually"), Some(t("Pick a subtitle yourself from every provider")), Some("edit-find-symbolic"), move || search_page(&w, &s, radarr_id, series_id, episode_id, t2.clone())));
    let profile = [Some(d.profile_name.clone().unwrap_or_else(|| t("None").into())), radarr_id.is_none().then(|| t("for the whole series").to_string())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let (w, a, r) = (win.clone(), api.clone(), reload.clone());
    g.add(&widgets::nav_row(t("Subtitle languages"), Some(&profile), Some("preferences-desktop-locale-symbolic"), move || {
        profile_dialog(&w, &a, radarr_id, if radarr_id.is_none() { series_id } else { None }, r.clone());
    }));
    body.append(&g.root);
    widgets::scroll(&body).upcast()
}

#[allow(clippy::too_many_arguments)]
fn delete_sub(win: &Window, api: &Api, radarr_id: Option<i64>, series_id: Option<i64>, episode_id: Option<i64>, s: &BazarrSub, label: &str, reload: Rc<dyn Fn()>) {
    let (w, a, s2) = (win.clone(), api.clone(), s.clone());
    widgets::confirm(win, &f("Delete {a0} subtitle?", &[("a0", &label)]), s.file_name().as_deref(), t("Delete"), true, move || {
        let (a, s, r) = (a.clone(), s2.clone(), reload.clone());
        widgets::act(
            &w,
            async move {
                match radarr_id {
                    Some(id) => bazarr::delete_movie_subtitle(&a, id, &s).await,
                    None => bazarr::delete_episode_subtitle(&a, series_id.unwrap_or(0), episode_id.unwrap_or(0), &s).await,
                }
            },
            t("Subtitle deleted"),
            move || r(),
        );
    });
}

// ---------------------------------------------------------------- dialogs

/// Picks the languages profile for a movie (`radarr_id`) or a whole series (`series_id`).
pub fn profile_dialog(win: &Window, api: &Api, radarr_id: Option<i64>, series_id: Option<i64>, on_changed: Rc<dyn Fn()>) {
    let d = adw::AlertDialog::new(Some(t("Subtitle languages")), None);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.append(&widgets::loading());
    d.set_extra_child(Some(&content));
    d.add_responses(&[("cancel", t("Cancel")), ("save", t("Save"))]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    d.set_response_enabled("save", false);
    d.set_close_response("cancel");
    let selected: Rc<RefCell<Option<i64>>> = Rc::default();
    let (a, sel, w) = (api.clone(), selected.clone(), win.clone());
    d.connect_response(None, move |_, r| {
        if r != "save" {
            return;
        }
        let (a, p, oc) = (a.clone(), *sel.borrow(), on_changed.clone());
        widgets::act(
            &w,
            async move {
                match (radarr_id, series_id) {
                    (Some(id), _) => bazarr::set_movie_profile(&a, id, p).await,
                    (None, Some(id)) => bazarr::set_series_profile(&a, id, p).await,
                    _ => Ok(()),
                }
            },
            t("Languages updated"),
            move || oc(),
        );
    });
    d.present(Some(win.widget()));
    let (a, d2) = (api.clone(), d.clone());
    rt::spawn_local(async move {
        let r = rt::run(async move {
            let p = bazarr::profiles(&a).await?;
            let names: Vec<(String, String)> = bazarr::languages(&a).await.map(|l| l.into_iter().map(|x| (x.code, x.name)).collect()).unwrap_or_default();
            let cur = match (radarr_id, series_id) {
                (Some(id), _) => bazarr::movie(&a, id).await?.and_then(|m| m.profile_id),
                (None, Some(id)) => bazarr::series(&a, id).await?.and_then(|m| m.profile_id),
                _ => None,
            };
            anyhow::Ok((p, names, cur))
        })
        .await;
        while let Some(c) = content.first_child() {
            content.remove(&c);
            crate::ui::release::removed(&c);
        }
        let (profiles, names, current) = match r {
            Ok(v) => v,
            Err(e) => {
                content.append(&widgets::text(&crate::ui::util::humanize(&e), &["error-text"]));
                return;
            }
        };
        selected.replace(current);
        if radarr_id.is_none() {
            content.append(&widgets::text(t("Applies to every episode of this series."), &["dim-label", "caption"]));
        }
        if profiles.is_empty() {
            content.append(&widgets::text(t("No languages profiles set up in Bazarr yet. Add one under Settings → Languages in Bazarr."), &[]));
        }
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        let mut first: Option<gtk::CheckButton> = None;
        let mut options: Vec<(Option<i64>, String, String)> = profiles
            .iter()
            .map(|p| {
                let detail = p
                    .languages
                    .iter()
                    .map(|l| {
                        let n = names.iter().find(|(c, _)| *c == l.code).map(|(_, n)| n.clone()).unwrap_or_else(|| l.code.to_uppercase());
                        sub_label(&n, l.hi, l.forced)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                (Some(p.id), p.name.clone(), detail)
            })
            .collect();
        options.push((None, t("None").into(), t("Don't download subtitles").into()));
        for (id, name, detail) in options {
            let row = widgets::row(&name, Some(&detail), None);
            let check = gtk::CheckButton::new();
            if let Some(g) = &first {
                check.set_group(Some(g));
            } else {
                first = Some(check.clone());
            }
            check.set_active(id == current);
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            let (sel, d3) = (selected.clone(), d2.clone());
            check.connect_toggled(move |c| {
                if c.is_active() {
                    sel.replace(id);
                    d3.set_response_enabled("save", id != current);
                }
            });
            list.append(&row);
        }
        let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(420).child(&list).build();
        content.append(&sc);
    });
}

/// Pick any language Bazarr knows, optionally hearing impaired or forced.
fn language_picker(win: &Window, api: &Api, on_pick: Rc<dyn Fn(BazarrLanguage, bool, bool)>) {
    let d = adw::AlertDialog::new(Some(t("Search another language")), None);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.append(&widgets::loading());
    d.set_extra_child(Some(&content));
    d.add_responses(&[("cancel", t("Cancel")), ("search", t("Search"))]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("search", adw::ResponseAppearance::Suggested);
    d.set_response_enabled("search", false);
    d.set_close_response("cancel");
    let picked: Rc<RefCell<Option<BazarrLanguage>>> = Rc::default();
    let hi = gtk::CheckButton::with_label(t("Hearing impaired"));
    let forced = gtk::CheckButton::with_label(t("Forced"));
    [&hi, &forced].into_iter().for_each(widgets::wrap_check);
    let f2 = forced.clone();
    hi.connect_toggled(move |c| {
        if c.is_active() {
            f2.set_active(false);
        }
    });
    let h2 = hi.clone();
    forced.connect_toggled(move |c| {
        if c.is_active() {
            h2.set_active(false);
        }
    });
    let (p2, h3, f3) = (picked.clone(), hi.clone(), forced.clone());
    d.connect_response(None, move |_, r| {
        if r == "search" {
            if let Some(l) = p2.borrow().clone() {
                on_pick(l, h3.is_active(), f3.is_active());
            }
        }
    });
    d.present(Some(win.widget()));
    let (a, d2) = (api.clone(), d.clone());
    rt::spawn_local(async move {
        let r = rt::run(async move { bazarr::languages(&a).await }).await;
        while let Some(c) = content.first_child() {
            content.remove(&c);
            crate::ui::release::removed(&c);
        }
        let all = match r {
            Ok(v) => v,
            Err(e) => {
                content.append(&widgets::text(&crate::ui::util::humanize(&e), &["error-text"]));
                return;
            }
        };
        let enabled: Vec<BazarrLanguage> = all.iter().filter(|l| l.enabled).cloned().collect();
        let show_all = Rc::new(std::cell::Cell::new(enabled.is_empty()));
        let query = gtk::SearchEntry::builder().placeholder_text(t("Find a language")).build();
        crate::ui::hint::fits(&query);
        let hint = widgets::text(t("Providers may not have subtitles in languages you haven't turned on in Bazarr."), &["dim-label", "caption"]);
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).min_content_height(220).max_content_height(300).propagate_natural_height(true).child(&list).build();
        let refill: Rc<dyn Fn()> = {
            let (list, query, hint, show_all, all, enabled, picked, d3) = (list.clone(), query.clone(), hint.clone(), show_all.clone(), all.clone(), enabled.clone(), picked.clone(), d2.clone());
            Rc::new(move || {
                while let Some(c) = list.first_child() {
                    list.remove(&c);
                    crate::ui::release::removed(&c);
                }
                let every = show_all.get() || enabled.is_empty();
                query.set_visible(every);
                hint.set_visible(show_all.get() && !enabled.is_empty());
                let q = query.text().to_string();
                let base = if every { &all } else { &enabled };
                let mut first: Option<gtk::CheckButton> = None;
                for l in base.iter().filter(|l| q.trim().is_empty() || l.name.to_lowercase().contains(&q.to_lowercase()) || l.code.eq_ignore_ascii_case(q.trim())) {
                    let row = widgets::row(&l.name, None, None);
                    let check = gtk::CheckButton::new();
                    if let Some(g) = &first {
                        check.set_group(Some(g));
                    } else {
                        first = Some(check.clone());
                    }
                    check.set_active(picked.borrow().as_ref().is_some_and(|p| p.code == l.code));
                    row.add_prefix(&check);
                    row.set_activatable_widget(Some(&check));
                    let (p, l2, d4) = (picked.clone(), l.clone(), d3.clone());
                    check.connect_toggled(move |c| {
                        if c.is_active() {
                            p.replace(Some(l2.clone()));
                            d4.set_response_enabled("search", true);
                        }
                    });
                    list.append(&row);
                }
            })
        };
        if !enabled.is_empty() {
            let (sa, rf) = (show_all.clone(), refill.clone());
            content.append(&widgets::chips(vec![(false, t("Your languages").to_string()), (true, t("All languages").to_string())], Some(false), move |v| {
                sa.set(v);
                rf();
            }));
        }
        content.append(&query);
        content.append(&hint);
        content.append(&sc);
        content.append(&hi);
        content.append(&forced);
        let rf = refill.clone();
        query.connect_search_changed(move |_| rf());
        refill();
    });
}

// ---------------------------------------------------------------- manual search

/// Manual subtitle search for one movie or episode; tap a result to download it.
pub fn search_page(win: &Window, server: &Server, radarr_id: Option<i64>, series_id: Option<i64>, episode_id: Option<i64>, title: String) {
    let api = Api::new(server);
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.set_vexpand(true);
    let f: Rc<dyn Fn()> = {
        let (holder, api, w) = (holder.clone(), api.clone(), win.clone());
        Rc::new(move || {
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            let searching = gtk::Box::new(gtk::Orientation::Vertical, 0);
            searching.set_vexpand(true);
            searching.append(&widgets::loading());
            searching.append(&widgets::text(t("Asking your subtitle providers…"), &["dim-label"]));
            if let Some(l) = searching.last_child() {
                l.set_halign(gtk::Align::Center);
            }
            holder.append(&searching);
            let (a, holder2, w2) = (api.clone(), holder.clone(), w.clone());
            rt::spawn_local(async move {
                let a2 = a.clone();
                let r = rt::run(async move {
                    match (radarr_id, episode_id) {
                        (Some(id), _) => bazarr::movie_subtitles(&a2, id).await,
                        (None, Some(id)) => bazarr::episode_subtitles(&a2, id).await,
                        _ => Ok(vec![]),
                    }
                })
                .await;
                while let Some(c) = holder2.first_child() {
                    holder2.remove(&c);
                    crate::ui::release::removed(&c);
                }
                match r {
                    Err(e) => holder2.append(&widgets::empty("dialog-warning-symbolic", &crate::ui::util::humanize(&e), None)),
                    Ok(list) if list.is_empty() => holder2.append(&widgets::empty("media-view-subtitles-symbolic", t("No subtitles found"), None)),
                    Ok(list) => holder2.append(&results(&w2, &a, radarr_id, series_id, episode_id, list)),
                }
            });
        })
    };
    let (page, header) = widgets::page(&title, &holder);
    if radarr_id.is_some() || series_id.is_some() {
        let (w, a, f2) = (win.clone(), api.clone(), f.clone());
        header.pack_end(&widgets::icon_button("preferences-desktop-locale-symbolic", t("Change languages"), move |_| {
            profile_dialog(&w, &a, radarr_id, if radarr_id.is_none() { series_id } else { None }, f2.clone());
        }));
    }
    f();
    win.push(&page);
}

fn results(win: &Window, api: &Api, radarr_id: Option<i64>, series_id: Option<i64>, episode_id: Option<i64>, list: Vec<SubtitleResult>) -> gtk::Widget {
    let body = widgets::column();
    let mut languages: Vec<String> = list.iter().filter_map(|r| r.language.clone()).collect();
    languages.sort();
    languages.dedup();
    let g = Group::new(None);
    let rows: Rc<Vec<(Option<String>, gtk::ListBoxRow)>> = Rc::new(
        list.into_iter()
            .map(|s| {
                let mut chips = vec![widgets::chip(&f("{a0}%", &[("a0", &s.score)]), "accent"), widgets::chip(&s.provider, "")];
                if let Some(l) = &s.language {
                    chips.push(widgets::chip(l, ""));
                }
                if s.hi.eq_ignore_ascii_case("True") {
                    chips.push(widgets::chip(t("Hearing impaired"), ""));
                }
                if s.forced.eq_ignore_ascii_case("True") {
                    chips.push(widgets::chip(t("Forced"), ""));
                }
                let mut lines = vec![];
                if !s.matches.is_empty() {
                    lines.push((f("Matches: {a0}", &[("a0", &s.matches.join(", "))]), ""));
                }
                if !s.dont_matches.is_empty() {
                    lines.push((f("Doesn't match: {a0}", &[("a0", &s.dont_matches.join(", "))]), "error-text"));
                }
                let cell: Rc<RefCell<Option<gtk::ListBoxRow>>> = Rc::default();
                let (w, a, s2, c2) = (win.clone(), api.clone(), s.clone(), cell.clone());
                let head = s.release_info.first().cloned().unwrap_or_else(|| s.subtitle.clone());
                let row = entry(&head, chips, lines, Some(Rc::new(move || {
                    let body = [s2.release_info.first().cloned(), Some(s2.provider.clone()), s2.language.clone()].into_iter().flatten().collect::<Vec<_>>().join("\n");
                    let (w2, a2, s3, c3) = (w.clone(), a.clone(), s2.clone(), c2.clone());
                    widgets::confirm(&w, t("Download this subtitle?"), Some(&body), t("Download"), false, move || {
                        let (a3, s4, c4, w3) = (a2.clone(), s3.clone(), c3.clone(), w2.clone());
                        widgets::spawn(
                            &w2,
                            async move {
                                match (radarr_id, series_id, episode_id) {
                                    (Some(id), _, _) => bazarr::download_movie_subtitle(&a3, id, &s4).await,
                                    (None, Some(sid), Some(eid)) => bazarr::download_episode_subtitle(&a3, sid, eid, &s4).await,
                                    _ => Ok(()),
                                }
                            },
                            move |_| {
                                w3.toast(t("Downloaded"));
                                if let Some(fb) = c4.borrow().as_ref().and_then(entry_chips) {
                                    fb.append(&widgets::chip(t("Downloaded"), "ok"));
                                }
                            },
                        );
                    });
                })));
                cell.replace(Some(row.clone()));
                g.add(&row);
                (s.language.clone(), row)
            })
            .collect(),
    );
    if languages.len() > 1 {
        let mut items = vec![(None, t("All languages").to_string())];
        items.extend(languages.into_iter().map(|l| (Some(l.clone()), l)));
        let rows2 = rows.clone();
        body.append(&widgets::chips(items, Some(None), move |lang: Option<String>| {
            for (l, r) in rows2.iter() {
                r.set_visible(lang.is_none() || *l == lang);
            }
        }));
    }
    body.append(&g.root);
    widgets::scroll(&body).upcast()
}
