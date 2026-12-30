// SPDX-License-Identifier: GPL-3.0-only
//! Series tab (Sonarr): the library as a poster grid or a list, with search, filters, sort, server
//! chips, "downloading" badges and bulk actions on a selection (SeriesScreen.kt, SeriesModel.kt).

mod add;
mod detail;
mod season;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::json;

use crate::api::arr::{self, Profile};
use crate::api::sonarr::{self, Series};
use crate::api::{Api, write_mark};
use crate::data::{prefs, servers::{self, Server, ServiceType}};
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::{images, widgets as w, window::Window};

/// Opens a series page.
pub fn open_series(win: &Window, server_id: &str, series_id: i64) {
    detail::open(win, server_id, series_id);
}

/// Opens Add series; a pre-filled `term` (e.g. "tvdb:81189") is searched straight away.
pub fn open_add(win: &Window, server_id: &str, term: Option<String>) {
    add::open(win, server_id, term);
}

pub const SERIES_TYPES: [&str; 3] = ["standard", "daily", "anime"];

pub fn series_type_label(kind: &str) -> &'static str {
    match kind {
        "daily" => t("Daily (by air date)"),
        "anime" => t("Anime (absolute numbers)"),
        _ => t("Standard (S01E05)"),
    }
}

pub fn season_name(n: i64) -> String {
    if n == 0 { t("Specials").into() } else { f("Season {a0}", &[("a0", &n)]) }
}

pub fn seasons_text(n: i64) -> String {
    p("{n} season", "{n} seasons", n, &[])
}

/// Picks tags from the server's list (TagsPicker).
pub fn tags_picker(win: &Window, all: &[arr::Tag], initial: &[i64], on: impl Fn(Vec<i64>) + 'static) {
    let d = adw::AlertDialog::new(Some(t("Tags")), None);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let mut sorted = all.to_vec();
    sorted.sort_by_key(|x| x.label.to_lowercase());
    let checks: Vec<(i64, gtk::CheckButton)> = sorted.iter().map(|tg| (tg.id, gtk::CheckButton::builder().label(&tg.label).active(initial.contains(&tg.id)).build())).collect();
    checks.iter().for_each(|(_, c)| crate::ui::widgets::wrap_check(c));
    if checks.is_empty() {
        b.append(&w::text(t("No tags yet. Create them in the web UI."), &["dim-label"]));
    }
    for (_, c) in &checks {
        b.append(c);
    }
    d.set_extra_child(Some(&gtk::ScrolledWindow::builder().child(&b).propagate_natural_height(true).max_content_height(360).hscrollbar_policy(gtk::PolicyType::Never).build()));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Save"))]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on(checks.iter().filter(|(_, c)| c.is_active()).map(|(id, _)| *id).collect());
        }
    });
    d.present(Some(win.widget()));
}

pub fn history_label(k: arr::HistoryKind) -> &'static str {
    use arr::HistoryKind::*;
    match k {
        Grabbed => t("Grabbed"),
        Imported => t("Imported"),
        Failed => t("Failed"),
        Deleted => t("Deleted"),
        Renamed => t("Renamed"),
        Ignored => t("Ignored"),
        Other => t("Event"),
    }
}

/// Whether another Ctrl app is installed (its desktop entry exists).
pub fn ctrl_app_installed(desktop_id: &str) -> bool {
    gio::AppInfo::all().iter().any(|a| a.id().as_deref() == Some(desktop_id))
}

pub fn launch_link(win: &Window, uri: &str) {
    crate::ui::lock::expect_return();
    if gio::AppInfo::launch_default_for_uri(uri, gio::AppLaunchContext::NONE).is_err() {
        win.toast(t("Couldn't load this"));
    }
}

/// Progress colour: unmonitored, done, ended with episodes missing, or still going.
fn progress_kind(s: &Series) -> &'static str {
    if !s.monitored {
        "muted"
    } else if s.complete() {
        "accent"
    } else if s.ended {
        "error"
    } else {
        ""
    }
}

pub fn progress_bar(fraction: f64, kind: &str) -> gtk::ProgressBar {
    let pb = w::progress(fraction, if kind == "muted" { "" } else { kind });
    if kind == "muted" {
        pb.add_css_class("series-unmonitored");
    }
    pb
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Monitored,
    Unmonitored,
    Continuing,
    Ended,
    Missing,
    Downloading,
}

const FILTERS: [Filter; 7] = [Filter::All, Filter::Monitored, Filter::Unmonitored, Filter::Continuing, Filter::Ended, Filter::Missing, Filter::Downloading];

fn filter_label(x: Filter) -> &'static str {
    match x {
        Filter::All => t("All"),
        Filter::Monitored => t("Monitored"),
        Filter::Unmonitored => t("Unmonitored"),
        Filter::Continuing => t("Continuing"),
        Filter::Ended => t("Ended"),
        Filter::Missing => t("Missing"),
        Filter::Downloading => t("Downloading"),
    }
}

const SORTS: [&str; 7] = ["TITLE", "YEAR", "ADDED", "NEXT_AIRING", "PREVIOUS_AIRING", "SIZE", "PROGRESS"];

fn sort_label(s: &str) -> &'static str {
    match s {
        "YEAR" => t("Year"),
        "ADDED" => t("Date added"),
        "NEXT_AIRING" => t("Next airing"),
        "PREVIOUS_AIRING" => t("Last aired"),
        "SIZE" => t("Size on disk"),
        "PROGRESS" => t("Episodes downloaded"),
        _ => t("Title"),
    }
}

struct State {
    win: Window,
    server_id: RefCell<Option<String>>,
    series: RefCell<Vec<Series>>,
    downloading: RefCell<HashSet<i64>>,
    profiles: RefCell<Vec<Profile>>,
    error: RefCell<Option<anyhow::Error>>,
    loaded: Cell<bool>,
    loaded_for: RefCell<Option<String>>,
    /// Server, time and write mark of the last complete load (Freshness.kt).
    fresh: RefCell<Option<(String, i64, u64)>>,
    query: RefCell<String>,
    filter: Cell<Filter>,
    selection: RefCell<HashSet<i64>>,
    generation: Cell<u64>,
    store: gio::ListStore,
    /// What the store shows now (see fill_store).
    shown: RefCell<String>,
    body: gtk::Stack,
    selection_bar: gtk::Box,
    selection_count: gtk::Label,
    title_row: gtk::Box,
    chips_slot: gtk::Box,
    search: gtk::SearchEntry,
    grid_btn: gtk::Button,
}

impl State {
    fn sonarrs() -> Vec<Server> {
        servers::of_type(ServiceType::Sonarr)
    }

    fn server(&self) -> Option<Server> {
        let all = Self::sonarrs();
        let id = self.server_id.borrow().clone();
        all.iter().find(|s| Some(&s.id) == id.as_ref()).cloned().or_else(|| all.first().cloned())
    }

    fn is_fresh(&self, s: &Server) -> bool {
        match &*self.fresh.borrow() {
            Some((id, at, mark)) => *id == s.id && fmt::now() - at < 30 && write_mark(&s.id) == *mark,
            None => false,
        }
    }

    fn load_if_stale(self: &Rc<Self>) {
        let Some(s) = self.server() else { return };
        if self.loaded.get() && self.error.borrow().is_none() && self.loaded_for.borrow().as_deref() == Some(s.id.as_str()) && self.is_fresh(&s) {
            return;
        }
        self.load();
    }

    fn load(self: &Rc<Self>) {
        let Some(s) = self.server() else { return };
        let begin = (s.id.clone(), fmt::now(), write_mark(&s.id));
        self.fresh.replace(None);
        if self.loaded_for.borrow().as_deref() != Some(s.id.as_str()) {
            self.series.borrow_mut().clear();
            self.loaded.set(false);
            self.error.replace(None);
            self.selection.borrow_mut().clear();
            self.render();
        }
        let g = self.generation.get() + 1;
        self.generation.set(g);
        let api = Api::new(&s);
        let me = self.clone();
        rt::spawn_local(async move {
            let (all, q, pr) = rt::run(async move { futures_util::join!(sonarr::all_series(&api), sonarr::queued(&api), arr::profiles(&api)) }).await;
            if me.generation.get() != g {
                return;
            }
            let ok = all.is_ok() && q.is_ok() && pr.is_ok();
            match all {
                Ok(v) => {
                    me.series.replace(v);
                    me.error.replace(None);
                }
                Err(e) => {
                    me.error.replace(Some(e));
                }
            }
            if let Ok((ids, _)) = q {
                me.downloading.replace(ids);
            }
            if let Ok(x) = pr {
                me.profiles.replace(x);
            }
            me.loaded_for.replace(Some(s.id.clone()));
            me.loaded.set(true);
            if ok {
                me.fresh.replace(Some(begin));
            }
            me.render();
        });
    }

    fn visible(&self) -> Vec<Series> {
        let pr = prefs::load();
        let q = self.query.borrow().trim().to_lowercase();
        let dl = self.downloading.borrow();
        let filter = self.filter.get();
        let mut list: Vec<Series> = self
            .series
            .borrow()
            .iter()
            .filter(|s| {
                (q.is_empty() || s.title.to_lowercase().contains(&q) || s.network.as_deref().is_some_and(|n| n.to_lowercase().contains(&q)))
                    && match filter {
                        Filter::All => true,
                        Filter::Monitored => s.monitored,
                        Filter::Unmonitored => !s.monitored,
                        Filter::Continuing => !s.ended,
                        Filter::Ended => s.ended,
                        Filter::Missing => s.monitored && s.episode_file_count < s.episode_count,
                        Filter::Downloading => dl.contains(&s.id),
                    }
            })
            .cloned()
            .collect();
        let sort = pr.series_sort.as_str();
        list.sort_by(|a, b| {
            let o = match sort {
                "YEAR" => a.year.unwrap_or(0).cmp(&b.year.unwrap_or(0)),
                "ADDED" => a.added.cmp(&b.added),
                // Series without a next episode go last.
                "NEXT_AIRING" => (a.next_airing.is_none(), a.next_airing).cmp(&(b.next_airing.is_none(), b.next_airing)),
                "PREVIOUS_AIRING" => a.previous_airing.cmp(&b.previous_airing),
                "SIZE" => a.size_on_disk.cmp(&b.size_on_disk),
                "PROGRESS" => a.progress().partial_cmp(&b.progress()).unwrap_or(std::cmp::Ordering::Equal),
                _ => std::cmp::Ordering::Equal,
            };
            o.then_with(|| a.sort_title.cmp(&b.sort_title))
        });
        if pr.series_sort_desc {
            list.reverse();
        }
        list
    }

    fn profile_name(&self, id: i64) -> Option<String> {
        self.profiles.borrow().iter().find(|x| x.id == id).map(|x| x.name.clone())
    }

    fn update_selection_bar(&self) {
        let n = self.selection.borrow().len();
        self.selection_bar.set_visible(n > 0);
        self.title_row.set_visible(n == 0);
        self.selection_count.set_label(&f("{a0} selected", &[("a0", &n)]));
    }

    fn toggle(self: &Rc<Self>, id: i64) {
        {
            let mut s = self.selection.borrow_mut();
            if !s.remove(&id) {
                s.insert(id);
            }
        }
        self.fill_store();
    }

    fn fill_store(&self) {
        let visible = self.visible();
        // Unchanged (coming back to the tab, a refresh with nothing new): the tiles stay as they are
        // instead of being made again, with their posters, for every series.
        let print = format!("{visible:?}|{:?}|{:?}|{:?}", self.selection.borrow(), self.downloading.borrow(), self.server().map(|s| s.id));
        if self.shown.replace(print.clone()) != print || self.store.n_items() as usize != visible.len() {
            let items: Vec<glib::BoxedAnyObject> = visible.into_iter().map(glib::BoxedAnyObject::new).collect();
            self.store.splice(0, self.store.n_items(), &items);
        }
        self.update_selection_bar();
    }

    fn render(self: &Rc<Self>) {
        let Some(server) = self.server() else { return };
        let grid = prefs::load().series_grid;
        self.grid_btn.set_icon_name(if grid { "view-list-symbolic" } else { "view-grid-symbolic" });
        self.grid_btn.set_tooltip_text(Some(if grid { t("Show as list") } else { t("Show as grid") }));
        while let Some(c) = self.chips_slot.first_child() {
            self.chips_slot.remove(&c);
            crate::ui::release::removed(&c);
        }
        let me = self.clone();
        self.chips_slot.append(&w::server_chips(&Self::sonarrs(), &server.id, move |id| {
            me.server_id.replace(Some(id));
            me.load();
        }));
        self.fill_store();
        let failed = self.series.borrow().is_empty() && self.error.borrow().is_some();
        let name = if failed {
            let me = self.clone();
            let v = w::error_view(self.error.borrow().as_ref().expect("error"), move || me.load());
            v.set_title(&server.display_name());
            set_child(&self.body, "error", &v);
            "error"
        } else if !self.loaded.get() {
            "loading"
        } else if self.store.n_items() == 0 {
            let none = self.series.borrow().is_empty();
            let v = w::empty("tv-symbolic", if none { t("No series yet") } else { t("No series match") }, if none { Some(t("Tap + to add one.")) } else { None });
            v.set_margin_bottom(w::BOTTOM_CLEARANCE);
            set_child(&self.body, "empty", &v);
            "empty"
        } else if grid {
            "grid"
        } else {
            "list"
        };
        self.body.set_visible_child_name(name);
    }
}

fn set_child(stack: &gtk::Stack, name: &str, child: &impl IsA<gtk::Widget>) {
    if let Some(old) = stack.child_by_name(name) {
        stack.remove(&old);
    }
    stack.add_named(child, Some(name));
}

fn item_series(o: &glib::Object) -> Option<Series> {
    o.downcast_ref::<glib::BoxedAnyObject>().map(|b| b.borrow::<Series>().clone())
}

/// The poster grid and the list share the store; each has its own factory.
fn factory(state: &Rc<State>, grid: bool) -> gtk::SignalListItemFactory {
    let fac = gtk::SignalListItemFactory::new();
    let st = Rc::downgrade(state);
    fac.connect_setup(move |_, li| {
        let li = li.downcast_ref::<gtk::ListItem>().expect("list item");
        let root = gtk::Box::new(if grid { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, if grid { 4 } else { 14 });
        root.add_css_class(if grid { "series-tile" } else { "series-row" });
        // A long press starts (or changes) the selection.
        let (st, r2) = (st.clone(), root.downgrade());
        w::on_hold(&root, move || r2.upgrade().and_then(|r| r.widget_name().parse::<i64>().ok()), move |id| {
            if let Some(st) = st.upgrade() {
                st.toggle(id);
            }
        });
        li.set_child(Some(&root));
    });
    let st = Rc::downgrade(state);
    fac.connect_bind(move |_, li| {
        let li = li.downcast_ref::<gtk::ListItem>().expect("list item");
        let (Some(st), Some(root), Some(s)) = (st.upgrade(), li.child().and_downcast::<gtk::Box>(), li.item().and_then(|o| item_series(&o))) else { return };
        let Some(server) = st.server() else { return };
        while let Some(c) = root.first_child() {
            root.remove(&c);
            crate::ui::release::removed(&c);
        }
        root.set_widget_name(&s.id.to_string());
        let selected = st.selection.borrow().contains(&s.id);
        let downloading = st.downloading.borrow().contains(&s.id);
        if selected {
            root.add_css_class("selected-item");
        } else {
            root.remove_css_class("selected-item");
        }
        let counts = format!("{}/{}", s.episode_file_count, s.episode_count);
        let check = || {
            let i = gtk::Image::from_icon_name("checkbox-checked-symbolic");
            i.add_css_class("poster-check");
            i
        };
        if grid {
            let o = gtk::Overlay::new();
            let pic = images::poster(&server, &sonarr::poster(s.id, false), 108, "poster");
            pic.set_hexpand(true);
            o.set_child(Some(&images::poster_room(108)));
            o.add_overlay(&pic);
            if downloading {
                let c = w::chip(t("Downloading"), "accent");
                c.set_halign(gtk::Align::Start);
                c.set_valign(gtk::Align::End);
                o.add_overlay(&c);
                w::on_poster(&c);
            }
            if !s.monitored {
                let i = gtk::Image::from_icon_name("non-starred-symbolic");
                i.set_tooltip_text(Some(t("Unmonitored")));
                i.set_halign(gtk::Align::End);
                i.set_valign(gtk::Align::Start);
                i.add_css_class("poster-badge");
                o.add_overlay(&i);
            }
            if selected {
                let i = check();
                i.set_pixel_size(36);
                o.add_overlay(&i);
            }
            root.append(&o);
            root.append(&progress_bar(s.progress(), progress_kind(&s)));
            root.append(&gtk::Label::builder().label(&s.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
            root.append(&gtk::Label::builder().label(&counts).xalign(0.0).css_classes(["mono", "dim-label", "caption"]).build());
        } else {
            let o = gtk::Overlay::new();
            o.set_child(Some(&images::poster_room(54)));
            o.add_overlay(&images::poster(&server, &sonarr::poster(s.id, false), 54, "poster-small"));
            if selected {
                o.add_overlay(&check());
            }
            o.set_valign(gtk::Align::Center);
            root.append(&o);
            let col = gtk::Box::new(gtk::Orientation::Vertical, 3);
            col.set_hexpand(true);
            col.set_valign(gtk::Align::Center);
            col.append(&gtk::Label::builder().label(&s.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
            let meta = [
                s.year.map(|y| y.to_string()),
                s.network.clone(),
                Some(seasons_text(s.seasons.iter().filter(|x| x.number > 0).count() as i64)),
                Some(s.size_on_disk).filter(|x| *x > 0).map(fmt::bytes),
                st.profile_name(s.quality_profile_id),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            col.append(&gtk::Label::builder().label(&meta).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label"]).build());
            let pr = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let bar = progress_bar(s.progress(), progress_kind(&s));
            bar.set_hexpand(true);
            pr.append(&bar);
            pr.append(&gtk::Label::builder().label(&counts).css_classes(["caption", "mono"]).build());
            col.append(&pr);
            let chips = adw::WrapBox::builder().child_spacing(6).line_spacing(4).build();
            if downloading {
                chips.append(&w::chip(t("Downloading"), "accent"));
            }
            chips.append(&w::chip(if s.ended { t("Ended") } else { t("Continuing") }, ""));
            if !s.monitored {
                chips.append(&w::chip(t("Unmonitored"), ""));
            }
            col.append(&chips);
            root.append(&col);
        }
    });
    fac
}

/// What a bulk action does once it's done: say so, clear the selection and load again.
fn bulk_done(st: &Rc<State>, n: i64) -> impl FnOnce(()) + 'static {
    let st = st.clone();
    move |_| {
        st.win.toast(&f("Done for {a0}", &[("a0", &n)]));
        st.selection.borrow_mut().clear();
        st.load();
    }
}

fn bulk(state: &Rc<State>, action: &'static str) {
    let Some(server) = state.server() else { return };
    let ids: Vec<i64> = state.selection.borrow().iter().copied().collect();
    let n = ids.len() as i64;
    let win = state.win.clone();
    let api = Api::new(&server);
    let st = state.clone();
    match action {
        "profile" => {
            let opts = st.profiles.borrow().iter().map(|x| (x.id, x.name.clone())).collect();
            let w2 = win.clone();
            w::choose(&win, t("Change quality profile"), None, opts, None, move |id| {
                let (api, ids) = (api.clone(), ids.clone());
                w::spawn(&w2, async move { sonarr::editor(&api, ids, json!({ "qualityProfileId": id })).await }, bulk_done(&st, n));
            });
        }
        "delete" => {
            let w2 = win.clone();
            w::confirm_checks(
                &win,
                &p("Delete {n} series?", "Delete {n} series?", n, &[]),
                None,
                vec![(t("Also delete the series folder and all its episodes").into(), false), (t("Don't add it again from import lists").into(), false)],
                t("Delete"),
                true,
                move |c| {
                    let (api, ids) = (api.clone(), ids.clone());
                    w::spawn(&w2, async move { sonarr::delete_many(&api, ids, c[0], c[1]).await }, bulk_done(&st, n));
                },
            );
        }
        _ => {
            let title = match action {
                "monitor" => t("Monitor"),
                "unmonitor" => t("Unmonitor"),
                _ => t("Search"),
            };
            let w2 = win.clone();
            w::confirm(&win, title, Some(&p("Apply to {n} series?", "Apply to {n} series?", n, &[])), t("OK"), false, move || {
                let (api, ids) = (api.clone(), ids.clone());
                w::spawn(
                    &w2,
                    async move {
                        match action {
                            "monitor" => sonarr::editor(&api, ids, json!({ "monitored": true })).await,
                            "unmonitor" => sonarr::editor(&api, ids, json!({ "monitored": false })).await,
                            _ => sonarr::search_many(&api, ids).await,
                        }
                    },
                    bulk_done(&st, n),
                );
            });
        }
    }
}

fn library(win: &Window, header: &adw::HeaderBar) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    // The title, or the selection bar while something is selected.
    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    title_row.append(&w::tab_title(t("Series")));
    let selection_bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    selection_bar.add_css_class("selection-bar");
    selection_bar.set_visible(false);
    // (In large text the count takes two lines; it made the page wider than the window.)
    let selection_count = gtk::Label::builder().hexpand(true).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["heading"]).build();
    let search = gtk::SearchEntry::builder().placeholder_text(t("Search your series")).hexpand(true).build();
    crate::ui::hint::fits(&search);
    search.set_margin_start(14);
    search.set_margin_end(14);
    search.set_margin_bottom(4);
    let search_bar = gtk::Revealer::builder().child(&search).reveal_child(false).build();
    let chips_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let body = gtk::Stack::builder().vexpand(true).build();
    let grid_btn = gtk::Button::builder().css_classes(["flat"]).build();
    let state = Rc::new(State {
        win: win.clone(),
        server_id: RefCell::new(None),
        series: RefCell::new(vec![]),
        downloading: RefCell::new(HashSet::new()),
        profiles: RefCell::new(vec![]),
        error: RefCell::new(None),
        loaded: Cell::new(false),
        loaded_for: RefCell::new(None),
        fresh: RefCell::new(None),
        query: RefCell::new(String::new()),
        filter: Cell::new(Filter::All),
        selection: RefCell::new(HashSet::new()),
        generation: Cell::new(0),
        store: gio::ListStore::new::<glib::BoxedAnyObject>(),
        shown: RefCell::new(String::new()),
        body: body.clone(),
        selection_bar: selection_bar.clone(),
        selection_count: selection_count.clone(),
        title_row: title_row.clone(),
        chips_slot: chips_slot.clone(),
        search: search.clone(),
        grid_btn: grid_btn.clone(),
    });

    // Selection bar: clear, count, monitor, unmonitor, search, delete; select all and profile in a menu.
    let st = state.clone();
    selection_bar.append(&w::icon_button("window-close-symbolic", t("Clear selection"), move |_| {
        st.selection.borrow_mut().clear();
        st.fill_store();
    }));
    selection_bar.append(&selection_count);
    for (icon, tip, action) in [
        ("starred-symbolic", t("Monitor"), "monitor"),
        ("non-starred-symbolic", t("Unmonitor"), "unmonitor"),
        ("system-search-symbolic", t("Search"), "search"),
        ("user-trash-symbolic", t("Delete"), "delete"),
    ] {
        let st = state.clone();
        selection_bar.append(&w::icon_button(icon, tip, move |_| bulk(&st, action)));
    }
    let st = state.clone();
    selection_bar.append(&w::icon_button("view-more-symbolic", t("More actions"), move |_| {
        let st2 = st.clone();
        w::choose(&st.win, t("More actions"), None, vec![("all", t("Select all").to_string()), ("profile", t("Change quality profile").to_string())], None, move |a| {
            if a == "all" {
                let ids: Vec<i64> = st2.visible().iter().map(|s| s.id).collect();
                st2.selection.borrow_mut().extend(ids);
                st2.fill_store();
            } else {
                bulk(&st2, "profile");
            }
        });
    }));

    // Title row actions as on Movies (SeriesScreen.kt TabTitle): search, sort, grid/list, add;
    // refresh on the left of the header (pull to refresh on Android).
    let st = state.clone();
    let add_btn = w::icon_button("list-add-symbolic", t("Add series"), move |_| {
        if let Some(s) = st.server() {
            add::open(&st.win, &s.id, None);
        }
    });
    let st = state.clone();
    grid_btn.connect_clicked(move |_| {
        prefs::update(|x| x.series_grid = !x.series_grid);
        st.render();
    });
    let st = state.clone();
    let sort_btn = w::icon_button("view-sort-ascending-symbolic", t("Sort"), move |_| {
        let pr = prefs::load();
        let opts: Vec<((String, bool), String)> = SORTS
            .iter()
            .flat_map(|s| [((s.to_string(), false), format!("{} {}", sort_label(s), t("↑"))), ((s.to_string(), true), format!("{} {}", sort_label(s), t("↓")))])
            .collect();
        let st2 = st.clone();
        w::choose(&st.win, t("Sort"), None, opts, Some((pr.series_sort.clone(), pr.series_sort_desc)), move |(s, d)| {
            prefs::update(|x| {
                x.series_sort = s.clone();
                x.series_sort_desc = d;
            });
            st2.render();
        });
    });
    let (sb, st) = (search_bar.clone(), state.clone());
    let search_btn = w::icon_button("system-search-symbolic", t("Search"), move |_| {
        let on = !sb.reveals_child();
        sb.set_reveal_child(on);
        if on {
            st.search.grab_focus();
        } else {
            st.search.set_text("");
        }
    });
    title_row.append(&gtk::Box::builder().hexpand(true).build());
    for b in [&search_btn, &sort_btn, &grid_btn, &add_btn] {
        b.set_valign(gtk::Align::Center);
        title_row.append(b);
    }
    title_row.set_margin_end(8);
    let st = state.clone();
    header.pack_end(&w::icon_button("view-refresh-symbolic", t("Retry"), move |_| st.load()));

    let st = state.clone();
    search.connect_search_changed(move |e| {
        st.query.replace(e.text().to_string());
        st.render();
    });
    let st = state.clone();
    let filter_chips = w::chips(FILTERS.iter().enumerate().map(|(i, x)| (i, filter_label(*x).to_string())).collect(), Some(0usize), move |i| {
        st.filter.set(FILTERS[i]);
        st.render();
    });

    // Grid and list over one store.
    let model = gtk::NoSelection::new(Some(state.store.clone()));
    let grid = gtk::GridView::builder().model(&model).factory(&factory(&state, true)).single_click_activate(true).min_columns(2).max_columns(8).css_classes(["series-grid"]).build();
    let list = gtk::ListView::builder().model(&model).factory(&factory(&state, false)).single_click_activate(true).css_classes(["series-list"]).build();
    let activate = {
        let st = state.clone();
        move |pos: u32| {
            let Some(s) = st.store.item(pos).and_then(|o| item_series(&o)) else { return };
            if !st.selection.borrow().is_empty() {
                st.toggle(s.id);
            } else if let Some(server) = st.server() {
                detail::open(&st.win, &server.id, s.id);
            }
        }
    };
    let a2 = activate.clone();
    grid.connect_activate(move |v, pos| {
        v.scroll_to(pos, gtk::ListScrollFlags::FOCUS, None);
        a2(pos)
    });
    list.connect_activate(move |v, pos| {
        v.scroll_to(pos, gtk::ListScrollFlags::FOCUS, None);
        activate(pos)
    });
    body.add_named(&w::loading(), Some("loading"));
    for (v, name) in [(grid.upcast::<gtk::Widget>(), "grid"), (list.upcast(), "list")] {
        let sc = crate::ui::fold::long_list(&v);
        v.add_css_class("room-below");
        body.add_named(&sc, Some(name));
    }

    let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
    // (With the keyboard open on a phone on its side the search field stands at the top.)
    // (In a box of its own: the row itself also goes while series are being selected.)
    let title_room = gtk::Box::new(gtk::Orientation::Vertical, 0);
    title_room.append(&title_row);
    crate::ui::room::only_with(win.widget(), &title_room);
    crate::ui::room::only_with(win.widget(), &chips_slot);
    head.append(&title_room);
    head.append(&selection_bar);
    head.append(&chips_slot);
    head.append(&search_bar);
    head.append(&filter_chips);
    crate::ui::room::only_with(win.widget(), &filter_chips);
    root.append(&crate::ui::fold::Fold::new(&head, &body));
    state.render();
    // Loads when the tab comes into view again, unless it was loaded a moment ago (Freshness.kt).
    let st = state.clone();
    root.connect_map(move |_| st.load_if_stale());
    root.upcast()
}

/// Buttons packed into a header bar (to tell which ones the library added).
fn header_buttons(h: &adw::HeaderBar) -> Vec<gtk::Widget> {
    let mut out = vec![];
    let mut stack = vec![h.clone().upcast::<gtk::Widget>()];
    while let Some(wd) = stack.pop() {
        let mut c = wd.first_child();
        while let Some(x) = c {
            if x.is::<gtk::Button>() {
                out.push(x.clone());
            } else {
                stack.push(x.clone());
            }
            c = x.next_sibling();
        }
    }
    out
}

/// The Series tab: the library, or "No Sonarr server yet" until one is added.
pub fn tab(win: &Window, header: &adw::HeaderBar) -> gtk::Widget {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let packed: Rc<RefCell<Vec<gtk::Widget>>> = Rc::new(RefCell::new(vec![]));
    let has = Rc::new(Cell::new(None::<bool>));
    let build: Rc<dyn Fn()> = {
        let (holder, win, header) = (holder.clone(), win.clone(), header.clone());
        Rc::new(move || {
            let any = !State::sonarrs().is_empty();
            // The library follows server changes itself (chips, removed servers); only switch views here.
            if has.get() == Some(any) && !any {
                return;
            }
            has.set(Some(any));
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            for wd in packed.borrow_mut().drain(..) {
                header.remove(&wd);
            }
            if any {
                let before = header_buttons(&header);
                holder.append(&library(&win, &header));
                packed.replace(header_buttons(&header).into_iter().filter(|c| !before.contains(c)).collect());
            } else {
                holder.append(&w::tab_title(t("Series")));
                let w2 = win.clone();
                let e = w::empty_with_button(
                    "tv-symbolic",
                    t("No Sonarr server yet"),
                    Some(crate::ui::you::no_servers().unwrap_or(t("Add your Sonarr server to see your series here."))),
                    &f("Add {a0}", &[("a0", &"Sonarr")]),
                    move || crate::ui::server_edit::open_new(&w2, ServiceType::Sonarr, Default::default()),
                );
                e.set_vexpand(true);
                e.set_margin_bottom(w::BOTTOM_CLEARANCE);
                holder.append(&e);
            }
        })
    };
    build();
    let b = build.clone();
    servers::watch(&holder, move || b());
    holder.upcast()
}
