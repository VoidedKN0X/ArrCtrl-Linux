// SPDX-License-Identifier: GPL-3.0-only
//! Prowlarr (ProwlarrScreen.kt): indexers with their switches and tests, a search across every
//! indexer, and their stats.

pub mod tool;

use std::rc::Rc;

use adw::prelude::*;

use crate::api::Api;
use crate::api::prowlarr::{self, Indexer, IndexerStat, SearchResult};
use crate::data::servers::{Server, ServiceType};
use crate::fmt;
use crate::i18n::{f, t};
use crate::ui::widgets::{self, Group, Loader};
use crate::ui::window::Window;
use tool::{entry, entry_chips, stat_tiles, summary};

pub fn open(win: &Window) {
    tool::scaffold(win, "Prowlarr", ServiceType::Prowlarr, |w, s| {
        let (w, s) = (w.clone(), s.clone());
        tool::tabs(vec![t("Indexers").into(), t("Search").into(), t("Stats").into()], move |i| match i {
            0 => indexers(&w, &s),
            1 => search(&w, &s),
            _ => stats(&s),
        })
    });
}

fn privacy_label(p: &str) -> &'static str {
    match p {
        "private" => t("Private"),
        "semiPrivate" => t("Semi-private"),
        _ => t("Public"),
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn indexers(win: &Window, server: &Server) -> gtk::Widget {
    let api = Api::new(server);
    let holder: Rc<std::cell::RefCell<Option<Rc<Loader<Vec<Indexer>>>>>> = Rc::default();
    let (w, h2, a2) = (win.clone(), holder.clone(), api.clone());
    let loader = Loader::new(
        move || {
            let api = api.clone();
            async move { prowlarr::indexers(&api).await }
        },
        move |list: Vec<Indexer>| {
            if list.is_empty() {
                return widgets::empty("system-search-symbolic", t("No indexers set up in Prowlarr"), None).upcast();
            }
            let body = widgets::column();
            let enabled = list.iter().filter(|i| i.enabled).count();
            let failing = list.iter().filter(|i| i.disabled_till.is_some()).count();
            body.append(&summary(&f("{a0} of {a1} enabled · {a2} failing", &[("a0", &enabled), ("a1", &list.len()), ("a2", &failing)])));
            let g = Group::new(None);
            for i in list {
                let mut chips = vec![];
                if let Some(p) = &i.protocol {
                    chips.push(widgets::chip(&capitalise(p), ""));
                }
                if let Some(p) = &i.privacy {
                    chips.push(widgets::chip(privacy_label(p), ""));
                }
                chips.push(widgets::chip(&f("Priority {a0}", &[("a0", &i.priority)]), ""));
                if !i.enabled {
                    chips.push(widgets::chip(t("Disabled"), ""));
                } else if i.disabled_till.is_some() {
                    chips.push(widgets::chip(t("Failing"), "error"));
                }
                let lines = i.disabled_till.map(|d| (f("Paused after failures until {a0}", &[("a0", &fmt::relative(d))]), "error-text")).into_iter().collect();
                let (w3, a3, i2) = (w.clone(), a2.clone(), i.clone());
                let row = entry(&i.name, chips, lines, Some(Rc::new(move || indexer_sheet(&w3, &a3, &i2))));
                let sw = gtk::Switch::builder().active(i.enabled).valign(gtk::Align::Center).build();
                let (w4, a4, h4, i3) = (w.clone(), a2.clone(), h2.clone(), i.clone());
                sw.connect_state_set(move |_, on| {
                    let (a, i, h) = (a4.clone(), i3.clone(), h4.clone());
                    widgets::spawn(&w4, async move { prowlarr::set_enabled(&a, &i, on).await }, move |_| {
                        let l = h.borrow().clone();
                        if let Some(l) = &l {
                            l.reload();
                        }
                    });
                    gtk::glib::Propagation::Proceed
                });
                if let Some(b) = row.child().and_downcast::<gtk::Box>() {
                    let outer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                    row.set_child(None::<&gtk::Widget>);
                    b.set_hexpand(true);
                    outer.append(&b);
                    sw.set_margin_end(14);
                    outer.append(&sw);
                    row.set_child(Some(&outer));
                }
                g.add(&row);
            }
            body.append(&g.root);
            widgets::scroll(&body).upcast()
        },
    );
    holder.replace(Some(loader.clone()));
    loader.stack.clone().upcast()
}

fn indexer_sheet(win: &Window, api: &Api, i: &Indexer) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if let Some(d) = &i.definition {
        b.append(&widgets::text(d, &["dim-label", "caption"]));
    }
    if let Some(s) = i.failing_since {
        b.append(&widgets::text(&f("Failing since {a0}", &[("a0", &fmt::relative(s))]), &["error-text", "caption"]));
    }
    let result = widgets::text("", &[]);
    result.set_visible(false);
    let (a, i2, r2) = (api.clone(), i.clone(), result.clone());
    let btn = tool::sheet_button(t("Test indexer"), "emblem-system-symbolic", true, || {});
    btn.connect_clicked(move |btn| {
        btn.set_sensitive(false);
        btn.set_label(t("Checking…"));
        let (a, i, r, btn) = (a.clone(), i2.clone(), r2.clone(), btn.clone());
        crate::rt::spawn_local(async move {
            let res = crate::rt::run(async move { prowlarr::test(&a, &i).await }).await;
            let (text, ok) = match res {
                Ok(None) => (t("Test passed").to_string(), true),
                Ok(Some(why)) => (why, false),
                Err(e) => (crate::ui::util::humanize(&e), false),
            };
            r.set_label(&text);
            r.remove_css_class("accent-text");
            r.remove_css_class("error-text");
            r.add_css_class(if ok { "accent-text" } else { "error-text" });
            r.set_visible(true);
            btn.set_sensitive(true);
            btn.set_child(Some(&crate::ui::widgets::wraps(adw::ButtonContent::builder().label(t("Test indexer")).icon_name("emblem-system-symbolic").build())));
        });
    });
    b.append(&btn);
    b.append(&result);
    tool::sheet(win, &i.name, &b);
}

fn search(win: &Window, server: &Server) -> gtk::Widget {
    let api = Api::new(server);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_vexpand(true);
    let entry_w = gtk::SearchEntry::builder().placeholder_text(t("Search all indexers")).margin_start(14).margin_end(14).margin_top(8).margin_bottom(8).build();
    crate::ui::hint::fits(&entry_w);
    b.append(&entry_w);
    let area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    area.set_vexpand(true);
    area.append(&widgets::empty("system-search-symbolic", t("Search every indexer"), Some(t("Results come straight from your indexers through Prowlarr. Tap one to send it to the download client set up in Prowlarr."))));
    b.append(&area);
    let w = win.clone();
    entry_w.connect_activate(move |e| {
        let q = e.text().to_string();
        if q.trim().is_empty() {
            return;
        }
        while let Some(c) = area.first_child() {
            area.remove(&c);
            crate::ui::release::removed(&c);
        }
        let (api, w2) = (api.clone(), w.clone());
        let loader = Loader::new(
            move || {
                let (api, q) = (api.clone(), q.clone());
                async move {
                    let mut r = prowlarr::search(&api, &q).await?;
                    r.sort_by(|a, b| b.seeders.unwrap_or(-1).cmp(&a.seeders.unwrap_or(-1)));
                    Ok((api, r))
                }
            },
            move |(api, r): (Api, Vec<SearchResult>)| {
                if r.is_empty() {
                    return widgets::empty("system-search-symbolic", t("No releases found"), None).upcast();
                }
                let g = Group::new(None);
                for s in r {
                    let chips = s.categories.iter().take(2).map(|c| widgets::chip(c, "")).collect();
                    let peers = if s.protocol.as_deref() == Some("torrent") {
                        Some(f("{a0} seeders · {a1} leechers", &[("a0", &s.seeders.unwrap_or(0)), ("a1", &s.leechers.unwrap_or(0))]))
                    } else {
                        s.protocol.clone()
                    };
                    let line = [s.indexer.clone(), Some(fmt::bytes(s.size)), fmt::age(s.age_hours), peers, s.grabs.map(|g| f("{a0} grabs", &[("a0", &g)]))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                    let row_cell: Rc<std::cell::RefCell<Option<gtk::ListBoxRow>>> = Rc::default();
                    let (w3, a3, s2, rc) = (w2.clone(), api.clone(), s.clone(), row_cell.clone());
                    let row = entry(&s.title, chips, vec![(line, "")], Some(Rc::new(move || {
                        let (w4, a4, s3, rc2) = (w3.clone(), a3.clone(), s2.clone(), rc.clone());
                        widgets::confirm(&w3, t("Send to the download client?"), Some(&format!("{}\n\n{}", s2.title, t("Prowlarr sends it to its own download client. Radarr and Sonarr won't know about it, so it won't be imported automatically."))), t("Send"), false, move || {
                            let (a, s, rc3) = (a4.clone(), s3.clone(), rc2.clone());
                            let w5 = w4.clone();
                            widgets::spawn(&w4, async move { prowlarr::grab(&a, &s).await }, move |_| {
                                w5.toast(t("Sent to the download client"));
                                if let Some(fb) = rc3.borrow().as_ref().and_then(entry_chips) {
                                    fb.append(&widgets::chip(t("Sent"), "accent"));
                                    fb.set_visible(true);
                                }
                            });
                        });
                    })));
                    row_cell.replace(Some(row.clone()));
                    g.add(&row);
                }
                let body = widgets::column();
                body.append(&g.root);
                widgets::scroll(&body).upcast()
            },
        );
        area.append(&loader.stack);
    });
    b.upcast()
}

fn stats(server: &Server) -> gtk::Widget {
    let api = Api::new(server);
    Loader::new(
        move || {
            let api = api.clone();
            async move { prowlarr::stats(&api).await }
        },
        |mut s: Vec<IndexerStat>| {
            if s.is_empty() {
                return widgets::empty("dialog-information-symbolic", t("No stats yet"), None).upcast();
            }
            let body = widgets::column();
            let failed: i64 = s.iter().map(|x| x.failed_queries + x.failed_grabs).sum();
            body.append(&stat_tiles(&[
                (t("Queries").into(), s.iter().map(|x| x.queries).sum::<i64>().to_string(), false),
                (t("Grabs").into(), s.iter().map(|x| x.grabs).sum::<i64>().to_string(), false),
                (t("Failures").into(), failed.to_string(), failed > 0),
            ]));
            s.sort_by(|a, b| b.queries.cmp(&a.queries));
            let g = Group::new(None);
            for st in s {
                let fails = st.failed_queries + st.failed_grabs;
                let line = f("{a0} queries · {a1} grabs · {a2} failures · {a3} ms average", &[("a0", &st.queries), ("a1", &st.grabs), ("a2", &fails), ("a3", &st.avg_response_ms)]);
                g.add(&entry(&st.name, vec![], vec![(line, if fails > 0 { "error-text" } else { "" })], None));
            }
            body.append(&g.root);
            widgets::scroll(&body).upcast()
        },
    )
    .stack
    .clone()
    .upcast()
}
