// SPDX-License-Identifier: GPL-3.0-only
//! Activity tab (ActivityScreen.kt, ActivityModel.kt): the Radarr, Sonarr and Lidarr queues (live
//! while the Queue segment is shown), qBittorrent torrents with speeds and limits, and history,
//! merged across every server. A server that fails only adds an error card; the others keep working.

mod add;
mod history;
mod import;
mod limits;
mod live;
mod queue;
mod torrent;
mod torrents;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::glib;

use crate::api::Api;
use crate::api::arr::{self, HistoryItem, QueueItem};
use crate::api::qbit::{self, SyncState, Torrent, Transfer};
use crate::data::servers::{self, Server, ServiceType};
use crate::i18n::{f, t};
use crate::rt::{self, TaskGuard};
use crate::ui::widgets::{self as w, Group};
use crate::ui::window::Window;

const PAGE: i64 = 50;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Seg {
    Queue,
    Torrents,
    History,
}

/// Everything on the tab; lives as long as the tab's widgets.
pub(crate) struct Model {
    win: Window,
    arr_servers: Vec<Server>,
    qbit_servers: Vec<Server>,
    seg: Cell<Seg>,
    // Queue
    queue: RefCell<Vec<QueueItem>>,
    queue_errors: RefCell<Vec<(Server, String)>>,
    queue_loaded: Cell<bool>,
    queue_busy: Cell<bool>,
    queue_dirty: Cell<bool>,
    queue_at: Cell<i64>,
    live: Arc<live::Live>,
    live_guard: RefCell<Option<TaskGuard>>,
    // Torrents
    sync: RefCell<HashMap<String, SyncState>>,
    torrents: RefCell<Vec<Torrent>>,
    torrent_errors: RefCell<Vec<(Server, String)>>,
    torrents_loaded: Cell<bool>,
    torrents_busy: Cell<bool>,
    torrents_at: Cell<i64>,
    transfer: RefCell<Option<Transfer>>,
    categories: RefCell<HashMap<String, Vec<String>>>,
    torrent_filter: Cell<usize>,
    // History
    history: RefCell<Vec<HistoryItem>>,
    history_errors: RefCell<Vec<(Server, String)>>,
    history_pages: RefCell<HashMap<String, i64>>,
    history_totals: RefCell<HashMap<String, i64>>,
    history_loading: Cell<bool>,
    history_loaded: Cell<bool>,
    history_end: Cell<bool>,
    history_filter: Cell<usize>,
    // Widgets
    body: gtk::Box,
    hero: gtk::Box,
    ring: crate::ui::ring::RingHero,
    segs: RefCell<Vec<(Seg, gtk::ToggleButton)>>,
    add_button: gtk::Button,
    alt_button: gtk::Button,
    limits_button: gtk::Button,
    tick: RefCell<Option<glib::SourceId>>,
    /// Since when a finger is on the list (0: none), and whether new figures wait for it to lift.
    touched_at: Cell<i64>,
    render_late: Cell<bool>,
}

fn now_ms() -> i64 {
    glib::monotonic_time() / 1000
}

/// One card per server that couldn't be reached (ServerErrorCard).
fn errors_group(errors: &[(Server, String)]) -> Option<Group> {
    if errors.is_empty() {
        return None;
    }
    let g = Group::new(None);
    for (s, e) in errors {
        let r = w::row(&s.display_name(), Some(e), Some("network-offline-symbolic"));
        r.add_suffix(&w::dot("error"));
        g.add(&r);
    }
    Some(g)
}

impl Model {
    fn has_arr(&self) -> bool {
        !self.arr_servers.is_empty()
    }
    fn has_qbit(&self) -> bool {
        !self.qbit_servers.is_empty()
    }

    // ------------------------------------------------------------ loading

    fn refresh_queue(self: &Rc<Self>) {
        if self.queue_busy.replace(true) {
            self.queue_dirty.set(true);
            return;
        }
        self.queue_dirty.set(false);
        self.queue_at.set(now_ms());
        let list = self.arr_servers.clone();
        let me = self.clone();
        rt::spawn_local(async move {
            let results = rt::run(async move { futures_util::future::join_all(list.into_iter().map(|s| async move { (s.clone(), arr::queue(&Api::new(&s)).await) })).await }).await;
            let mut items = vec![];
            let mut errors = vec![];
            for (s, r) in results {
                match r {
                    Ok(v) => items.extend(v),
                    Err(e) => errors.push((s, crate::ui::util::humanize(&e))),
                }
            }
            items.sort_by(|a, b| {
                b.has_warning()
                    .cmp(&a.has_warning())
                    .then(a.eta_seconds.unwrap_or(i64::MAX).cmp(&b.eta_seconds.unwrap_or(i64::MAX)))
                    .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            });
            me.queue.replace(items);
            me.queue_errors.replace(errors);
            me.queue_loaded.set(true);
            me.queue_busy.set(false);
            me.render();
        });
    }

    fn refresh_torrents(self: &Rc<Self>) {
        if self.torrents_busy.replace(true) {
            return;
        }
        self.torrents_at.set(now_ms());
        let list = self.qbit_servers.clone();
        let states: Vec<(Server, SyncState)> = list.iter().map(|s| (s.clone(), self.sync.borrow().get(&(s.id.clone() + &s.url)).cloned().unwrap_or_default())).collect();
        let me = self.clone();
        rt::spawn_local(async move {
            let results = rt::run(async move {
                futures_util::future::join_all(states.into_iter().map(|(s, mut st)| async move {
                    let r = qbit::sync(&Api::new(&s), &mut st).await;
                    (s, st, r)
                }))
                .await
            })
            .await;
            let (mut all, mut transfers, mut errors, mut cats) = (vec![], vec![], vec![], HashMap::new());
            for (s, st, r) in results {
                match r {
                    Ok(()) => {
                        all.extend(qbit::torrents(&s, &st));
                        transfers.push(qbit::transfer(&st));
                        cats.insert(s.id.clone(), st.categories.iter().cloned().collect::<Vec<_>>());
                        me.sync.borrow_mut().insert(s.id.clone() + &s.url, st);
                    }
                    Err(e) => errors.push((s, crate::ui::util::humanize(&e))),
                }
            }
            all.sort_by(|a, b| b.added_on.cmp(&a.added_on).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
            me.torrents.replace(all);
            me.transfer.replace((!transfers.is_empty()).then(|| Transfer {
                dl_speed: transfers.iter().map(|t| t.dl_speed).sum(),
                up_speed: transfers.iter().map(|t| t.up_speed).sum(),
                alt_speed: transfers.iter().any(|t| t.alt_speed),
                free_space: transfers.iter().filter_map(|t| t.free_space).min(),
            }));
            me.categories.replace(cats);
            me.torrent_errors.replace(errors);
            me.torrents_loaded.set(true);
            me.torrents_busy.set(false);
            me.render();
        });
    }

    /// `reset` starts again from the newest events; otherwise loads the next page from every server.
    fn load_history(self: &Rc<Self>, reset: bool) {
        if self.history_loading.replace(true) {
            return;
        }
        if reset {
            self.history_pages.borrow_mut().clear();
            self.history_totals.borrow_mut().clear();
            self.history.borrow_mut().clear();
        }
        let pages = self.history_pages.borrow().clone();
        let totals = self.history_totals.borrow().clone();
        let list: Vec<(Server, i64)> = self
            .arr_servers
            .iter()
            .filter(|s| totals.get(&s.id).is_none_or(|t| pages.get(&s.id).copied().unwrap_or(0) * PAGE < *t))
            .map(|s| (s.clone(), pages.get(&s.id).copied().unwrap_or(0) + 1))
            .collect();
        self.render();
        let me = self.clone();
        rt::spawn_local(async move {
            let results = rt::run(async move { futures_util::future::join_all(list.into_iter().map(|(s, p)| async move { (s.clone(), arr::history(&Api::new(&s), p, PAGE).await) })).await }).await;
            let mut errors = vec![];
            for (s, r) in results {
                match r {
                    Ok((items, total)) => {
                        *me.history_pages.borrow_mut().entry(s.id.clone()).or_insert(0) += 1;
                        me.history_totals.borrow_mut().insert(s.id.clone(), total);
                        me.history.borrow_mut().extend(items);
                    }
                    Err(e) => errors.push((s, crate::ui::util::humanize(&e))),
                }
            }
            {
                let mut h = me.history.borrow_mut();
                let mut seen = std::collections::HashSet::new();
                h.retain(|x| seen.insert(x.key()));
                h.sort_by(|a, b| b.date.cmp(&a.date));
            }
            let (pages, totals) = (me.history_pages.borrow().clone(), me.history_totals.borrow().clone());
            me.history_end.set(me.arr_servers.iter().all(|s| totals.get(&s.id).copied().unwrap_or(0) <= pages.get(&s.id).copied().unwrap_or(0) * PAGE));
            me.history_errors.replace(errors);
            me.history_loaded.set(true);
            me.history_loading.set(false);
            me.render();
        });
    }

    /// Turns alternative speed limits on (or off) everywhere, based on the combined state.
    fn toggle_alt(self: &Rc<Self>) {
        let target = !self.transfer.borrow().as_ref().is_some_and(|t| t.alt_speed);
        let current: Vec<(Server, bool)> = self
            .qbit_servers
            .iter()
            .map(|s| (s.clone(), self.sync.borrow().get(&(s.id.clone() + &s.url)).map(|st| qbit::transfer(st).alt_speed).unwrap_or(false)))
            .collect();
        let me = self.clone();
        w::spawn(
            &self.win,
            async move {
                for (s, cur) in current {
                    if cur != target {
                        qbit::toggle_alt_speed(&Api::new(&s)).await?;
                    }
                }
                Ok(())
            },
            move |_| {
                me.win.toast(if target { t("Alternative speed limits on") } else { t("Alternative speed limits off") });
                me.refresh_torrents();
            },
        );
    }

    /// Follows the finger on the list, so [render] can wait for it.
    fn watch_touch(self: &Rc<Self>) {
        let c = gtk::EventControllerLegacy::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        let me = Rc::downgrade(self);
        c.connect_event(move |_, e| {
            use gtk::gdk::EventType as T;
            let Some(m) = me.upgrade() else { return glib::Propagation::Proceed };
            match e.event_type() {
                T::TouchBegin | T::ButtonPress => m.touched_at.set(now_ms()),
                T::TouchEnd | T::TouchCancel | T::ButtonRelease => {
                    m.touched_at.set(0);
                    if m.render_late.replace(false) {
                        // After the row has seen the end of the tap too.
                        let me = Rc::downgrade(&m);
                        glib::timeout_add_local_once(std::time::Duration::from_millis(60), move || {
                            if let Some(m) = me.upgrade() {
                                m.render();
                            }
                        });
                    }
                }
                _ => {}
            }
            glib::Propagation::Proceed
        });
        self.body.add_controller(c);
    }

    // ------------------------------------------------------------ polling

    /// Once a second while the tab is on screen: torrents every 2 s (5 s on the other segments; qBittorrent
    /// can't say when something changed), the queue every 5 s, or only when a server says it changed while
    /// every server is connected live (and every two minutes in case a message was missed).
    fn on_tick(self: &Rc<Self>) {
        let now = now_ms();
        let seg = self.seg.get();
        if self.has_qbit() && now - self.torrents_at.get() >= if seg == Seg::Torrents { 2_000 } else { 5_000 } {
            self.refresh_torrents();
        }
        if seg == Seg::Queue && self.has_arr() {
            let interval = if self.all_live() { 120_000 } else { 5_000 };
            if self.queue_dirty.get() || now - self.queue_at.get() >= interval {
                self.refresh_queue();
            }
        }
    }

    fn all_live(&self) -> bool {
        let c = self.live.connected.lock().map(|c| c.clone()).unwrap_or_default();
        !self.arr_servers.is_empty() && self.arr_servers.iter().all(|s| c.contains(&s.id))
    }

    fn start(self: &Rc<Self>) {
        self.stop();
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local(1, move || match weak.upgrade() {
            Some(m) => {
                m.on_tick();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        self.tick.replace(Some(id));
        self.update_live();
        self.on_tick();
        if self.seg.get() == Seg::History && !self.history_loaded.get() {
            self.load_history(true);
        }
    }

    fn stop(&self) {
        if let Some(id) = self.tick.take() {
            id.remove();
        }
        self.live_guard.replace(None);
        if let Ok(mut c) = self.live.connected.lock() {
            c.clear();
        }
    }

    /// The live connection only lives while the Queue segment is on screen.
    fn update_live(self: &Rc<Self>) {
        let wanted = self.seg.get() == Seg::Queue && self.has_arr() && self.tick.borrow().is_some();
        if !wanted {
            self.live_guard.replace(None);
            if let Ok(mut c) = self.live.connected.lock() {
                c.clear();
            }
            return;
        }
        if self.live_guard.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let g = live::run(self.arr_servers.clone(), self.live.clone(), move |id| {
            if let Some(m) = weak.upgrade() {
                if id.is_empty() {
                    m.render();
                } else {
                    // Servers often send a few messages in a row: the next tick fetches once for the lot.
                    m.queue_dirty.set(true);
                }
            }
        });
        self.live_guard.replace(Some(g));
    }

    fn select(self: &Rc<Self>, seg: Seg) {
        self.seg.set(seg);
        self.update_live();
        match seg {
            Seg::Queue => self.refresh_queue(),
            Seg::Torrents => self.refresh_torrents(),
            Seg::History if !self.history_loaded.get() => self.load_history(true),
            Seg::History => {}
        }
        self.render();
    }

    // ------------------------------------------------------------ drawing

    fn render(self: &Rc<Self>) {
        let seg = self.seg.get();
        for (s, b) in self.segs.borrow().iter() {
            let base = match s {
                Seg::Queue => t("Queue"),
                Seg::Torrents => t("Torrents"),
                Seg::History => t("History"),
            };
            let count = match s {
                Seg::Queue if self.queue_loaded.get() => self.queue.borrow().len(),
                Seg::Torrents if self.torrents_loaded.get() => self.torrents.borrow().len(),
                _ => 0,
            };
            b.set_label(&if count > 0 { f("{a0} {a1}", &[("a0", &base), ("a1", &count)]) } else { base.to_string() });
            if b.is_active() != (*s == seg) {
                b.set_active(*s == seg);
            }
        }
        self.add_button.set_visible(seg == Seg::Torrents);
        let tr = self.transfer.borrow().clone();
        self.alt_button.set_visible(self.has_qbit() && tr.is_some());
        let alt = tr.as_ref().is_some_and(|t| t.alt_speed);
        self.alt_button.set_tooltip_text(Some(if alt { t("Turn off alternative speed limits") } else { t("Turn on alternative speed limits") }));
        if alt {
            self.alt_button.add_css_class("accent-text");
        } else {
            self.alt_button.remove_css_class("accent-text");
        }
        self.limits_button.set_visible(self.has_qbit());
        self.render_hero(tr);
        // The list is made anew with every answer (every 2 s for torrents): not under a finger, or the
        // tap is lost with the row it was on. (After 10 s it is, should the end of a touch be missed.)
        if self.touched_at.get() > 0 && now_ms() - self.touched_at.get() < 10_000 {
            self.render_late.set(true);
            return;
        }
        w::let_go(&self.body);
        while let Some(c) = self.body.first_child() {
            self.body.remove(&c);
            crate::ui::release::removed(&c);
        }
        match seg {
            Seg::Queue => queue::render(self),
            Seg::Torrents => torrents::render(self),
            Seg::History => history::render(self),
        }
    }

    /// Combined qBittorrent speeds as the Pulse ring (ActivityScreen SpeedStrip): the download speed
    /// inside one ring, lit while something downloads, with the upload speed and free space under it,
    /// plus a note when alternative limits are on. Tapping it opens the speed limits.
    fn render_hero(&self, tr: Option<Transfer>) {
        let Some(tr) = tr else {
            self.hero.set_visible(false);
            return;
        };
        self.hero.set_visible(true);
        let dl = crate::fmt::speed(tr.dl_speed);
        let (num, unit) = dl.rsplit_once(' ').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((dl.clone(), String::new()));
        let mut line = vec![format!("{} {}", t("Upload speed"), crate::fmt::speed(tr.up_speed).replace('/', "/\u{2060}"))];
        if let Some(free) = tr.free_space {
            line.push(f("{a0} free", &[("a0", &crate::fmt::bytes(free))]));
        }
        let unit = (!unit.is_empty()).then(|| format!(" {unit}"));
        self.ring.set(
            &num,
            unit.as_deref(),
            t("Download speed"),
            if tr.dl_speed > 0 { 1.0 } else { 0.0 },
            Some(&line.join(", ")),
            tr.alt_speed.then(|| t("Alternative limits on")),
        );
    }
}

/// A bottom sheet with a title and a scrolled body (CtrlSheet).
pub(crate) fn sheet(win: &Window, title: &str, body: &impl IsA<gtk::Widget>) -> adw::Dialog {
    let d = adw::Dialog::builder().title(title).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(640).child(body).build();
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    crate::ui::sheet::follow(&d, 440);
    crate::ui::says::says(&d);
    d.present(Some(win.widget()));
    d
}

/// A padded vertical box for a sheet's content.
pub(crate) fn sheet_box() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.set_margin_start(18);
    b.set_margin_end(18);
    b.set_margin_bottom(18);
    b
}

/// A label / value line in a sheet (Detail).
pub(crate) fn detail(label: &str, value: &str) -> gtk::Box {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    r.append(&gtk::Label::builder().label(label).xalign(0.0).css_classes(["dim-label"]).width_chars(13).max_width_chars(13).wrap(true).valign(gtk::Align::Start).build());
    r.append(&gtk::Label::builder().label(value).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).hexpand(true).build());
    crate::ui::widgets::beside_or_under(&r);
    r
}

/// What a failed "Add" says: as qBittorrent means it (409: nothing added; 415: not a torrent) or in the usual words.
pub(crate) fn add_error(e: &anyhow::Error) -> String {
    if qbit::is_conflict(e) {
        return t("qBittorrent added nothing. Either it has this torrent already, or this isn't a torrent.").into();
    }
    if e.downcast_ref::<crate::api::ApiError>().is_some_and(|a| a.status == 415) {
        return t("qBittorrent didn't accept this as a torrent.").into();
    }
    crate::ui::util::humanize(e)
}

/// Not while the page is being shown or measured.
fn later(put: &Rc<impl Fn(&gtk::gdk::Surface) + 'static>, s: &gtk::gdk::Surface) {
    let (put, s) = (put.clone(), s.clone());
    glib::idle_add_local_once(move || put(&s));
}

/// With the phone on its side the ring and the chips scroll with the page: above it they are higher than the screen.
fn scrolls_when_sideways(page: &gtk::Box, rolling: &gtk::Box, top: Vec<gtk::Widget>) {
    let Some(title) = page.first_child() else { return };
    let put = {
        let (page, rolling) = (page.downgrade(), rolling.downgrade());
        move |s: &gtk::gdk::Surface| {
            let (Some(page), Some(rolling)) = (page.upgrade(), rolling.upgrade()) else { return };
            let to = if s.width() > s.height() { &rolling } else { &page };
            if s.width() <= 0 || top[0].parent().as_ref() == Some(to.upcast_ref()) {
                return;
            }
            // (An empty list's page scrolls by itself: here it gets its whole height, or a strip of it is all there is to see.)
            if let Some(v) = rolling.ancestor(gtk::Viewport::static_type()).and_downcast::<gtk::Viewport>() {
                v.set_vscroll_policy(if to == &rolling { gtk::ScrollablePolicy::Natural } else { gtk::ScrollablePolicy::Minimum });
            }
            let mut after = (to == &page).then(|| title.clone());
            for w in &top {
                if let Some(b) = w.parent().and_downcast::<gtk::Box>() {
                    b.remove(w);
                }
                to.insert_child_after(w, after.as_ref());
                after = Some(w.clone());
            }
        }
    };
    let put = Rc::new(put);
    let turns: Rc<RefCell<Vec<(gtk::gdk::Surface, glib::SignalHandlerId)>>> = Rc::default();
    let t2 = turns.clone();
    page.connect_map(move |p| {
        let Some(s) = p.native().and_then(|n| n.surface()) else { return };
        later(&put, &s);
        let (p1, p2) = (put.clone(), put.clone());
        let ids = [s.connect_width_notify(move |s| later(&p1, s)), s.connect_height_notify(move |s| later(&p2, s))];
        t2.borrow_mut().extend(ids.map(|i| (s.clone(), i)));
    });
    page.connect_unmap(move |_| {
        for (s, id) in turns.take() {
            s.disconnect(id);
        }
    });
}

fn build(win: &Window, header: &adw::HeaderBar, holder: &gtk::Box) -> Option<Rc<Model>> {
    let all = servers::all();
    let arr_servers: Vec<Server> = all.iter().filter(|s| s.kind.is_media_arr()).cloned().collect();
    let qbit_servers: Vec<Server> = all.iter().filter(|s| s.kind == ServiceType::Qbittorrent).cloned().collect();
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    page.append(&w::tab_title(t("Activity")));
    holder.append(&page);
    if arr_servers.is_empty() && qbit_servers.is_empty() {
        let wn = win.clone();
        let e = w::empty_with_button(
            "folder-download-symbolic",
            t("No downloads to show"),
            Some(crate::ui::you::no_servers().unwrap_or(t("Add Radarr, Sonarr, Lidarr or qBittorrent to see your queue and torrents here."))),
            t("Add a server"),
            move || crate::ui::you::open(&wn),
        );
        e.set_vexpand(true);
        e.set_margin_bottom(w::BOTTOM_CLEARANCE);
        page.append(&e);
        return None;
    }
    let mut segs = vec![];
    if !arr_servers.is_empty() {
        segs.push(Seg::Queue);
    }
    if !qbit_servers.is_empty() {
        segs.push(Seg::Torrents);
    }
    if !arr_servers.is_empty() {
        segs.push(Seg::History);
    }
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_bottom(w::BOTTOM_CLEARANCE + 12);
    let hero = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["hero"]).margin_start(20).margin_end(20).margin_bottom(6).visible(false).build();
    let ring = crate::ui::ring::RingHero::new();
    hero.append(&ring.root);
    let add_button = w::icon_button("list-add-symbolic", t("Add torrent"), |_| {});
    let alt_button = w::icon_button("media-seek-forward-symbolic", t("Turn on alternative speed limits"), |_| {});
    let limits_button = w::icon_button("preferences-other-symbolic", t("Global speed limits"), |_| {});
    for b in [&add_button, &alt_button, &limits_button] {
        b.set_visible(false);
        header.pack_end(b);
    }
    let m = Rc::new(Model {
        win: win.clone(),
        arr_servers,
        qbit_servers,
        seg: Cell::new(segs[0]),
        queue: RefCell::default(),
        queue_errors: RefCell::default(),
        queue_loaded: Cell::new(false),
        queue_busy: Cell::new(false),
        queue_dirty: Cell::new(false),
        queue_at: Cell::new(0),
        live: Arc::new(live::Live::default()),
        live_guard: RefCell::new(None),
        sync: RefCell::default(),
        torrents: RefCell::default(),
        torrent_errors: RefCell::default(),
        torrents_loaded: Cell::new(false),
        torrents_busy: Cell::new(false),
        torrents_at: Cell::new(0),
        transfer: RefCell::new(None),
        categories: RefCell::default(),
        torrent_filter: Cell::new(0),
        history: RefCell::default(),
        history_errors: RefCell::default(),
        history_pages: RefCell::default(),
        history_totals: RefCell::default(),
        history_loading: Cell::new(false),
        history_loaded: Cell::new(false),
        history_end: Cell::new(false),
        history_filter: Cell::new(0),
        body: body.clone(),
        hero: hero.clone(),
        ring,
        segs: RefCell::new(vec![]),
        add_button: add_button.clone(),
        alt_button: alt_button.clone(),
        limits_button: limits_button.clone(),
        tick: RefCell::new(None),
        touched_at: Cell::new(0),
        render_late: Cell::new(false),
    });
    m.watch_touch();
    let wn = win.clone();
    add_button.connect_clicked(move |_| open_add_torrent(&wn, None, None));
    let weak = Rc::downgrade(&m);
    alt_button.connect_clicked(move |_| {
        if let Some(m) = weak.upgrade() {
            m.toggle_alt();
        }
    });
    let open_limits = {
        let weak = Rc::downgrade(&m);
        move || {
            if let Some(m) = weak.upgrade() {
                let m2 = m.clone();
                limits::open(&m.win, m.qbit_servers.clone(), Rc::new(move || m2.refresh_torrents()));
            }
        }
    };
    let ol = open_limits.clone();
    limits_button.connect_clicked(move |_| ol());
    let click = gtk::GestureClick::new();
    click.connect_released(move |_, _, _, _| open_limits());
    hero.add_controller(click);
    page.append(&hero);
    let mut top: Vec<gtk::Widget> = vec![hero.clone().upcast()];
    if segs.len() > 1 {
        // Each part as wide as its name needs, the rest shared out: equal widths cut "File d'attente" and
        // "Warteschlange" short although the row had room.
        let row = gtk::Box::builder().css_classes(["linked", "tight"]).homogeneous(false).margin_start(12).margin_end(12).margin_top(6).margin_bottom(8).build();
        let mut first: Option<gtk::ToggleButton> = None;
        let mut list = vec![];
        for s in segs {
            let b = gtk::ToggleButton::new();
            b.set_hexpand(true);
            if let Some(f) = &first {
                b.set_group(Some(f));
            } else {
                first = Some(b.clone());
            }
            let weak = Rc::downgrade(&m);
            b.connect_toggled(move |b| {
                if let (true, Some(m)) = (b.is_active(), weak.upgrade()) {
                    if m.seg.get() != s {
                        m.select(s);
                    }
                }
            });
            row.append(&b);
            list.push((s, b));
        }
        m.segs.replace(list);
        // (Not shortened in large text: the row scrolls sideways then, as on a torrent's page.)
        let row = w::sideways(&row);
        page.append(&row);
        top.push(row.upcast());
    }
    let rolling = gtk::Box::new(gtk::Orientation::Vertical, 0);
    rolling.append(&body);
    page.append(&w::scroll(&rolling));
    scrolls_when_sideways(&page, &rolling, top);
    let weak = Rc::downgrade(&m);
    holder.connect_map(move |_| {
        if let Some(m) = weak.upgrade() {
            m.start();
        }
    });
    let weak = Rc::downgrade(&m);
    holder.connect_unmap(move |_| {
        if let Some(m) = weak.upgrade() {
            m.stop();
        }
    });
    m.render();
    Some(m)
}

pub fn tab(win: &Window, header: &adw::HeaderBar) -> gtk::Widget {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let model: Rc<RefCell<Option<Rc<Model>>>> = Rc::new(RefCell::new(build(win, header, &holder)));
    let (wn, h, hd) = (win.clone(), holder.clone(), header.clone());
    servers::watch(&holder, move || {
        if let Some(m) = model.borrow_mut().take() {
            m.stop();
            for b in [&m.add_button, &m.alt_button, &m.limits_button] {
                hd.remove(b);
            }
        }
        while let Some(c) = h.first_child() {
            h.remove(&c);
            crate::ui::release::removed(&c);
        }
        // Signal handlers from the old model are on the holder: a fresh holder child keeps them harmless
        // (they only reach the old model through a weak reference).
        let m = build(&wn, &hd, &h);
        if let (Some(m), true) = (&m, h.is_mapped()) {
            m.start();
        }
        model.replace(m);
    });
    holder.upcast()
}

pub fn open_add_torrent(win: &Window, link: Option<String>, file: Option<std::path::PathBuf>) {
    add::open(win, link, file);
}

pub fn open_torrent(win: &Window, server_id: &str, hash: &str) {
    torrent::open(win, server_id, hash);
}

pub fn open_manual_import(win: &Window, server_id: &str, download_id: &str, title: &str) {
    import::open(win, server_id, download_id, title);
}

/// Calls `f` when the widget is tapped.
pub(crate) fn on_tap(widget: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let click = gtk::GestureClick::new();
    click.connect_released(move |g, n, _, _| {
        if n == 1 {
            g.set_state(gtk::EventSequenceState::Claimed);
            f();
        }
    });
    widget.add_controller(click);
}

/// Calls `f` on a long press (and a right click).
pub(crate) fn on_long_press(widget: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let f = Rc::new(f);
    let lp = gtk::GestureLongPress::new();
    let f2 = f.clone();
    lp.connect_pressed(move |g, _, _| {
        crate::haptic::haptic(crate::app_id(), crate::haptic::FIRM);
        g.set_state(gtk::EventSequenceState::Claimed);
        f2();
    });
    widget.add_controller(lp);
    let rc = gtk::GestureClick::builder().button(3).build();
    rc.connect_released(move |_, _, _, _| f());
    widget.add_controller(rc);
}
