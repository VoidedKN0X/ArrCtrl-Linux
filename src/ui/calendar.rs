// SPDX-License-Identifier: GPL-3.0-only
//! Calendar tab (CalendarScreen.kt, CalendarModel.kt): upcoming movies, episodes and albums from every
//! Radarr, Sonarr and Lidarr server, as an agenda or a month grid, filtered by type, server and
//! monitored status.
//!
//! - Episodes air at a moment in time (Sonarr's `airDateUtc`): shown at that time, on that day, in
//!   the phone's time zone.
//! - Movie and album release dates are whole days stored as midnight UTC, so they're shown on that
//!   calendar date in every time zone (otherwise anyone west of UTC would see them a day early).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::Value;

use crate::api::{Api, J, enc, lidarr};
use crate::data::prefs;
use crate::data::servers::{self, Server, ServiceType};
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets as w;
use crate::ui::window::Window;

/// Days the agenda shows at first, and how many more each "Show more" adds.
const AGENDA_STEP: i64 = 28;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Movie,
    Episode,
    Album,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Release {
    Cinema,
    Digital,
    Physical,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Status {
    Downloaded,
    Missing,
    Upcoming,
    Unmonitored,
}

fn status_class(s: Status) -> &'static str {
    match s {
        Status::Downloaded => "ok",
        Status::Missing => "error",
        Status::Upcoming => "on",
        Status::Unmonitored => "",
    }
}

#[derive(Clone, Debug)]
struct Entry {
    server: Server,
    kind: Kind,
    at: i64,
    /// Days since 1970-01-01.
    day: i64,
    title: String,
    subtitle: Option<String>,
    status: Status,
    release: Option<Release>,
    movie_id: Option<i64>,
    series_id: Option<i64>,
    finale: bool,
    premiere: bool,
    artist_id: Option<i64>,
}

impl Entry {
    fn key(&self) -> String {
        format!("{}:{:?}:{:?}:{}:{:?}:{}", self.server.id, self.kind, self.movie_id.or(self.series_id).or(self.artist_id), self.subtitle.clone().unwrap_or_default(), self.release, self.day)
    }
}

// ---------------------------------------------------------------- dates

/// Days since 1970-01-01 for a civil date (proleptic Gregorian).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day number.
fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

/// Monday = 0 … Sunday = 6.
fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// The day a whole-day release date (stored at midnight UTC) belongs to.
fn release_day(ts: i64) -> i64 {
    ts.div_euclid(86_400)
}

/// The day an episode airs on, in the phone's time zone.
fn air_day(ts: i64) -> i64 {
    fmt::local(ts).map(|d| days(d.year() as i64, d.month() as i64, d.day_of_month() as i64)).unwrap_or_else(|| release_day(ts))
}

fn today() -> i64 {
    air_day(fmt::now())
}

fn local_midnight(day: i64) -> glib::DateTime {
    let (y, m, d) = civil(day);
    glib::DateTime::from_local(y as i32, m as i32, d as i32, 0, 0, 0.0).expect("date")
}

/// Ask the servers for a day either side, so time zones never drop an entry at the edges.
fn request_window(from: i64, to: i64) -> (String, String) {
    let iso = |d: glib::DateTime| d.to_utc().ok().and_then(|u| u.format("%Y-%m-%dT%H:%M:%SZ").ok()).map(|s| s.to_string()).unwrap_or_default();
    (iso(local_midnight(from - 1)), iso(local_midnight(to + 2)))
}

/// First day of the week: Sunday where the phone's region uses it, otherwise Monday (0 = Monday).
fn first_weekday() -> i64 {
    let sunday = glib::language_names().iter().next().map(|n| {
        let n = n.as_str();
        ["_US", "_CA", "_JP", "_BR", "_MX", "_IL", "_PH", "_AU"].iter().any(|r| n.contains(r))
    });
    if sunday == Some(true) { 6 } else { 0 }
}

/// First and last day of the six-week month grid.
fn month_grid(y: i64, m: i64, first_weekday: i64) -> (i64, i64) {
    let first = days(y, m, 1);
    let start = first - (weekday(first) - first_weekday).rem_euclid(7);
    (start, start + 41)
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn day_header(day: i64, today: i64) -> String {
    match day - today {
        0 => t("Today").into(),
        1 => t("Tomorrow").into(),
        -1 => t("Yesterday").into(),
        _ => capitalise(&crate::i18n::format_date(&local_midnight(day), "%A, %e %b %Y")),
    }
}

// ---------------------------------------------------------------- loading

fn join(parts: &[Option<String>]) -> Option<String> {
    let s = parts.iter().flatten().cloned().collect::<Vec<_>>().join(" · ");
    Some(s).filter(|s| !s.is_empty())
}

fn movie_entries(s: &Server, movies: &[Value], now: i64) -> Vec<Entry> {
    let mut out = vec![];
    for m in movies {
        let Some(id) = m.i("id") else { continue };
        let has_file = m.b("hasFile").unwrap_or(false);
        let monitored = m.b("monitored").unwrap_or(false);
        for (key, rel) in [("inCinemas", Release::Cinema), ("digitalRelease", Release::Digital), ("physicalRelease", Release::Physical)] {
            let Some(at) = fmt::instant(m.s(key).as_deref()) else { continue };
            out.push(Entry {
                server: s.clone(),
                kind: Kind::Movie,
                at,
                day: release_day(at),
                title: m.s("title").unwrap_or_else(|| format!("#{id}")),
                subtitle: m.i("year").filter(|y| *y > 0).map(|y| y.to_string()),
                status: if has_file {
                    Status::Downloaded
                } else if !monitored {
                    Status::Unmonitored
                } else if rel != Release::Cinema && at < now {
                    // Only a home release makes a movie downloadable; a past cinema date isn't "missing".
                    Status::Missing
                } else {
                    Status::Upcoming
                },
                release: Some(rel),
                movie_id: Some(id),
                series_id: None,
                finale: false,
                premiere: false,
                artist_id: None,
            });
        }
    }
    out
}

fn episode_entries(s: &Server, eps: &[Value], now: i64) -> Vec<Entry> {
    eps.iter()
        .filter_map(|e| {
            let at = fmt::instant(e.s("airDateUtc").as_deref())?;
            let series = e.o("series");
            let series_id = e.i("seriesId").unwrap_or(0);
            let number = e.i("episodeNumber");
            Some(Entry {
                server: s.clone(),
                kind: Kind::Episode,
                at,
                day: air_day(at),
                title: series.s("title").unwrap_or_else(|| format!("#{series_id}")),
                subtitle: join(&[fmt::episode(e.i("seasonNumber"), number), e.s("title")]),
                status: if e.b("hasFile").unwrap_or(false) {
                    Status::Downloaded
                } else if !e.b("monitored").unwrap_or(false) || series.b("monitored") == Some(false) {
                    Status::Unmonitored
                } else if at < now {
                    Status::Missing
                } else {
                    Status::Upcoming
                },
                release: None,
                movie_id: None,
                series_id: Some(series_id),
                finale: e.s("finaleType").is_some(),
                premiere: number == Some(1),
                artist_id: None,
            })
        })
        .collect()
}

fn album_entries(s: &Server, albums: &[lidarr::Album], now: i64) -> Vec<Entry> {
    albums
        .iter()
        .filter_map(|a| {
            let at = a.release_date?;
            Some(Entry {
                server: s.clone(),
                kind: Kind::Album,
                at,
                day: release_day(at),
                title: a.artist.as_ref().map(|x| x.name.clone()).unwrap_or_else(|| a.title.clone()),
                subtitle: join(&[a.artist.as_ref().map(|_| a.title.clone()), a.album_type.clone()]),
                status: if a.complete() {
                    Status::Downloaded
                } else if !a.monitored || a.artist.as_ref().is_some_and(|x| !x.monitored) {
                    Status::Unmonitored
                } else if at < now {
                    Status::Missing
                } else {
                    Status::Upcoming
                },
                release: None,
                movie_id: None,
                series_id: None,
                finale: false,
                premiere: false,
                artist_id: Some(a.artist_id),
            })
        })
        .collect()
}

async fn load_server(s: Server, start: String, end: String, unmonitored: bool, now: i64) -> anyhow::Result<Vec<Entry>> {
    let api = Api::new(&s);
    let q = format!("start={}&end={}&unmonitored={unmonitored}", enc(&start), enc(&end));
    Ok(match s.kind {
        ServiceType::Radarr => movie_entries(&s, api.get(&format!("/calendar?{q}")).await?.items(), now),
        ServiceType::Lidarr => album_entries(&s, &lidarr::calendar(&api, &start, &end, unmonitored).await?, now),
        _ => episode_entries(&s, api.get(&format!("/calendar?{q}&includeSeries=true")).await?.items(), now),
    })
}

/// Merges every server's entries: only days in `from..=to`, one copy of each, sorted by time, then
/// title, then subtitle, then server name, so the order is stable between refreshes.
fn merge(per_server: Vec<Vec<Entry>>, from: i64, to: i64) -> Vec<Entry> {
    let mut seen = HashSet::new();
    let mut out: Vec<Entry> = per_server.into_iter().flatten().filter(|e| e.day >= from && e.day <= to).filter(|e| seen.insert(e.key())).collect();
    out.sort_by(|a, b| {
        a.at.cmp(&b.at)
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then(a.subtitle.clone().unwrap_or_default().cmp(&b.subtitle.clone().unwrap_or_default()))
            .then(a.server.name.to_lowercase().cmp(&b.server.name.to_lowercase()))
    });
    out
}

/// Entries on `from..=to` from `servers`, merged and sorted, plus the servers that failed.
async fn load(servers: Vec<Server>, from: i64, to: i64, monitored_only: bool, start: String, end: String) -> (Vec<Entry>, Vec<(Server, String)>) {
    let now = fmt::now();
    let tasks: Vec<_> = servers.into_iter().map(|s| {
            let (start, end) = (start.clone(), end.clone());
            tokio::spawn(async move { (s.clone(), load_server(s, start, end, !monitored_only, now).await) })
        }).collect();
    let mut lists = vec![];
    let mut errors = vec![];
    for task in tasks {
        if let Ok((s, r)) = task.await {
            match r {
                Ok(l) => lists.push(l),
                Err(e) => errors.push((s, e)),
            }
        }
    }
    (merge(lists, from, to), errors.into_iter().map(|(s, e)| (s, crate::ui::util::humanize(&e))).collect())
}

// ---------------------------------------------------------------- the tab

#[derive(Clone, Copy, PartialEq)]
enum KindFilter {
    All,
    Movies,
    Series,
    Music,
}

impl KindFilter {
    fn of(s: &str) -> Self {
        match s {
            "MOVIES" => Self::Movies,
            "SERIES" => Self::Series,
            "MUSIC" => Self::Music,
            _ => Self::All,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::All => "ALL",
            Self::Movies => "MOVIES",
            Self::Series => "SERIES",
            Self::Music => "MUSIC",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::All => t("Both"),
            Self::Movies => t("Movies"),
            Self::Series => t("Series"),
            Self::Music => t("Music"),
        }
    }
    fn keeps(self, k: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Movies => k == Kind::Movie,
            Self::Series => k == Kind::Episode,
            Self::Music => k == Kind::Album,
        }
    }
}

struct State {
    agenda_start: i64,
    agenda_days: i64,
    month: (i64, i64),
    selected: i64,
    entries: Vec<Entry>,
    errors: Vec<(Server, String)>,
    loaded: bool,
    loading: bool,
    generation: u64,
}

struct Ui {
    win: Window,
    root: gtk::Box,
    content: gtk::Box,
    st: RefCell<State>,
}

fn media_servers() -> Vec<Server> {
    servers::all().into_iter().filter(|s| s.kind.is_media_arr()).collect()
}

/// The hidden server ids that still exist; if every server left is hidden, none are.
fn hidden(media: &[Server]) -> HashSet<String> {
    let h: HashSet<String> = prefs::load().calendar_hidden_servers.into_iter().filter(|id| media.iter().any(|s| &s.id == id)).collect();
    if media.iter().all(|s| h.contains(&s.id)) { HashSet::new() } else { h }
}

fn kind_filter(media: &[Server]) -> KindFilter {
    let k = KindFilter::of(&prefs::load().calendar_kind);
    if k == KindFilter::Music && !media.iter().any(|s| s.kind == ServiceType::Lidarr) { KindFilter::All } else { k }
}

pub fn tab(win: &Window, header: &adw::HeaderBar) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_vexpand(true);
    let td = today();
    let (y, m, _) = civil(td);
    let ui = Rc::new(Ui {
        win: win.clone(),
        root: root.clone(),
        content,
        st: RefCell::new(State { agenda_start: td, agenda_days: AGENDA_STEP, month: (y, m), selected: td, entries: vec![], errors: vec![], loaded: false, loading: false, generation: 0 }),
    });
    let u1 = ui.clone();
    let today_btn = w::icon_button("go-jump-symbolic", t("Today"), move |_| {
        {
            let mut s = u1.st.borrow_mut();
            let td = today();
            let (y, m, _) = civil(td);
            s.agenda_start = td;
            s.agenda_days = AGENDA_STEP;
            s.month = (y, m);
            s.selected = td;
        }
        reload(&u1);
    });
    let view_btn = gtk::Button::builder().css_classes(["flat"]).build();
    let set_view_icon = |b: &gtk::Button| {
        let month = prefs::load().calendar_month;
        b.set_icon_name(if month { "view-list-symbolic" } else { "x-office-calendar-symbolic" });
        b.set_tooltip_text(Some(if month { t("Show as agenda") } else { t("Show as month") }));
    };
    set_view_icon(&view_btn);
    let u2 = ui.clone();
    view_btn.connect_clicked(move |b| {
        prefs::update(|p| p.calendar_month = !p.calendar_month);
        set_view_icon(b);
        reload(&u2);
    });
    let u3 = ui.clone();
    let refresh = w::icon_button("view-refresh-symbolic", t("Refresh"), move |_| reload(&u3));
    header.pack_end(&refresh);
    header.pack_end(&view_btn);
    header.pack_end(&today_btn);
    let u4 = ui.clone();
    let btns = [today_btn, view_btn, refresh];
    let rebuild = move || {
        let any = !media_servers().is_empty();
        for b in &btns {
            b.set_visible(any);
        }
        build(&u4);
    };
    rebuild();
    servers::watch(&root, rebuild);
    // Loads again whenever the tab comes back on screen.
    let u5 = ui.clone();
    root.connect_map(move |_| {
        if u5.st.borrow().loaded {
            load_now(&u5);
        }
    });
    root.upcast()
}

/// Builds the whole tab: title, filters and the content area.
fn build(ui: &Rc<Ui>) {
    let root = &ui.root;
    while let Some(c) = root.first_child() {
        root.remove(&c);
        crate::ui::release::removed(&c);
    }
    let title = w::tab_title(t("Calendar"));
    root.append(&title);
    let media = media_servers();
    if media.is_empty() {
        let win = ui.win.clone();
        let e = w::empty_with_button(
            "x-office-calendar-symbolic",
            t("Nothing to show yet"),
            Some(crate::ui::you::no_servers().unwrap_or(t("Add Radarr, Sonarr or Lidarr to see upcoming movies, episodes and albums here."))),
            t("Add a server"),
            move || crate::ui::you::open(&win),
        );
        e.set_vexpand(true);
        e.set_margin_bottom(w::BOTTOM_CLEARANCE);
        root.append(&e);
        return;
    }
    root.remove(&title);
    let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
    head.append(&title);
    let has_lidarr = media.iter().any(|s| s.kind == ServiceType::Lidarr);
    let kind = kind_filter(&media);
    // Type chips ("Music" only with a Lidarr server), then Monitored only.
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let kinds: Vec<(KindFilter, String)> = [KindFilter::All, KindFilter::Movies, KindFilter::Series, KindFilter::Music].into_iter().filter(|k| *k != KindFilter::Music || has_lidarr).map(|k| (k, k.label().to_string())).collect();
    let u = ui.clone();
    let chips = w::chips(kinds, Some(kind), move |k| {
        prefs::update(|p| p.calendar_kind = k.name().into());
        show(&u);
    });
    chips.set_hexpand(true);
    row.append(&chips);
    head.append(&row);
    let mon = gtk::ToggleButton::builder().label(t("Monitored only")).active(prefs::load().calendar_monitored_only).build();
    let u = ui.clone();
    mon.connect_toggled(move |b| {
        let on = b.is_active();
        prefs::update(|p| p.calendar_monitored_only = on);
        load_now(&u);
    });
    if let Some(inner) = chips.child().and_then(|c| c.downcast::<gtk::Viewport>().ok()).and_then(|v| v.child()).and_downcast::<gtk::Box>() {
        inner.append(&mon);
    }
    // One chip per Radarr, Sonarr and Lidarr server when there's more than one: tap to leave it out.
    if media.len() > 1 {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        b.add_css_class("filter-chips");
        b.set_margin_start(14);
        b.set_margin_end(14);
        b.set_margin_bottom(6);
        let h = hidden(&media);
        let shown = media.iter().filter(|s| !h.contains(&s.id)).count();
        for s in &media {
            let visible = !h.contains(&s.id);
            let tb = gtk::ToggleButton::builder().label(s.display_name()).active(visible).sensitive(!(visible && shown == 1)).build();
            tb.set_tooltip_text(Some(&if visible {
                f("{a0} is shown. Tap to leave it out of the calendar", &[("a0", &s.display_name())])
            } else {
                f("{a0} is left out. Tap to show it in the calendar", &[("a0", &s.display_name())])
            }));
            let (id, u) = (s.id.clone(), ui.clone());
            tb.connect_toggled(move |_| {
                let media = media_servers();
                prefs::update(|p| {
                    let mut now: Vec<String> = p.calendar_hidden_servers.iter().filter(|x| media.iter().any(|s| &s.id == *x)).cloned().collect();
                    if let Some(i) = now.iter().position(|x| *x == id) {
                        now.remove(i);
                    } else {
                        now.push(id.clone());
                    }
                    p.calendar_hidden_servers = now;
                });
                build(&u);
            });
            b.append(&tb);
        }
        head.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).child(&b).build());
    }
    // The legend.
    let legend = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    legend.set_margin_start(18);
    legend.set_margin_top(4);
    legend.set_margin_bottom(6);
    for (s, l) in [(Status::Downloaded, t("Downloaded")), (Status::Missing, t("Missing")), (Status::Upcoming, t("Upcoming")), (Status::Unmonitored, t("Unmonitored"))] {
        let b = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        b.append(&w::dot(status_class(s)));
        b.append(&gtk::Label::builder().label(l).css_classes(["caption", "dim-label"]).build());
        legend.append(&b);
    }
    head.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).child(&legend).build());
    // (The content is taken along from page to page.)
    if ui.content.parent().is_some() {
        ui.content.unparent();
    }
    root.append(&crate::ui::fold::Fold::new(&head, &ui.content));
    load_now(ui);
}

/// The range on screen: the agenda window, or every day the month grid shows.
fn range(st: &State) -> (i64, i64) {
    if prefs::load().calendar_month {
        month_grid(st.month.0, st.month.1, first_weekday())
    } else {
        (st.agenda_start, today() + st.agenda_days)
    }
}

fn reload(ui: &Rc<Ui>) {
    if media_servers().is_empty() {
        return;
    }
    load_now(ui);
}

/// Loads the range on screen (keeping what's shown until the answer comes).
fn load_now(ui: &Rc<Ui>) {
    let media = media_servers();
    let h = hidden(&media);
    let visible: Vec<Server> = media.into_iter().filter(|s| !h.contains(&s.id)).collect();
    let (from, to, generation) = {
        let mut s = ui.st.borrow_mut();
        s.generation += 1;
        s.loading = true;
        let (a, b) = range(&s);
        (a, b, s.generation)
    };
    show(ui);
    let monitored = prefs::load().calendar_monitored_only;
    let (start, end) = request_window(from, to);
    let u = ui.clone();
    rt::spawn_local(async move {
        let (entries, errors) = rt::run(load(visible, from, to, monitored, start, end)).await;
        {
            let mut s = u.st.borrow_mut();
            if s.generation != generation {
                return;
            }
            s.entries = entries;
            s.errors = errors;
            s.loaded = true;
            s.loading = false;
        }
        show(&u);
    });
}

fn multi_server() -> bool {
    let m = media_servers();
    let n = |k| m.iter().filter(|s| s.kind == k).count();
    m.len() > 2 || n(ServiceType::Lidarr) > 1 || n(ServiceType::Radarr) > 1 || n(ServiceType::Sonarr) > 1
}

/// Fills the content area from the state.
fn show(ui: &Rc<Ui>) {
    let c = &ui.content;
    while let Some(x) = c.first_child() {
        c.remove(&x);
        crate::ui::release::removed(&x);
    }
    let media = media_servers();
    if media.is_empty() {
        return;
    }
    let st = ui.st.borrow();
    let kind = kind_filter(&media);
    let h = hidden(&media);
    let shown: Vec<&Entry> = st.entries.iter().filter(|e| !h.contains(&e.server.id) && kind.keeps(e.kind)).collect();
    let col = w::column();
    col.set_margin_bottom(w::BOTTOM_CLEARANCE);
    if !st.errors.is_empty() {
        let g = w::Group::new(None);
        for (s, e) in &st.errors {
            g.add(&w::row(&s.display_name(), Some(e), Some("dialog-warning-symbolic")));
        }
        col.append(&g.root);
    }
    let multi = multi_server();
    let td = today();
    if prefs::load().calendar_month {
        month_view(ui, &st, &shown, &col, td, multi);
    } else {
        agenda_view(ui, &st, &shown, &col, td, multi);
    }
    c.append(&w::scroll(&col));
}

fn day_title(text: &str, today: bool) -> gtk::Label {
    let l = gtk::Label::builder().label(text).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["heading"]).margin_start(18).margin_end(18).margin_top(14).margin_bottom(4).build();
    l.add_css_class(if today { "accent-text" } else { "dim-label" });
    l
}

fn agenda_view(ui: &Rc<Ui>, st: &State, shown: &[&Entry], col: &gtk::Box, td: i64, multi: bool) {
    let from = range(st).0;
    let earlier = gtk::Button::builder().child(&gtk::Label::builder().label(if from < td { t("Show a week earlier") } else { t("Show last week") }).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).build()).halign(gtk::Align::Center).margin_top(4).css_classes(["pill"]).build();
    let u = ui.clone();
    earlier.connect_clicked(move |_| {
        u.st.borrow_mut().agenda_start -= 7;
        load_now(&u);
    });
    col.append(&earlier);
    if !st.loaded {
        col.append(&w::loading());
        return;
    }
    let mut by_day: BTreeMap<i64, Vec<&Entry>> = BTreeMap::new();
    for e in shown {
        by_day.entry(e.day).or_default().push(e);
    }
    if by_day.is_empty() {
        col.append(&w::empty("x-office-calendar-symbolic", t("Nothing coming up"), Some(t("No movies or episodes in these weeks. Try showing more, or turn off Monitored only."))));
    }
    for (day, list) in by_day {
        col.append(&day_title(&day_header(day, td), day == td));
        let lb = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list", "group-body"]).build();
        for e in list {
            lb.append(&entry_row(&ui.win, e, multi));
        }
        col.append(&lb);
    }
    if st.loading {
        col.append(&w::loading());
    } else {
        let more = gtk::Button::builder().child(&gtk::Label::builder().label(t("Show the next four weeks")).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).build()).halign(gtk::Align::Center).margin_top(16).css_classes(["pill"]).build();
        let u = ui.clone();
        more.connect_clicked(move |_| {
            u.st.borrow_mut().agenda_days += AGENDA_STEP;
            load_now(&u);
        });
        col.append(&more);
    }
}

fn entry_row(win: &Window, e: &Entry, multi: bool) -> gtk::ListBoxRow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.set_margin_start(12);
    b.set_margin_end(12);
    b.set_margin_top(8);
    b.set_margin_bottom(8);
    let bar = gtk::Box::builder().css_classes(["cal-bar"]).width_request(4).build();
    let sc = status_class(e.status);
    if !sc.is_empty() {
        bar.add_css_class(sc);
    }
    b.append(&bar);
    let when = match e.kind {
        Kind::Episode => fmt::time(e.at),
        Kind::Album => t("Album").into(),
        Kind::Movie => match e.release {
            Some(Release::Cinema) => t("Cinema"),
            Some(Release::Physical) => t("Physical"),
            _ => t("Digital"),
        }
        .into(),
    };
    b.append(&gtk::Label::builder().label(when).xalign(0.0).width_chars(7).max_width_chars(9).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label", "numeric"]).build());
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_hexpand(true);
    let title = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let icon = gtk::Image::from_icon_name(match e.kind {
        Kind::Movie => "video-x-generic-symbolic",
        Kind::Album => "media-optical-cd-audio-symbolic",
        Kind::Episode => "tv-symbolic",
    });
    icon.add_css_class("dim-label");
    icon.set_pixel_size(14);
    title.append(&icon);
    title.append(&gtk::Label::builder().label(&e.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
    col.append(&title);
    let extra = [
        e.subtitle.clone(),
        (e.premiere && e.kind == Kind::Episode).then(|| t("Premiere").to_string()),
        e.finale.then(|| t("Finale").to_string()),
        multi.then(|| e.server.display_name()),
    ];
    if let Some(x) = join(&extra) {
        col.append(&gtk::Label::builder().label(x).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label"]).build());
    }
    b.append(&col);
    let (win, e) = (win.clone(), e.clone());
    crate::ui::music::tap_row(&b, move || match e.kind {
        Kind::Movie => {
            if let Some(id) = e.movie_id {
                crate::ui::movies::open_movie(&win, &e.server.id, id)
            }
        }
        Kind::Episode => {
            if let Some(id) = e.series_id {
                crate::ui::series::open_series(&win, &e.server.id, id)
            }
        }
        Kind::Album => {
            if let Some(id) = e.artist_id {
                crate::ui::music::open_artist(&win, &e.server.id, id)
            }
        }
    })
}

fn month_view(ui: &Rc<Ui>, st: &State, shown: &[&Entry], col: &gtk::Box, td: i64, multi: bool) {
    let (y, m) = st.month;
    let fw = first_weekday();
    let (start, _) = month_grid(y, m, fw);
    // Month name with previous and next.
    let nav = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    nav.set_margin_start(8);
    nav.set_margin_end(8);
    let u = ui.clone();
    nav.append(&w::icon_button("go-previous-symbolic", t("Previous month"), move |_| {
        {
            let mut s = u.st.borrow_mut();
            s.month = if s.month.1 == 1 { (s.month.0 - 1, 12) } else { (s.month.0, s.month.1 - 1) };
        }
        load_now(&u);
    }));
    let name = capitalise(&crate::i18n::format_date(&local_midnight(days(y, m, 1)), "%OB %Y"));
    nav.append(&gtk::Label::builder().label(name).hexpand(true).css_classes(["title-4"]).build());
    if st.loading {
        let sp = adw::Spinner::new();
        sp.set_size_request(18, 18);
        nav.append(&sp);
    }
    let u = ui.clone();
    nav.append(&w::icon_button("go-next-symbolic", t("Next month"), move |_| {
        {
            let mut s = u.st.borrow_mut();
            s.month = if s.month.1 == 12 { (s.month.0 + 1, 1) } else { (s.month.0, s.month.1 + 1) };
        }
        load_now(&u);
    }));
    col.append(&nav);
    let grid = gtk::Grid::builder().column_homogeneous(true).row_spacing(2).column_spacing(2).margin_start(12).margin_end(12).build();
    for i in 0..7 {
        // 1970-01-05 was a Monday.
        let wd = crate::i18n::format_date(&local_midnight(4 + (fw + i) % 7), "%a").chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        grid.attach(&gtk::Label::builder().label(wd).css_classes(["caption", "dim-label"]).build(), i as i32, 0, 1, 1);
    }
    let mut by_day: BTreeMap<i64, Vec<&Entry>> = BTreeMap::new();
    for e in shown {
        by_day.entry(e.day).or_default().push(e);
    }
    for week in 0..6 {
        for d in 0..7 {
            let day = start + week * 7 + d;
            let (_, dm, dd) = civil(day);
            let cell = gtk::Box::new(gtk::Orientation::Vertical, 3);
            cell.set_halign(gtk::Align::Center);
            cell.append(&gtk::Label::builder().label(dd.to_string()).css_classes(["numeric"]).build());
            let dots = gtk::Box::new(gtk::Orientation::Horizontal, 3);
            dots.set_halign(gtk::Align::Center);
            let list = by_day.get(&day).cloned().unwrap_or_default();
            for e in list.iter().take(3) {
                let dot = gtk::Box::builder().css_classes(["cal-dot"]).build();
                let sc = status_class(e.status);
                dot.add_css_class(if sc.is_empty() { "stopped" } else { sc });
                dots.append(&dot);
            }
            cell.append(&dots);
            if list.len() > 3 {
                cell.append(&gtk::Label::builder().label(format!("+{}", list.len() - 3)).css_classes(["caption", "dim-label"]).build());
            }
            let btn = gtk::Button::builder().child(&cell).css_classes(["flat", "calendar-day"]).build();
            if dm != m {
                btn.add_css_class("other-month");
            }
            if day == td {
                btn.add_css_class("today");
            }
            if day == st.selected {
                btn.add_css_class("selected");
            }
            let u = ui.clone();
            btn.connect_clicked(move |_| {
                u.st.borrow_mut().selected = day;
                show(&u);
            });
            grid.attach(&btn, d as i32, (week + 1) as i32, 1, 1);
        }
    }
    col.append(&grid);
    col.append(&day_title(&day_header(st.selected, td), false));
    let list = by_day.get(&st.selected).cloned().unwrap_or_default();
    if list.is_empty() {
        let l = w::text(t("Nothing on this day"), &["dim-label"]);
        l.set_margin_start(18);
        l.set_margin_top(6);
        col.append(&l);
    } else {
        let lb = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list", "group-body"]).build();
        for e in list {
            lb.append(&entry_row(&ui.win, e, multi));
        }
        col.append(&lb);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trip() {
        for d in [-1000, 0, 19_000, 20_574] {
            let (y, m, dd) = civil(d);
            assert_eq!(days(y, m, dd), d);
        }
        assert_eq!(weekday(days(2026, 11, 16)), 0);
    }

    #[test]
    fn month_grid_starts_on_the_chosen_weekday() {
        assert_eq!(month_grid(2026, 11, 0), (days(2026, 10, 26), days(2026, 12, 6)));
        assert_eq!(month_grid(2026, 11, 6).0, days(2026, 11, 1));
        assert_eq!(month_grid(2027, 2, 0).0, days(2027, 2, 1));
    }

    #[test]
    fn whole_day_release_dates_stay_on_their_date() {
        assert_eq!(release_day(fmt::instant(Some("2026-12-18T00:00:00Z")).unwrap()), days(2026, 12, 18));
    }
}
