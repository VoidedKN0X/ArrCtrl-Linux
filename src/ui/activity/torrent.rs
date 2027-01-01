// SPDX-License-Identifier: GPL-3.0-only
//! One torrent (TorrentScreen.kt): progress, speeds, and Info, Files, Trackers and Peers, refreshed every
//! two seconds while on screen; start/stop, delete and every other action from the header.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use super::torrents::{actions_sheet, delete, run, speeds_line, state_text};
use super::{detail, on_tap};
use crate::api::Api;
use crate::api::qbit::{self, Peer, Torrent, TorrentFile, TorrentProperties, Tracker};
use crate::data::servers;
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets::{self as w, Group};
use crate::ui::window::Window;

#[derive(Default)]
struct Data {
    torrent: Option<Torrent>,
    gone: bool,
    error: Option<String>,
    props: Option<TorrentProperties>,
    files: Option<Vec<TorrentFile>>,
    trackers: Option<Vec<Tracker>>,
    peers: Option<Vec<Peer>>,
}

struct Page {
    win: Window,
    api: Api,
    hash: String,
    tab: Cell<usize>,
    data: RefCell<Data>,
    categories: RefCell<Vec<String>>,
    busy: Cell<bool>,
    head: gtk::Box,
    body: gtk::Box,
    title: adw::NavigationPage,
    toggle: gtk::Button,
    actions: gtk::Box,
    tabs: RefCell<Vec<gtk::ToggleButton>>,
}

fn priority_label(p: i64) -> &'static str {
    match p {
        0 => t("Don't download"),
        6 => t("High"),
        7 => t("Maximum"),
        _ => t("Normal"),
    }
}

impl Page {
    fn refresh(self: &Rc<Self>) {
        if self.busy.replace(true) {
            return;
        }
        let (api, hash, tab) = (self.api.clone(), self.hash.clone(), self.tab.get());
        let me = self.clone();
        rt::spawn_local(async move {
            let r = rt::run(async move {
                let tr = qbit::info(&api, &hash).await?;
                let mut d = Data { gone: tr.is_none(), torrent: tr, ..Default::default() };
                match tab {
                    0 => d.props = Some(qbit::properties(&api, &hash).await?),
                    1 => d.files = Some(qbit::files(&api, &hash).await?),
                    2 => d.trackers = Some(qbit::trackers(&api, &hash).await?),
                    _ => d.peers = Some(qbit::peers(&api, &hash).await?),
                }
                Ok::<_, anyhow::Error>(d)
            })
            .await;
            // (The rows are made anew: not under a finger, or its tap is lost.)
            rt::not_mid_tap().await;
            me.busy.set(false);
            {
                let mut cur = me.data.borrow_mut();
                match r {
                    Ok(d) => {
                        cur.gone = d.gone;
                        cur.error = None;
                        if d.torrent.is_some() {
                            cur.torrent = d.torrent;
                        }
                        cur.props = d.props.or(cur.props.take());
                        cur.files = d.files.or(cur.files.take());
                        cur.trackers = d.trackers.or(cur.trackers.take());
                        cur.peers = d.peers.or(cur.peers.take());
                    }
                    Err(e) => cur.error = Some(crate::ui::util::humanize(&e)),
                }
            }
            me.render();
        });
    }

    fn changed(self: &Rc<Self>) -> Rc<dyn Fn()> {
        let me = self.clone();
        Rc::new(move || me.refresh())
    }

    fn render(self: &Rc<Self>) {
        for c in [&self.head, &self.body] {
            w::let_go(c);
            while let Some(x) = c.first_child() {
                c.remove(&x);
                crate::ui::release::removed(&x);
            }
        }
        let d = self.data.borrow();
        if d.gone {
            self.actions.set_visible(false);
            self.body.append(&w::empty("dialog-error-symbolic", t("This torrent is no longer in qBittorrent."), None));
            return;
        }
        let Some(tr) = d.torrent.clone() else {
            match &d.error {
                Some(e) => self.body.append(&w::empty("dialog-error-symbolic", e, None)),
                None => self.body.append(&w::loading()),
            }
            return;
        };
        self.actions.set_visible(true);
        self.title.set_title(&tr.name);
        let stopped = tr.kind().is_stopped();
        self.toggle.set_icon_name(if stopped { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" });
        self.toggle.set_tooltip_text(Some(if stopped { t("Start") } else { t("Stop") }));
        self.head.append(&w::progress(tr.progress, ""));
        let mut parts = vec![state_text(&tr), fmt::percent(tr.progress)];
        parts.extend(Some(tr.size).filter(|s| *s > 0).map(fmt::bytes));
        if let Some(e) = fmt::eta(tr.eta) {
            parts.push(e);
        }
        self.head.append(&w::text(&parts.join(" · "), &["heading"]));
        self.head.append(&w::text(&speeds_line(&tr), &["caption", "dim-label", "mono"]));
        if let Some(e) = &d.error {
            self.head.append(&w::text(e, &["caption", "error-text"]));
        }
        for (i, b) in self.tabs.borrow().iter().enumerate() {
            if b.is_active() != (i == self.tab.get()) {
                b.set_active(i == self.tab.get());
            }
        }
        match self.tab.get() {
            0 => self.info(&tr, d.props.as_ref()),
            1 => self.files(d.files.as_deref()),
            2 => self.trackers(d.trackers.as_deref()),
            _ => self.peers(d.peers.as_deref()),
        }
    }

    fn info(&self, tr: &Torrent, p: Option<&TorrentProperties>) {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
        b.set_margin_start(18);
        b.set_margin_end(18);
        b.set_margin_top(12);
        let unlimited = t("Unlimited");
        b.append(&detail(t("Server"), &tr.server.display_name()));
        b.append(&detail(t("Category"), if tr.category.is_empty() { "–" } else { &tr.category }));
        if !tr.tags.is_empty() {
            b.append(&detail(t("Tags"), &tr.tags.join(", ")));
        }
        b.append(&detail(t("Path"), p.and_then(|p| p.save_path.as_deref()).or(tr.save_path.as_deref()).unwrap_or("–")));
        if let Some(v) = p.and_then(|p| p.downloaded) {
            b.append(&detail(t("Downloaded"), &fmt::bytes(v)));
        }
        if let Some(v) = p.and_then(|p| p.uploaded) {
            b.append(&detail(t("Uploaded"), &fmt::bytes(v)));
        }
        b.append(&detail(t("Ratio"), &fmt::ratio(Some(p.and_then(|p| p.share_ratio).unwrap_or(tr.ratio)))));
        b.append(&detail(t("Download limit"), &if tr.dl_limit > 0 { fmt::speed(tr.dl_limit) } else { unlimited.into() }));
        b.append(&detail(t("Upload limit"), &if tr.up_limit > 0 { fmt::speed(tr.up_limit) } else { unlimited.into() }));
        if tr.priority > 0 {
            b.append(&detail(t("Queue position"), &tr.priority.to_string()));
        }
        if let Some(v) = p.and_then(|p| p.time_elapsed) {
            b.append(&detail(t("Active for"), &fmt::eta(Some(v)).unwrap_or_else(|| "–".into())));
        }
        if let Some(v) = p.and_then(|p| p.seeding_time).filter(|v| *v > 0) {
            b.append(&detail(t("Seeding for"), &fmt::eta(Some(v)).unwrap_or_else(|| "–".into())));
        }
        if let Some(v) = p.and_then(|p| p.added_on).or((tr.added_on > 0).then_some(tr.added_on)) {
            b.append(&detail(t("Added"), &fmt::relative(v)));
        }
        if let Some(v) = p.and_then(|p| p.completion_on) {
            b.append(&detail(t("Completed"), &fmt::relative(v)));
        }
        if let Some((n, size)) = p.and_then(|p| Some((p.pieces_num?, p.piece_size?))) {
            b.append(&detail(t("Pieces"), &format!("{} / {} × {}", p.and_then(|p| p.pieces_have).unwrap_or(0), n, fmt::bytes(size))));
        }
        if let Some(c) = p.and_then(|p| p.comment.clone()) {
            b.append(&detail(t("Comment"), &c));
        }
        b.append(&detail(t("Hash"), &tr.hash));
        self.body.append(&b);
    }

    fn files(self: &Rc<Self>, files: Option<&[TorrentFile]>) {
        let Some(files) = files else {
            self.body.append(&w::loading());
            return;
        };
        let g = Group::new(None);
        for fl in files {
            let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
            for m in [10] {
                b.set_margin_top(m);
                b.set_margin_bottom(m);
            }
            b.set_margin_start(14);
            b.set_margin_end(14);
            b.append(&gtk::Label::builder().label(&fl.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).build());
            b.append(&w::progress(fl.progress, ""));
            let l = w::text(&[fmt::percent(fl.progress), fmt::bytes(fl.size), priority_label(fl.priority).to_string()].join(" · "), &["caption"]);
            l.add_css_class(if fl.priority == 0 { "muted" } else { "dim-label" });
            b.append(&l);
            let r = gtk::ListBoxRow::builder().child(&b).activatable(true).build();
            let (me, idx, cur) = (self.clone(), fl.index, fl.priority);
            on_tap(&r, move || {
                let me2 = me.clone();
                let opts = [0i64, 1, 6, 7].iter().map(|p| (*p, priority_label(*p).to_string())).collect();
                w::choose(&me.win, t("Priority"), None, opts, Some(cur), move |p| {
                    let (api, hash, me3) = (me2.api.clone(), me2.hash.clone(), me2.clone());
                    rt::spawn_local(async move {
                        let (set, files) = rt::run(async move {
                            let set = qbit::set_file_priority(&api, &hash, &[idx], p).await;
                            (set, qbit::files(&api, &hash).await)
                        })
                        .await;
                        if let Err(e) = set {
                            me3.win.toast(&crate::ui::util::humanize(&e));
                        }
                        if let Ok(f) = files {
                            me3.data.borrow_mut().files = Some(f);
                            me3.render();
                        }
                    });
                });
            });
            g.add(&r);
        }
        self.body.append(&g.root);
    }

    fn trackers(&self, list: Option<&[Tracker]>) {
        let Some(list) = list else {
            self.body.append(&w::loading());
            return;
        };
        let g = Group::new(None);
        for tr in list {
            let status = match tr.status {
                0 => t("Disabled"),
                1 => t("Not contacted yet"),
                2 => t("Working"),
                3 => t("Updating"),
                _ => t("Not working"),
            };
            let line = if tr.url.starts_with("** [") { status.to_string() } else { [Some(status.to_string()), counts(tr)].into_iter().flatten().collect::<Vec<_>>().join(" · ") };
            let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
            b.set_margin_top(10);
            b.set_margin_bottom(10);
            b.set_margin_start(14);
            b.set_margin_end(14);
            b.append(&gtk::Label::builder().label(&tr.url).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::Char).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).build());
            let l = w::text(&line, &["caption"]);
            l.add_css_class(if tr.status == 4 { "error-text" } else { "dim-label" });
            b.append(&l);
            if let Some(msg) = &tr.message {
                b.append(&w::text(msg, &["caption", "dim-label"]));
            }
            g.add(&b);
        }
        self.body.append(&g.root);
    }

    fn peers(&self, list: Option<&[Peer]>) {
        let Some(list) = list else {
            self.body.append(&w::loading());
            return;
        };
        if list.is_empty() {
            self.body.append(&w::empty("network-offline-symbolic", t("No connected peers"), None));
            return;
        }
        let g = Group::new(None);
        for p in list {
            let sub: Vec<String> = [p.client.clone(), p.country.clone(), Some(fmt::percent(p.progress))].into_iter().flatten().collect();
            let r = w::row(&p.address, Some(&sub.join(" · ")), None);
            r.add_suffix(&gtk::Label::builder().label(f("↓ {a0}\n↑ {a1}", &[("a0", &fmt::speed(p.dl_speed)), ("a1", &fmt::speed(p.up_speed))])).css_classes(["caption", "dim-label", "mono"]).build());
            g.add(&r);
        }
        self.body.append(&g.root);
    }
}

pub(super) fn open(win: &Window, server_id: &str, hash: &str) {
    let Some(server) = servers::by_id(server_id) else {
        let (p, _) = w::page(t("Torrents"), &w::empty("dialog-error-symbolic", t("This server no longer exists."), None));
        win.push(&p);
        return;
    };
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
    head.set_margin_start(18);
    head.set_margin_end(18);
    head.set_margin_top(4);
    col.append(&head);
    let tabs_row = gtk::Box::builder().css_classes(["linked"]).margin_start(12).margin_end(12).margin_top(6).build();
    col.append(&w::sideways(&tabs_row));
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_bottom(24);
    col.append(&body);
    let (page, header) = w::page(t("Torrents"), &w::scroll(&col));
    let title = page.clone();
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    actions.set_visible(false);
    let toggle = w::icon_button("media-playback-pause-symbolic", t("Stop"), |_| {});
    let del = w::icon_button("user-trash-symbolic", t("Delete"), |_| {});
    let more = w::icon_button("view-more-symbolic", t("More actions"), |_| {});
    actions.append(&toggle);
    actions.append(&del);
    actions.append(&more);
    header.pack_end(&actions);
    let me = Rc::new(Page {
        win: win.clone(),
        api: Api::new(&server),
        hash: hash.to_string(),
        tab: Cell::new(0),
        data: RefCell::default(),
        categories: RefCell::default(),
        busy: Cell::new(false),
        head,
        body,
        title,
        toggle: toggle.clone(),
        actions,
        tabs: RefCell::default(),
    });
    let mut first: Option<gtk::ToggleButton> = None;
    for (i, l) in [t("Info"), t("Files"), t("Trackers"), t("Peers")].iter().enumerate() {
        let b = gtk::ToggleButton::with_label(l);
        b.set_hexpand(true);
        if let Some(f) = &first {
            b.set_group(Some(f));
        } else {
            first = Some(b.clone());
            b.set_active(true);
        }
        let weak = Rc::downgrade(&me);
        b.connect_toggled(move |b| {
            if let (true, Some(m)) = (b.is_active(), weak.upgrade()) {
                if m.tab.get() != i {
                    m.tab.set(i);
                    m.render();
                    m.refresh();
                }
            }
        });
        tabs_row.append(&b);
        me.tabs.borrow_mut().push(b);
    }
    let weak = Rc::downgrade(&me);
    toggle.connect_clicked(move |_| {
        let Some(m) = weak.upgrade() else { return };
        let Some(tr) = m.data.borrow().torrent.clone() else { return };
        let (api, h, c) = (m.api.clone(), vec![tr.hash.clone()], m.changed());
        if tr.kind().is_stopped() {
            run(&m.win, async move { qbit::start(&api, &h).await }, move || c());
        } else {
            run(&m.win, async move { qbit::stop(&api, &h).await }, move || c());
        }
    });
    let weak = Rc::downgrade(&me);
    del.connect_clicked(move |_| {
        let Some(m) = weak.upgrade() else { return };
        let Some(tr) = m.data.borrow().torrent.clone() else { return };
        let w2 = m.win.clone();
        delete(&m.win, &tr, Rc::new(move || w2.pop()));
    });
    let weak = Rc::downgrade(&me);
    more.connect_clicked(move |_| {
        let Some(m) = weak.upgrade() else { return };
        let Some(tr) = m.data.borrow().torrent.clone() else { return };
        let w2 = m.win.clone();
        actions_sheet(&m.win, tr, m.categories.borrow().clone(), m.changed(), Some(Rc::new(move || w2.pop())));
    });
    // Categories once; the torrent and the open tab every two seconds while the page is on screen.
    let api = me.api.clone();
    let weak = Rc::downgrade(&me);
    rt::spawn_local(async move {
        let cats = rt::run(async move { qbit::categories(&api).await.unwrap_or_default() }).await;
        if let Some(m) = weak.upgrade() {
            m.categories.replace(cats);
        }
    });
    let tick: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
    let (weak, t2) = (Rc::downgrade(&me), tick.clone());
    page.connect_map(move |_| {
        if let Some(m) = weak.upgrade() {
            m.refresh();
        }
        let w3 = weak.clone();
        if let Some(old) = t2.replace(Some(glib::timeout_add_seconds_local(2, move || match w3.upgrade() {
            Some(m) => {
                m.refresh();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        }))) {
            old.remove();
        }
    });
    page.connect_unmap(move |_| {
        if let Some(id) = tick.take() {
            id.remove();
        }
    });
    // The page keeps the model alive.
    let keep = me.clone();
    page.connect_destroy(move |_| {
        let _ = &keep;
    });
    me.render();
    win.push(&page);
}

/// "Seeds 3 · Leeches 1 · Peers 4", with "–" for what the tracker hasn't said; None when it has said nothing (yet).
fn counts(tr: &Tracker) -> Option<String> {
    let n = [tr.seeds, tr.leeches, tr.peers];
    let [a, b, c] = n.map(|n| n.map_or("–".into(), |n| n.to_string()));
    n.iter().any(|n| n.is_some()).then(|| f("Seeds {a0} · Leeches {a1} · Peers {a2}", &[("a0", &a), ("a1", &b), ("a2", &c)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tracker_that_said_nothing_has_no_counts() {
        let tr = |seeds, leeches, peers| Tracker { url: "https://tracker.example.org".into(), status: 1, message: None, seeds, leeches, peers };
        assert_eq!(counts(&tr(None, None, None)), None);
        assert_eq!(counts(&tr(Some(0), None, Some(4))).as_deref(), Some("Seeds 0 · Leeches – · Peers 4"));
    }
}
