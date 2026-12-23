// SPDX-License-Identifier: GPL-3.0-only
//! Interactive search (ReleasesScreen.kt): asks the server's indexers for releases and grabs the one
//! you tap. Works for Radarr (a movie) and Sonarr (an episode or a season).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::arr::{self, Release};
use crate::api::{Api, J};
use crate::data::servers::Server;
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::widgets as w;
use crate::ui::window::Window;

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Best,
    Seeders,
    Size,
    Age,
    Score,
}

struct State {
    list: RefCell<Vec<Release>>,
    sort: Cell<Sort>,
    hide_rejected: Cell<bool>,
    sent: RefCell<HashSet<String>>,
    body: gtk::Box,
    rows: gtk::ListBox,
    count: gtk::Label,
}

pub fn signed(n: i64) -> String {
    if n > 0 { format!("+{n}") } else { n.to_string() }
}

/// Opens the releases for `query` (e.g. "/release?movieId=5") on `server`; `title` names what they're for.
pub fn open(win: &Window, server: Server, title: String, query: String) {
    let stack = gtk::Stack::builder().vexpand(true).build();
    let (page, _) = w::page(&f("Releases for {a0}", &[("a0", &title)]), &stack);
    win.push(&page);
    let rows = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    rows.add_css_class("group-body");
    let count = gtk::Label::builder().xalign(0.0).css_classes(["dim-label", "caption"]).margin_start(20).margin_top(2).margin_bottom(8).build();
    let body = w::column();
    let st = Rc::new(State { list: RefCell::new(vec![]), sort: Cell::new(Sort::Best), hide_rejected: Cell::new(false), sent: RefCell::new(HashSet::new()), body, rows, count });
    let sorts = vec![(Sort::Best, t("Best").to_string()), (Sort::Seeders, t("Seeders").into()), (Sort::Size, t("Size").into()), (Sort::Age, t("Newest").into()), (Sort::Score, t("Format score").into())];
    let chip_row = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let s2 = st.clone();
    let (win2, srv2) = (win.clone(), server.clone());
    chip_row.append(&w::chips(sorts, Some(Sort::Best), move |s| {
        s2.sort.set(s);
        render(&win2, &srv2, &s2);
    }));
    let hide = gtk::ToggleButton::builder().label(t("Hide rejected")).valign(gtk::Align::Center).margin_start(14).margin_bottom(4).build();
    hide.add_css_class("filter-chips");
    let (s3, win3, srv3) = (st.clone(), win.clone(), server.clone());
    hide.connect_toggled(move |b| {
        s3.hide_rejected.set(b.is_active());
        render(&win3, &srv3, &s3);
    });
    let hb = gtk::Box::builder().css_classes(["filter-chips"]).build();
    hb.append(&hide);
    chip_row.append(&hb);
    st.body.append(&chip_row);
    st.body.append(&st.count);
    st.body.append(&st.rows);
    stack.add_named(&w::scroll(&st.body), Some("content"));
    load(win, server, query, stack, st);
}

fn load(win: &Window, server: Server, query: String, stack: gtk::Stack, st: Rc<State>) {
    let spin = gtk::Box::new(gtk::Orientation::Vertical, 12);
    spin.set_valign(gtk::Align::Center);
    spin.append(&w::loading());
    spin.append(&gtk::Label::builder().label(t("Asking your indexers. This can take a minute.")).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label"]).build());
    if let Some(old) = stack.child_by_name("loading") {
        stack.remove(&old);
        // Never shown again: its handlers go with it (release.rs).
        crate::ui::release::removed(&old);
    }
    stack.add_named(&spin, Some("loading"));
    stack.set_visible_child_name("loading");
    let api = Api::new(&server);
    let q = query.clone();
    let win = win.clone();
    rt::spawn_local(async move {
        let r = rt::run(async move { Ok::<_, anyhow::Error>(api.get_slow(&q).await?.items().iter().filter_map(arr::parse_release).collect::<Vec<_>>()) }).await;
        match r {
            Ok(list) if list.is_empty() => {
                let e = w::empty("system-search-symbolic", t("No releases found"), Some(t("None of your indexers had anything. Try again later, or check Prowlarr.")));
                replace(&stack, "empty", &e);
            }
            Ok(list) => {
                st.list.replace(list);
                render(&win, &server, &st);
                stack.set_visible_child_name("content");
            }
            Err(e) => {
                let (w2, s2, st2, stack2) = (win.clone(), server.clone(), st.clone(), stack.clone());
                let v = w::error_view(&e, move || load(&w2, s2.clone(), query.clone(), stack2.clone(), st2.clone()));
                replace(&stack, "error", &v);
            }
        }
    });
}

fn replace(stack: &gtk::Stack, name: &str, wdg: &impl IsA<gtk::Widget>) {
    if let Some(old) = stack.child_by_name(name) {
        stack.remove(&old);
        // Never shown again: its handlers go with it (release.rs).
        crate::ui::release::removed(&old);
    }
    stack.add_named(wdg, Some(name));
    stack.set_visible_child_name(name);
}

fn render(win: &Window, server: &Server, st: &Rc<State>) {
    while let Some(c) = st.rows.first_child() {
        st.rows.remove(&c);
        crate::ui::release::removed(&c);
    }
    let list = st.list.borrow();
    let allowed = list.iter().filter(|r| !r.rejected).count() as i64;
    st.count.set_label(&p("{n} release, {a1} allowed", "{n} releases, {a1} allowed", list.len() as i64, &[("a1", &allowed)]));
    let mut shown: Vec<&Release> = list.iter().filter(|r| !st.hide_rejected.get() || !r.rejected).collect();
    match st.sort.get() {
        // Radarr and Sonarr rank releases themselves (lower weight is better); approved first.
        Sort::Best => shown.sort_by_key(|r| (r.rejected, r.release_weight)),
        Sort::Seeders => shown.sort_by_key(|r| std::cmp::Reverse(r.seeders.unwrap_or(-1))),
        Sort::Size => shown.sort_by_key(|r| std::cmp::Reverse(r.size)),
        Sort::Age => shown.sort_by(|a, b| a.age_hours.unwrap_or(f64::MAX).total_cmp(&b.age_hours.unwrap_or(f64::MAX))),
        Sort::Score => shown.sort_by_key(|r| (std::cmp::Reverse(r.custom_format_score), std::cmp::Reverse(r.quality_weight))),
    }
    for r in shown {
        st.rows.append(&row(win, server, st, r));
    }
}

fn row(win: &Window, server: &Server, st: &Rc<State>, r: &Release) -> gtk::ListBoxRow {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.set_margin_start(14);
    b.set_margin_end(14);
    b.set_margin_top(10);
    b.set_margin_bottom(10);
    let title = w::text(&r.title, if r.rejected { &["dim-label"] } else { &[] });
    b.append(&title);
    let chips = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).column_spacing(6).row_spacing(4).max_children_per_line(20).build();
    let add = |l: gtk::Label| {
        let c = gtk::FlowBoxChild::builder().child(&l).can_focus(false).build();
        chips.append(&c);
    };
    if let Some(q) = &r.quality {
        add(w::chip(q, "accent"));
    }
    if r.custom_format_score != 0 {
        add(w::chip(&signed(r.custom_format_score), if r.custom_format_score > 0 { "ok" } else { "error" }));
    }
    for c in r.custom_formats.iter().take(4) {
        add(w::chip(c, ""));
    }
    for l in r.languages.iter().filter(|l| !l.trim().is_empty()).take(2) {
        add(w::chip(l, ""));
    }
    if st.sent.borrow().contains(&r.guid) {
        add(w::chip(t("Sent"), "accent"));
    }
    b.append(&chips);
    let peers = if r.protocol.as_deref() == Some("torrent") || r.seeders.is_some() {
        Some(f("{a0} seeders · {a1} leechers", &[("a0", &r.seeders.unwrap_or(0)), ("a1", &r.leechers.unwrap_or(0))]))
    } else {
        r.protocol.clone()
    };
    let meta = [r.indexer.clone(), Some(fmt::bytes(r.size)), fmt::age(r.age_hours), peers].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    b.append(&w::text(&meta, &["dim-label", "caption"]));
    let row = gtk::ListBoxRow::builder().child(&b).activatable(true).build();
    let (win, server, st, r) = (win.clone(), server.clone(), st.clone(), r.clone());
    row.connect_activate(move |_| {
        let (win2, server2, st2, r2) = (win.clone(), server.clone(), st.clone(), r.clone());
        let grab = move || {
            let api = Api::new(&server2);
            let rr = r2.clone();
            let (st3, w3, s3) = (st2.clone(), win2.clone(), server2.clone());
            let guid = r2.guid.clone();
            w::act(&win2, async move { arr::grab(&api, &rr).await }, t("Sent to the download client"), move || {
                st3.sent.borrow_mut().insert(guid);
                render(&w3, &s3, &st3);
            });
        };
        if r.rejected {
            let body = r.rejections.join("\n");
            w::confirm(&win, t("Grab a rejected release?"), Some(&body), t("Grab anyway"), false, grab);
        } else {
            grab();
        }
    });
    // A tap isn't the row's own signal, that one is only the keyboard's.
    let tapped = row.downgrade();
    crate::ui::activity::on_tap(&row, move || {
        if let Some(row) = tapped.upgrade() {
            row.emit_activate();
        }
    });
    row
}

