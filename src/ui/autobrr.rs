// SPDX-License-Identifier: GPL-3.0-only
//! autobrr (AutobrrScreen.kt): release counts, the releases it saw, filters with their switches,
//! and the IRC networks and channels it listens on.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::Api;
use crate::api::autobrr::{self, AutobrrFilter, AutobrrRelease, IrcNetwork};
use crate::data::servers::{Server, ServiceType};
use crate::fmt;
use crate::i18n::{f, t};
use crate::ui::prowlarr::tool::{self, entry, stat_tiles};
use crate::ui::widgets::{self, Group, Loader};
use crate::ui::window::Window;

pub fn open(win: &Window) {
    tool::scaffold(win, "autobrr", ServiceType::Autobrr, |w, s| {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        b.set_vexpand(true);
        let tiles = gtk::Box::new(gtk::Orientation::Vertical, 0);
        b.append(&tiles);
        let api = Api::new(s);
        let a2 = api.clone();
        crate::rt::spawn_local(async move {
            if let Ok(st) = crate::rt::run(async move { autobrr::stats(&a2).await }).await {
                tiles.append(&stat_tiles(&[
                    (t("Seen").into(), st.total.to_string(), false),
                    (t("Pushed").into(), st.approved.to_string(), false),
                    (t("Rejected").into(), (st.rejected + st.filter_rejected).to_string(), false),
                    (t("Errors").into(), st.errors.to_string(), st.errors > 0),
                ]));
            }
        });
        let (w, s) = (w.clone(), s.clone());
        b.append(&tool::tabs(vec![t("Releases").into(), t("Filters").into(), t("IRC").into()], move |i| match i {
            0 => releases(&s),
            1 => filters(&w, &s),
            _ => irc(&s),
        }));
        b.upcast()
    });
}

fn outcome(o: &str) -> (&'static str, &'static str) {
    match o {
        "PUSH_APPROVED" => (t("Pushed"), "ok"),
        "PUSH_REJECTED" => (t("Rejected by client"), "error"),
        "PUSH_ERROR" => (t("Push failed"), "error"),
        "FILTER_REJECTED" => (t("Rejected"), "error"),
        "FILTER_APPROVED" => (t("Approved"), "ok"),
        _ => (t("Pending"), ""),
    }
}

fn releases(server: &Server) -> gtk::Widget {
    let api = Api::new(server);
    tool::paged(
        move |offset| {
            let api = api.clone();
            Box::pin(async move { autobrr::releases(&api, offset, 50).await })
        },
        |_| None,
        |r: &AutobrrRelease| {
            let (label, kind) = outcome(r.outcome());
            let mut chips = vec![widgets::chip(label, kind)];
            if let Some(fl) = &r.filter {
                chips.push(widgets::chip(fl, ""));
            }
            let mut clients: Vec<String> = vec![];
            for c in r.actions.iter().filter_map(|a| a.client.clone()) {
                if !clients.contains(&c) {
                    clients.push(c);
                }
            }
            chips.extend(clients.iter().map(|c| widgets::chip(c, "")));
            let info = [r.indexer.clone(), Some(r.size).filter(|s| *s > 0).map(fmt::bytes), r.time.map(fmt::relative)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let mut lines = vec![(info, "")];
            let mut seen: Vec<String> = vec![];
            for x in r.rejections.iter().chain(r.actions.iter().flat_map(|a| a.rejections.iter())) {
                if !seen.contains(x) && seen.len() < 3 {
                    seen.push(x.clone());
                    lines.push((x.clone(), "error-text"));
                }
            }
            entry(&r.name, chips, lines, None).upcast()
        },
        ("folder-symbolic", t("No releases yet").into()),
    )
}

fn filters(win: &Window, server: &Server) -> gtk::Widget {
    let api = Api::new(server);
    let holder: Rc<RefCell<Option<Rc<Loader<Vec<AutobrrFilter>>>>>> = Rc::default();
    let (w, h2, a2) = (win.clone(), holder.clone(), api.clone());
    let loader = Loader::new(
        move || {
            let api = api.clone();
            async move { autobrr::filters(&api).await }
        },
        move |list: Vec<AutobrrFilter>| {
            if list.is_empty() {
                return widgets::empty("view-list-symbolic", t("No filters set up"), None).upcast();
            }
            let g = Group::new(None);
            for fl in list {
                let (w2, a3, h3, id) = (w.clone(), a2.clone(), h2.clone(), fl.id);
                g.add(&widgets::switch_row(&fl.name, Some(&f("Priority {a0}", &[("a0", &fl.priority)])), None, fl.enabled, move |on| {
                    let (a, h) = (a3.clone(), h3.clone());
                    widgets::spawn(&w2, async move { autobrr::set_filter_enabled(&a, id, on).await }, move |_| {
                        let l = h.borrow().clone();
                        if let Some(l) = &l {
                            l.reload();
                        }
                    });
                }));
            }
            let body = widgets::column();
            body.append(&g.root);
            widgets::scroll(&body).upcast()
        },
    );
    holder.replace(Some(loader.clone()));
    loader.stack.clone().upcast()
}

fn irc(server: &Server) -> gtk::Widget {
    let api = Api::new(server);
    Loader::new(
        move || {
            let api = api.clone();
            async move { autobrr::irc(&api).await }
        },
        |list: Vec<IrcNetwork>| {
            if list.is_empty() {
                return widgets::empty("network-offline-symbolic", t("No IRC networks set up"), None).upcast();
            }
            let body = widgets::column();
            for n in list {
                let ok = n.enabled && n.connected && n.healthy;
                let state = if !n.enabled {
                    t("Disabled")
                } else if !n.connected {
                    t("Disconnected")
                } else if !n.healthy {
                    t("Unhealthy")
                } else {
                    t("Connected")
                };
                let g = Group::new(Some(&n.name));
                let sub = [Some(format!("{}:{}", n.server, n.port)), n.nick.clone(), n.connected_since.map(|s| f("since {a0}", &[("a0", &fmt::relative(s))]))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                let head = widgets::row(state, Some(&sub), Some(if ok { "object-select-symbolic" } else { "dialog-warning-symbolic" }));
                head.add_prefix(&widgets::dot(if !n.enabled { "" } else if ok { "on" } else { "error" }));
                g.add(&head);
                for e in n.errors.iter().take(2) {
                    let r = widgets::row(e, None, None);
                    r.add_css_class("error-text");
                    g.add(&r);
                }
                for ch in n.channels {
                    let status = if !ch.enabled {
                        t("Disabled").to_string()
                    } else if !ch.monitoring {
                        t("Not monitoring").to_string()
                    } else if let Some(la) = ch.last_announce {
                        f("last announce {a0}", &[("a0", &fmt::relative(la))])
                    } else {
                        t("Monitoring").to_string()
                    };
                    let r = widgets::row(&ch.name, Some(&status), None);
                    if ch.enabled && !ch.monitoring {
                        r.add_css_class("error-text");
                    }
                    g.add(&r);
                }
                body.append(&g.root);
            }
            widgets::scroll(&body).upcast()
        },
    )
    .stack
    .clone()
    .upcast()
}
