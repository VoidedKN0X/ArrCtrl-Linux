// SPDX-License-Identifier: GPL-3.0-only
//! Movies tab (MoviesScreen.kt, MoviesModel.kt): one Radarr server's library at a time (pick another
//! with the chips), as a poster grid or a list, with search, filters, sort and bulk editing.

mod add;
pub(crate) mod page;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::json;

use crate::api::Api;
use crate::api::arr::{self, Profile};
use crate::api::radarr::{self, Movie};
use crate::api::test::{TestResult, classify, result_text};
use crate::data::prefs;
use crate::data::servers::{self, Server, ServiceType};
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::widgets as w;
use crate::ui::window::Window;

pub use add::open_add;
pub use page::open_movie;

/// The one badge a movie shows in the library.
#[derive(Clone, Copy, PartialEq)]
pub enum Badge {
    Downloading,
    Downloaded,
    Missing,
    InCinemas,
    Announced,
}

pub fn badge(m: &Movie, downloading: bool) -> Badge {
    if downloading {
        Badge::Downloading
    } else if m.has_file {
        Badge::Downloaded
    } else if m.is_available {
        Badge::Missing
    } else if m.status == "inCinemas" {
        Badge::InCinemas
    } else {
        Badge::Announced
    }
}

pub fn badge_chip(b: Badge) -> gtk::Label {
    match b {
        Badge::Downloading => w::chip(t("Downloading"), "accent"),
        Badge::Downloaded => w::chip(t("Downloaded"), "strong"),
        Badge::Missing => w::chip(t("Missing"), "error"),
        Badge::InCinemas => w::chip(t("In cinemas"), ""),
        Badge::Announced => w::chip(t("Announced"), ""),
    }
}

/// Inline card for one server that couldn't be reached (ServerErrorCard), with a button to ask it again. For a login that
/// is gone from this phone only signing in again helps: then the button opens the server's page.
fn server_error_card(server: &Server, result: &TestResult, again: impl Fn() + Clone + 'static) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.add_css_class("ctrl-card");
    b.set_margin_start(14);
    b.set_margin_end(14);
    b.set_margin_top(4);
    b.set_margin_bottom(4);
    let icon = gtk::Image::from_icon_name("network-offline-symbolic");
    icon.add_css_class("error-text");
    b.append(&icon);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_hexpand(true);
    col.append(&gtk::Label::builder().label(server.display_name()).xalign(0.0).css_classes(["heading"]).build());
    col.append(&w::text(&result_text(result, server.kind), &["dim-label", "caption"]));
    let gone = *result == TestResult::LoginGone;
    let button = gtk::Button::builder().label(if gone { t("Sign in again") } else { t("Try again") }).css_classes(["pill"]).halign(gtk::Align::Start).margin_top(8).build();
    if let Some(l) = button.child().and_downcast::<gtk::Label>() {
        l.set_wrap(true);
        l.set_natural_wrap_mode(gtk::NaturalWrapMode::None);
    }
    let id = server.id.clone();
    button.connect_clicked(move |button| {
        if gone {
            if let Some(w) = Window::current() {
                crate::ui::server_edit::open_edit(&w, &id);
            }
            return;
        }
        // Somebody asked for it: a sign-in that was refused goes out once more, and the keyring may show its question again.
        crate::refused::start_anew();
        crate::data::guard::ask_again();
        // (The card goes with the answer, and a film moves to this place: the second tap of a double tap must not open it.)
        button.set_sensitive(false);
        let again = again.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(450), move || again());
    });
    col.append(&button);
    b.append(&col);
    b.append(&w::dot("error"));
    b.upcast()
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Monitored,
    Unmonitored,
    Missing,
    Downloaded,
    Downloading,
}

pub const SORTS: [&str; 6] = ["TITLE", "YEAR", "ADDED", "RELEASE", "SIZE", "RATING"];

fn sort_label(s: &str) -> &'static str {
    match s {
        "YEAR" => t("Year"),
        "ADDED" => t("Date added"),
        "RELEASE" => t("Release date"),
        "SIZE" => t("Size on disk"),
        "RATING" => t("Rating"),
        _ => t("Title"),
    }
}

/// Library state for the tab.
struct Lib {
    win: Window,
    server_id: RefCell<Option<String>>,
    movies: RefCell<Vec<Movie>>,
    downloading: RefCell<HashSet<i64>>,
    profiles: RefCell<Vec<Profile>>,
    error: RefCell<Option<TestResult>>,
    loaded: Cell<bool>,
    loaded_for: RefCell<Option<String>>,
    /// When the last complete load began (monotonic µs) and the server's write mark then (Freshness.kt).
    fresh: RefCell<Option<(String, i64, u64)>>,
    query: RefCell<String>,
    filter: Cell<Filter>,
    selection: RefCell<HashSet<i64>>,
    visible: RefCell<Vec<Movie>>,
    store: gtk::gio::ListStore,
    /// What the store shows now (see render).
    shown: RefCell<String>,
    chips_box: gtk::Box,
    title_row: gtk::Box,
    select_bar: gtk::Box,
    select_count: gtk::Label,
    content: gtk::Stack,
    banner: gtk::Box,
    grid: gtk::GridView,
    list: gtk::ListView,
    empty_box: gtk::Box,
    view_button: gtk::Button,
}

impl Lib {
    fn radarrs(&self) -> Vec<Server> {
        servers::of_type(ServiceType::Radarr)
    }
    fn server(&self) -> Option<Server> {
        let all = self.radarrs();
        let id = self.server_id.borrow().clone();
        all.iter().find(|s| Some(&s.id) == id.as_ref()).cloned().or_else(|| all.first().cloned())
    }
    fn profile_name(&self, id: i64) -> Option<String> {
        self.profiles.borrow().iter().find(|p| p.id == id).map(|p| p.name.clone())
    }
}

pub fn tab(win: &Window, _header: &adw::HeaderBar) -> gtk::Widget {
    let root = gtk::Stack::new();
    let lib_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_named(&lib_box, Some("lib"));

    let store = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
    let sel = gtk::NoSelection::new(Some(store.clone()));
    let grid = gtk::GridView::builder().model(&sel).single_click_activate(true).max_columns(12).min_columns(3).build();
    let list = gtk::ListView::builder().model(&sel).single_click_activate(true).build();

    let lib = Rc::new(Lib {
        win: win.clone(),
        server_id: RefCell::new(None),
        movies: RefCell::new(vec![]),
        downloading: RefCell::new(HashSet::new()),
        profiles: RefCell::new(vec![]),
        error: RefCell::new(None),
        loaded: Cell::new(false),
        loaded_for: RefCell::new(None),
        fresh: RefCell::new(None),
        query: RefCell::new(String::new()),
        filter: Cell::new(Filter::All),
        selection: RefCell::new(HashSet::new()),
        visible: RefCell::new(vec![]),
        store,
        shown: RefCell::new(String::new()),
        chips_box: gtk::Box::new(gtk::Orientation::Vertical, 0),
        title_row: gtk::Box::new(gtk::Orientation::Horizontal, 0),
        select_bar: gtk::Box::new(gtk::Orientation::Horizontal, 2),
        select_count: gtk::Label::builder().hexpand(true).xalign(0.0).css_classes(["heading"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build(),
        content: gtk::Stack::builder().vexpand(true).build(),
        banner: gtk::Box::new(gtk::Orientation::Vertical, 0),
        grid,
        list,
        empty_box: gtk::Box::new(gtk::Orientation::Vertical, 0),
        view_button: gtk::Button::builder().css_classes(["flat"]).build(),
    });

    // Title row with the actions.
    lib.title_row.append(&w::tab_title(t("Movies")));
    lib.title_row.append(&gtk::Box::builder().hexpand(true).build());
    let search_entry = gtk::SearchEntry::builder().placeholder_text(t("Search your movies")).margin_start(14).margin_end(14).margin_top(4).margin_bottom(4).build();
    crate::ui::hint::fits(&search_entry);
    let reveal = gtk::Revealer::builder().child(&search_entry).build();
    let search_btn = w::icon_button("system-search-symbolic", t("Search"), {
        let (reveal, e, lib) = (reveal.clone(), search_entry.clone(), lib.clone());
        move |_| {
            let on = !reveal.reveals_child();
            reveal.set_reveal_child(on);
            if on {
                e.grab_focus();
            } else {
                e.set_text("");
                lib.query.replace(String::new());
                refilter(&lib);
            }
        }
    });
    let sort_btn = w::icon_button("view-sort-ascending-symbolic", t("Sort"), {
        let lib = lib.clone();
        move |_| {
            let pr = prefs::load();
            let mut opts = vec![];
            for s in SORTS {
                opts.push(((s.to_string(), false), format!("{} {}", sort_label(s), t("↑"))));
                opts.push(((s.to_string(), true), format!("{} {}", sort_label(s), t("↓"))));
            }
            let lib2 = lib.clone();
            w::choose(&lib.win, t("Sort"), None, opts, Some((pr.movies_sort.clone(), pr.movies_sort_desc)), move |(s, d)| {
                prefs::update(|p| {
                    p.movies_sort = s.clone();
                    p.movies_sort_desc = d;
                });
                refilter(&lib2);
            });
        }
    });
    {
        let lib2 = lib.clone();
        lib.view_button.connect_clicked(move |_| {
            prefs::update(|p| p.movies_grid = !p.movies_grid);
            show_content(&lib2);
        });
    }
    let add_btn = w::icon_button("list-add-symbolic", t("Add movie"), {
        let lib = lib.clone();
        move |_| {
            if let Some(s) = lib.server() {
                open_add(&lib.win, &s.id, None);
            }
        }
    });
    for b in [&search_btn, &sort_btn, &lib.view_button, &add_btn] {
        b.set_valign(gtk::Align::Center);
        lib.title_row.append(b);
    }
    lib.title_row.set_margin_end(8);

    // Selection bar (SelectionBar.kt).
    build_select_bar(&lib);
    lib.select_bar.set_visible(false);

    search_entry.connect_search_changed({
        let lib = lib.clone();
        move |e| {
            lib.query.replace(e.text().to_string());
            refilter(&lib);
        }
    });

    let filters = vec![
        (Filter::All, t("All").to_string()),
        (Filter::Monitored, t("Monitored").into()),
        (Filter::Unmonitored, t("Unmonitored").into()),
        (Filter::Missing, t("Missing").into()),
        (Filter::Downloaded, t("Downloaded").into()),
        (Filter::Downloading, t("Downloading").into()),
    ];
    let filter_chips = w::chips(filters, Some(Filter::All), {
        let lib = lib.clone();
        move |f| {
            lib.filter.set(f);
            refilter(&lib);
        }
    });

    let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
    // (With the keyboard open on a phone on its side the search field stands at the top.)
    // (In a box of its own: the row itself also goes while films are being selected.)
    let title_room = gtk::Box::new(gtk::Orientation::Vertical, 0);
    title_room.append(&lib.title_row);
    crate::ui::room::only_with(win.widget(), &title_room);
    crate::ui::room::only_with(win.widget(), &lib.chips_box);
    head.append(&title_room);
    head.append(&lib.select_bar);
    head.append(&lib.chips_box);
    head.append(&reveal);
    head.append(&filter_chips);
    crate::ui::room::only_with(win.widget(), &filter_chips);
    head.append(&lib.banner);

    setup_factories(&lib);
    lib.grid.add_css_class("room-below");
    lib.list.add_css_class("room-below");
    let grid_sc = crate::ui::fold::long_list(&lib.grid);
    let list_sc = crate::ui::fold::long_list(&lib.list);
    lib.content.add_named(&w::loading(), Some("loading"));
    lib.content.add_named(&grid_sc, Some("grid"));
    lib.content.add_named(&list_sc, Some("list"));
    lib.content.add_named(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&lib.empty_box).build(), Some("empty"));
    lib_box.append(&crate::ui::fold::Fold::new(&head, &lib.content));

    // Tapping: open the movie, or toggle it while selecting.
    let on_activate = {
        let lib = lib.clone();
        move |pos: u32| {
            let Some(m) = lib.visible.borrow().get(pos as usize).cloned() else { return };
            if lib.selection.borrow().is_empty() {
                open_movie(&lib.win, &m.server.id, m.id);
            } else {
                toggle(&lib, m.id);
            }
        }
    };
    let a2 = on_activate.clone();
    lib.grid.connect_activate(move |v, pos| {
        v.scroll_to(pos, gtk::ListScrollFlags::FOCUS, None);
        on_activate(pos)
    });
    lib.list.connect_activate(move |v, pos| {
        v.scroll_to(pos, gtk::ListScrollFlags::FOCUS, None);
        a2(pos)
    });

    // No Radarr server yet.
    let empty = w::empty_with_button("video-x-generic-symbolic", t("No Radarr server yet"), Some(crate::ui::you::no_servers().unwrap_or(t("Add your Radarr server to see your movie library here."))), &f("Add {a0}", &[("a0", &"Radarr")]), {
        let win = win.clone();
        move || crate::ui::server_edit::open_new(&win, ServiceType::Radarr, Default::default())
    });
    let empty_page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    empty_page.append(&w::tab_title(t("Movies")));
    empty.set_vexpand(true);
    empty.set_margin_bottom(w::BOTTOM_CLEARANCE);
    empty_page.append(&empty);
    root.add_named(&empty_page, Some("none"));

    let rebuild = {
        let (lib, root) = (lib.clone(), root.clone());
        move || {
            if lib.radarrs().is_empty() {
                root.set_visible_child_name("none");
                return;
            }
            root.set_visible_child_name("lib");
            let id = lib.server().map(|s| s.id);
            lib.server_id.replace(id);
            build_server_chips(&lib);
            load(&lib, false);
        }
    };
    rebuild();
    servers::watch(&root, rebuild);
    prefs::watch(&root, {
        let lib = lib.clone();
        move |_| show_content(&lib)
    });
    // Coming back to the tab (after editing, adding or deleting a movie): load unless fresh.
    root.connect_map({
        let lib = lib.clone();
        move |_| {
            if lib.loaded.get() {
                load(&lib, true);
            }
        }
    });
    root.upcast()
}

fn build_server_chips(lib: &Rc<Lib>) {
    while let Some(c) = lib.chips_box.first_child() {
        lib.chips_box.remove(&c);
        crate::ui::release::removed(&c);
    }
    let all = lib.radarrs();
    let sel = lib.server().map(|s| s.id).unwrap_or_default();
    let l2 = lib.clone();
    lib.chips_box.append(&w::server_chips(&all, &sel, move |id| {
        l2.server_id.replace(Some(id));
        l2.selection.borrow_mut().clear();
        load(&l2, false);
    }));
}

fn build_select_bar(lib: &Rc<Lib>) {
    let bar = &lib.select_bar;
    bar.set_margin_start(6);
    bar.set_margin_end(6);
    bar.set_margin_top(6);
    bar.set_margin_bottom(6);
    bar.append(&w::icon_button("window-close-symbolic", t("Clear selection"), {
        let lib = lib.clone();
        move |_| {
            lib.selection.borrow_mut().clear();
            selection_changed(&lib);
        }
    }));
    bar.append(&lib.select_count);
    let mk = |icon: &str, tip: &'static str, action: &'static str| {
        let lib = lib.clone();
        w::icon_button(icon, tip, move |_| bulk(&lib, action))
    };
    bar.append(&mk("view-reveal-symbolic", t("Monitor"), "monitor"));
    bar.append(&mk("view-conceal-symbolic", t("Unmonitor"), "unmonitor"));
    bar.append(&mk("system-search-symbolic", t("Search"), "search"));
    let del = mk("user-trash-symbolic", t("Delete"), "delete");
    del.add_css_class("error-text");
    bar.append(&del);
    let pop_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let popover = gtk::Popover::builder().child(&pop_box).build();
    for (label, action) in [(t("Select all"), "all"), (t("Change quality profile"), "profile")] {
        let b = gtk::Button::builder().label(label).css_classes(["flat"]).build();
        let (lib, pop) = (lib.clone(), popover.clone());
        b.connect_clicked(move |_| {
            pop.popdown();
            if action == "all" {
                let ids: Vec<i64> = lib.visible.borrow().iter().map(|m| m.id).collect();
                lib.selection.borrow_mut().extend(ids);
                selection_changed(&lib);
            } else {
                bulk(&lib, "profile");
            }
        });
        pop_box.append(&b);
    }
    popover.connect_map(move |p| w::lines_fit(&pop_box, p.root().map_or(0, |r| r.width())));
    bar.append(&gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text(t("More actions")).popover(&popover).css_classes(["flat"]).build());
}

fn toggle(lib: &Rc<Lib>, id: i64) {
    {
        let mut s = lib.selection.borrow_mut();
        if !s.remove(&id) {
            s.insert(id);
        }
    }
    selection_changed(lib);
}

fn selection_changed(lib: &Rc<Lib>) {
    let n = lib.selection.borrow().len();
    lib.select_bar.set_visible(n > 0);
    lib.title_row.set_visible(n == 0);
    lib.select_count.set_label(&f("{a0} selected", &[("a0", &n)]));
    // Redraw the items so their check marks follow.
    // Taken away and set again: a list keeps the row of an item it already shows, without filling it again.
    let (g, l) = (lib.grid.factory(), lib.list.factory());
    lib.grid.set_factory(gtk::ListItemFactory::NONE);
    lib.grid.set_factory(g.as_ref());
    lib.list.set_factory(gtk::ListItemFactory::NONE);
    lib.list.set_factory(l.as_ref());
}

type Job = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>;

/// Confirms (and for profile and delete, configures) a bulk action, then runs it.
fn bulk(lib: &Rc<Lib>, action: &'static str) {
    let Some(server) = lib.server() else { return };
    let ids: Vec<i64> = lib.selection.borrow().iter().copied().collect();
    let n = ids.len() as i64;
    let done = f("Done for {a0}", &[("a0", &n)]);
    let run = {
        let lib = lib.clone();
        move |job: Job| {
            let l2 = lib.clone();
            w::act(&lib.win, job, &done, move || {
                l2.selection.borrow_mut().clear();
                selection_changed(&l2);
                load(&l2, false);
            });
        }
    };
    let api = Api::new(&server);
    match action {
        "profile" => {
            let opts = lib.profiles.borrow().iter().map(|p| (p.id, p.name.clone())).collect();
            w::choose(&lib.win, t("Change quality profile"), None, opts, None, move |id| {
                let (api, ids) = (api.clone(), ids.clone());
                run(Box::pin(async move { radarr::editor(&api, &ids, json!({ "qualityProfileId": id })).await }));
            });
        }
        "delete" => {
            let title = p("Delete {n} movie?", "Delete {n} movies?", n, &[]);
            let checks = vec![(t("Also delete the movie's folder and files").to_string(), false), (t("Don't add it again from import lists").to_string(), false)];
            w::confirm_checks(&lib.win, &title, None, checks, t("Delete"), true, move |c| {
                let (api, ids, files, excl) = (api.clone(), ids.clone(), c[0], c[1]);
                run(Box::pin(async move { radarr::delete_many(&api, &ids, files, excl).await }));
            });
        }
        _ => {
            let title = match action {
                "monitor" => t("Monitor"),
                "unmonitor" => t("Unmonitor"),
                _ => t("Search"),
            };
            let body = p("Apply to {n} movie?", "Apply to {n} movies?", n, &[]);
            w::confirm(&lib.win, title, Some(&body), t("OK"), false, move || {
                let (api, ids) = (api.clone(), ids.clone());
                run(Box::pin(async move {
                    match action {
                        "monitor" => radarr::editor(&api, &ids, json!({ "monitored": true })).await,
                        "unmonitor" => radarr::editor(&api, &ids, json!({ "monitored": false })).await,
                        _ => radarr::search(&api, &ids).await,
                    }
                }));
            });
        }
    }
}

/// Loads the library with its queue and profiles. `if_stale`: skip when this server's library was
/// loaded completely less than 30 s ago and nothing was changed on it from the app since.
fn load(lib: &Rc<Lib>, if_stale: bool) {
    let Some(server) = lib.server() else { return };
    let now = glib::monotonic_time();
    if if_stale && lib.error.borrow().is_none() && lib.loaded_for.borrow().as_deref() == Some(&server.id) {
        if let Some((id, at, mark)) = lib.fresh.borrow().clone() {
            if id == server.id && now - at < 30_000_000 && crate::api::write_mark(&id) == mark {
                return;
            }
        }
    }
    let mark = crate::api::write_mark(&server.id);
    lib.fresh.replace(None);
    if lib.loaded_for.borrow().as_deref() != Some(&server.id) {
        lib.movies.borrow_mut().clear();
        lib.loaded.set(false);
        lib.error.replace(None);
        lib.selection.borrow_mut().clear();
        selection_changed(lib);
        lib.content.set_visible_child_name("loading");
        lib.banner.set_visible(false);
    }
    let lib = lib.clone();
    let api = Api::new(&server);
    rt::spawn_local(async move {
        let (m, q, pr) = rt::run(async move { (radarr::movies(&api).await, radarr::queued_movie_ids(&api).await, arr::profiles(&api).await) }).await;
        if lib.server().map(|s| s.id) != Some(server.id.clone()) {
            return;
        }
        let complete = m.is_ok() && q.is_ok() && pr.is_ok();
        match m {
            Ok(list) => {
                lib.movies.replace(list);
                lib.error.replace(None);
            }
            Err(e) => {
                lib.error.replace(Some(classify(&e)));
            }
        }
        if let Ok(q) = q {
            lib.downloading.replace(q.into_iter().collect());
        }
        if let Ok(p) = pr {
            lib.profiles.replace(p);
        }
        lib.loaded_for.replace(Some(server.id.clone()));
        lib.loaded.set(true);
        if complete {
            lib.fresh.replace(Some((server.id.clone(), now, mark)));
        }
        refilter(&lib);
    });
}

fn refilter(lib: &Rc<Lib>) {
    let pr = prefs::load();
    let q = lib.query.borrow().trim().to_lowercase();
    let dl = lib.downloading.borrow().clone();
    let mut v: Vec<Movie> = lib
        .movies
        .borrow()
        .iter()
        .filter(|m| {
            (q.is_empty() || m.title.to_lowercase().contains(&q) || m.year.map(|y| y.to_string()).as_deref() == Some(q.as_str()))
                && match lib.filter.get() {
                    Filter::All => true,
                    Filter::Monitored => m.monitored,
                    Filter::Unmonitored => !m.monitored,
                    Filter::Missing => m.monitored && !m.has_file && m.is_available,
                    Filter::Downloaded => m.has_file,
                    Filter::Downloading => dl.contains(&m.id),
                }
        })
        .cloned()
        .collect();
    let key = |m: &Movie| m.sort_title.to_lowercase();
    match pr.movies_sort.as_str() {
        "YEAR" => v.sort_by_key(|m| (m.year.unwrap_or(0), key(m))),
        "ADDED" => v.sort_by_key(|m| (m.added, key(m))),
        "RELEASE" => v.sort_by_key(|m| (m.release_date(), key(m))),
        "SIZE" => v.sort_by_key(|m| (m.size_on_disk, key(m))),
        "RATING" => v.sort_by(|a, b| a.imdb_rating.or(a.tmdb_rating).unwrap_or(0.0).total_cmp(&b.imdb_rating.or(b.tmdb_rating).unwrap_or(0.0)).then_with(|| key(a).cmp(&key(b)))),
        _ => v.sort_by_key(key),
    }
    if pr.movies_sort_desc {
        v.reverse();
    }
    // Unchanged (coming back to the tab, a refresh with nothing new): the tiles stay as they are
    // instead of being made again, with their posters, for every movie.
    let print = format!("{v:?}|{:?}|{:?}|{}", lib.selection.borrow(), lib.downloading.borrow(), lib.store.n_items());
    if lib.shown.replace(print.clone()) != print || lib.store.n_items() as usize != v.len() {
        let objs: Vec<glib::BoxedAnyObject> = v.iter().map(|m| glib::BoxedAnyObject::new(m.clone())).collect();
        lib.store.splice(0, lib.store.n_items(), &objs);
        lib.shown.replace(format!("{v:?}|{:?}|{:?}|{}", lib.selection.borrow(), lib.downloading.borrow(), lib.store.n_items()));
    }
    lib.visible.replace(v);
    show_content(lib);
}

fn show_content(lib: &Rc<Lib>) {
    let grid = prefs::load().movies_grid;
    lib.view_button.set_icon_name(if grid { "view-list-symbolic" } else { "view-grid-symbolic" });
    lib.view_button.set_tooltip_text(Some(if grid { t("Show as list") } else { t("Show as grid") }));
    while let Some(c) = lib.banner.first_child() {
        lib.banner.remove(&c);
        crate::ui::release::removed(&c);
    }
    if let (Some(e), Some(s)) = (lib.error.borrow().as_ref(), lib.server()) {
        let weak = Rc::downgrade(lib);
        lib.banner.append(&server_error_card(&s, e, move || {
            if let Some(lib) = weak.upgrade() {
                load(&lib, false);
            }
        }));
    }
    lib.banner.set_visible(lib.banner.first_child().is_some());
    if !lib.loaded.get() {
        lib.content.set_visible_child_name("loading");
        return;
    }
    let none = lib.movies.borrow().is_empty();
    if lib.visible.borrow().is_empty() {
        while let Some(c) = lib.empty_box.first_child() {
            lib.empty_box.remove(&c);
            crate::ui::release::removed(&c);
        }
        if !(none && lib.error.borrow().is_some()) {
            let e = if none { w::empty("video-x-generic-symbolic", t("No movies yet"), Some(t("Tap + to add one."))) } else { w::empty("video-x-generic-symbolic", t("No movies match"), None) };
            e.set_vexpand(true);
            e.set_margin_bottom(w::BOTTOM_CLEARANCE);
            lib.empty_box.append(&e);
        }
        lib.content.set_visible_child_name("empty");
    } else {
        lib.content.set_visible_child_name(if grid { "grid" } else { "list" });
    }
}

fn movie_of(item: &glib::Object) -> Option<Movie> {
    item.downcast_ref::<glib::BoxedAnyObject>().map(|b| b.borrow::<Movie>().clone())
}

/// Long press starts (or extends) the selection.
fn long_press(lib: &Rc<Lib>, widget: &impl IsA<gtk::Widget>, li: &gtk::ListItem) {
    let (lib, li) = (lib.clone(), li.downgrade());
    w::on_hold(widget, move || li.upgrade().and_then(|li| li.item()).and_then(|i| movie_of(&i)).map(|m| m.id), move |id| toggle(&lib, id));
}

/// Replaces the picture in `o` and drops the old overlays.
fn reset_overlay(o: &gtk::Overlay, pic: &impl IsA<gtk::Widget>) {
    let mut c = o.first_child();
    while let Some(w) = c {
        c = w.next_sibling();
        if Some(&w) != o.child().as_ref() {
            o.remove_overlay(&w);
        }
    }
    o.set_child(Some(pic));
}

fn setup_factories(lib: &Rc<Lib>) {
    // Grid tile: poster with badge, unmonitored mark and selection check; title and year below.
    let gf = gtk::SignalListItemFactory::new();
    {
        let lib = lib.clone();
        gf.connect_setup(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().expect("list item");
            let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
            b.set_margin_start(5);
            b.set_margin_end(5);
            b.set_margin_bottom(10);
            let o = gtk::Overlay::new();
            o.set_size_request(104, 156);
            b.append(&o);
            b.append(&gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).margin_top(6).build());
            b.append(&gtk::Label::builder().xalign(0.0).css_classes(["dim-label", "mono", "caption"]).build());
            long_press(&lib, &b, li);
            li.set_child(Some(&b));
        });
    }
    {
        let lib = lib.clone();
        gf.connect_bind(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().expect("list item");
            let Some(m) = li.item().and_then(|i| movie_of(&i)) else { return };
            let b = li.child().and_downcast::<gtk::Box>().expect("box");
            let o = b.first_child().and_downcast::<gtk::Overlay>().expect("overlay");
            let title = o.next_sibling().and_downcast::<gtk::Label>().expect("title");
            let year = title.next_sibling().and_downcast::<gtk::Label>().expect("year");
            title.set_label(&m.title);
            year.set_label(&m.year.map(|y| y.to_string()).unwrap_or_default());
            // A fresh picture per bind, so a late image never lands on a recycled tile.
            let pic = crate::ui::images::poster(&m.server, &radarr::poster(m.id, false), 104, "poster");
            pic.set_tooltip_text(Some(&m.title));
            reset_overlay(&o, &crate::ui::images::poster_room(104));
            o.add_overlay(&pic);
            let chip = badge_chip(badge(&m, lib.downloading.borrow().contains(&m.id)));
            chip.set_halign(gtk::Align::Start);
            chip.set_valign(gtk::Align::End);
            o.add_overlay(&chip);
            w::on_poster(&chip);
            if !m.monitored {
                let img = gtk::Image::from_icon_name("view-conceal-symbolic");
                img.set_tooltip_text(Some(t("Unmonitored")));
                img.set_halign(gtk::Align::End);
                img.set_valign(gtk::Align::Start);
                img.add_css_class("movie-unmonitored");
                o.add_overlay(&img);
            }
            if lib.selection.borrow().contains(&m.id) {
                let sel = gtk::Image::from_icon_name("checkbox-checked-symbolic");
                sel.set_pixel_size(36);
                sel.add_css_class("movie-selected");
                o.add_overlay(&sel);
            }
        });
    }
    lib.grid.set_factory(Some(&gf));

    // List row: small poster, title, details and badges.
    let lf = gtk::SignalListItemFactory::new();
    {
        let lib = lib.clone();
        lf.connect_setup(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().expect("list item");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
            row.set_margin_start(16);
            row.set_margin_end(16);
            row.set_margin_top(6);
            row.set_margin_bottom(6);
            let o = gtk::Overlay::new();
            o.set_size_request(54, 81);
            row.append(&o);
            let col = gtk::Box::new(gtk::Orientation::Vertical, 3);
            col.set_valign(gtk::Align::Center);
            col.set_hexpand(true);
            col.append(&gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
            col.append(&gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label", "caption"]).build());
            col.append(&gtk::Box::new(gtk::Orientation::Horizontal, 6));
            row.append(&col);
            long_press(&lib, &row, li);
            li.set_child(Some(&row));
        });
    }
    {
        let lib = lib.clone();
        lf.connect_bind(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().expect("list item");
            let Some(m) = li.item().and_then(|i| movie_of(&i)) else { return };
            let row = li.child().and_downcast::<gtk::Box>().expect("row");
            let selected = lib.selection.borrow().contains(&m.id);
            if selected {
                row.add_css_class("movie-row-selected");
            } else {
                row.remove_css_class("movie-row-selected");
            }
            let o = row.first_child().and_downcast::<gtk::Overlay>().expect("overlay");
            let pic = crate::ui::images::poster(&m.server, &radarr::poster(m.id, false), 54, "poster-small");
            reset_overlay(&o, &crate::ui::images::poster_room(54));
            o.add_overlay(&pic);
            if selected {
                let sel = gtk::Image::from_icon_name("checkbox-checked-symbolic");
                sel.set_pixel_size(24);
                sel.add_css_class("movie-selected");
                o.add_overlay(&sel);
            }
            let col = o.next_sibling().and_downcast::<gtk::Box>().expect("col");
            let title = col.first_child().and_downcast::<gtk::Label>().expect("title");
            let meta = title.next_sibling().and_downcast::<gtk::Label>().expect("meta");
            let badges = meta.next_sibling().and_downcast::<gtk::Box>().expect("badges");
            title.set_label(&m.title);
            let parts = [m.year.map(|y| y.to_string()), m.runtime.map(|r| f("{a0} min", &[("a0", &r)])), Some(m.size_on_disk).filter(|s| *s > 0).map(fmt::bytes), lib.profile_name(m.quality_profile_id)];
            meta.set_label(&parts.into_iter().flatten().collect::<Vec<_>>().join(" · "));
            while let Some(c) = badges.first_child() {
                badges.remove(&c);
                crate::ui::release::removed(&c);
            }
            badges.append(&badge_chip(badge(&m, lib.downloading.borrow().contains(&m.id))));
            if !m.monitored {
                let i = gtk::Image::from_icon_name("view-conceal-symbolic");
                i.add_css_class("dim-label");
                badges.append(&i);
                badges.append(&gtk::Label::builder().label(t("Unmonitored")).css_classes(["dim-label", "caption"]).build());
            }
        });
    }
    lib.list.set_factory(Some(&lf));
}
