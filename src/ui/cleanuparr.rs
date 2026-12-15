// SPDX-License-Identifier: GPL-3.0-only
//! Cleanuparr (CleanuparrScreen.kt): what it removed and struck over 24 hours, 7 or 30 days, its
//! jobs (run one now), recent strikes, events and the health of its connections.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::Api;
use crate::api::cleanuparr::{self, CleanupEvent, CleanupJob, CleanupStats, ClientHealth, Strike};
use crate::data::servers::{Server, ServiceType};
use crate::fmt;
use crate::i18n::{f, t};
use crate::ui::prowlarr::tool::{self, chip_flow, entry, stat_tiles};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

/// "QueueCleaner" → "Queue cleaner"; Cleanuparr's enum names are the only labels it gives.
fn humanize(name: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c.is_uppercase() && prev_lower {
            out.push(' ');
        }
        prev_lower = c.is_lowercase();
        out.extend(c.to_lowercase());
    }
    let mut cs = out.chars();
    cs.next().map(|f| f.to_uppercase().collect::<String>() + cs.as_str()).unwrap_or_default()
}

pub fn open(win: &Window) {
    tool::scaffold(win, "Cleanuparr", ServiceType::Cleanuparr, |w, s| content(w, s, Rc::new(Cell::new(24))));
}

struct Data {
    stats: anyhow::Result<CleanupStats>,
    jobs: Vec<CleanupJob>,
    strikes: Vec<Strike>,
    events: (Vec<CleanupEvent>, i64),
}

fn content(win: &Window, server: &Server, hours: Rc<Cell<i64>>) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.set_vexpand(true);
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.set_vexpand(true);
    let fill: Rc<dyn Fn()> = {
        let (holder, w, s, hours) = (holder.clone(), win.clone(), server.clone(), hours.clone());
        Rc::new(move || {
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            let api = Api::new(&s);
            let h = hours.get();
            let (w2, s2) = (w.clone(), s.clone());
            let hours2 = hours.clone();
            let l = widgets::Loader::new(
                move || {
                    let api = api.clone();
                    async move {
                        let (st, j, sk, ev) = tokio::join!(cleanuparr::stats(&api, h), cleanuparr::jobs(&api), cleanuparr::recent_strikes(&api, 20), cleanuparr::events(&api, 1, 30));
                        if let Err(e) = &st {
                            if j.is_err() && sk.is_err() {
                                anyhow::bail!("{}", crate::ui::util::humanize(e));
                            }
                        }
                        Ok(Data { stats: st, jobs: j.unwrap_or_default(), strikes: sk.unwrap_or_default(), events: ev.unwrap_or_default() })
                    }
                },
                move |d: Data| body(&w2, &s2, &hours2, d),
            );
            holder.append(&l.stack);
        })
    };
    let f2 = fill.clone();
    let h2 = hours.clone();
    outer.append(&widgets::chips(vec![(24i64, t("Last 24 hours").to_string()), (168, t("Last 7 days").into()), (720, t("Last 30 days").into())], Some(hours.get()), move |h| {
        h2.set(h);
        f2();
    }));
    outer.append(&holder);
    fill();
    outer.upcast()
}

fn health_row(h: &ClientHealth) -> gtk::Widget {
    let title = [Some(h.name.clone()), h.kind.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let r = widgets::row(&title, h.error.as_deref(), Some(if h.healthy { "object-select-symbolic" } else { "dialog-error-symbolic" }));
    if !h.healthy {
        r.add_css_class("error-text");
    }
    r.upcast()
}

fn body(win: &Window, server: &Server, _hours: &Rc<Cell<i64>>, d: Data) -> gtk::Widget {
    let b = widgets::column();
    match &d.stats {
        Err(e) => b.append(&tool::summary(&crate::ui::util::humanize(e))),
        Ok(s) => {
            b.append(&stat_tiles(&[
                (t("Removed").into(), s.removals.to_string(), false),
                (t("Strikes").into(), s.strikes.to_string(), false),
                (t("Recovered").into(), s.recovered.to_string(), false),
                (t("Jobs OK").into(), format!("{}/{}", s.jobs_completed, s.job_runs), s.jobs_failed > 0),
            ]));
            // Removals by reason, then strikes by type (marked ⚠).
            let mut chips: Vec<gtk::Label> = s.removals_by_reason.iter().filter(|(_, v)| *v > 0).map(|(k, v)| widgets::chip(&format!("{} {v}", humanize(k)), "")).collect();
            chips.extend(s.strikes_by_type.iter().filter(|(_, v)| *v > 0).map(|(k, v)| widgets::chip(&format!("⚠ {} {v}", humanize(k)), "")));
            if !chips.is_empty() {
                let fb = chip_flow(chips);
                fb.set_margin_start(18);
                fb.set_margin_end(18);
                b.append(&fb);
            }
            let clients: Vec<&ClientHealth> = s.download_clients.iter().chain(s.arr_instances.iter()).collect();
            if !clients.is_empty() {
                let g = Group::new(Some(t("Connections")));
                for c in clients {
                    g.add(&health_row(c));
                }
                b.append(&g.root);
            }
        }
    }
    if !d.jobs.is_empty() {
        let g = Group::new(Some(t("Jobs")));
        for j in d.jobs {
            let sub = [Some(j.status.clone()).filter(|s| !s.is_empty()), j.previous.map(|p| f("last ran {a0}", &[("a0", &fmt::relative(p))])), j.next.map(|n| f("next {a0}", &[("a0", &fmt::relative(n))]))]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            let r = widgets::row(&humanize(&j.name), Some(&sub), None);
            if j.can_trigger() {
                let (w, s, j2) = (win.clone(), server.clone(), j.clone());
                let btn = widgets::icon_button("media-playback-start-symbolic", t("Run now"), move |_| {
                    let (w2, s2, jt) = (w.clone(), s.clone(), j2.job_type.clone());
                    widgets::confirm(&w, &f("Run {a0} now?", &[("a0", &humanize(&j2.name))]), Some(t("It runs once now, as well as on its normal schedule.")), t("Run now"), false, move || {
                        let (api, jt) = (Api::new(&s2), jt.clone());
                        widgets::act(&w2, async move { cleanuparr::trigger(&api, &jt).await }, t("Job started"), || {});
                    });
                });
                btn.set_valign(gtk::Align::Center);
                r.add_suffix(&btn);
            }
            g.add(&r);
        }
        b.append(&g.root);
    }
    if !d.strikes.is_empty() {
        let g = Group::new(Some(t("Recent strikes")));
        for s in d.strikes {
            let line = [Some(humanize(&s.kind)), s.time.map(fmt::relative), s.dry_run.then(|| t("dry run").to_string())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
            g.add(&entry(&s.title, vec![], vec![(line, "")], None));
        }
        b.append(&g.root);
    }
    let (events, total) = d.events;
    if !events.is_empty() {
        let g = Group::new(Some(t("Events")));
        let add = {
            let g = g.clone();
            move |list: &[CleanupEvent]| {
                for e in list {
                    let bad = e.severity.eq_ignore_ascii_case("Error") || e.severity.eq_ignore_ascii_case("Warning");
                    let line = [Some(humanize(&e.kind)), Some(e.severity.clone()).filter(|s| !s.is_empty()), e.time.map(fmt::relative)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                    let row = entry(&e.message, vec![], vec![(line, "")], None);
                    if bad {
                        row.add_css_class("error-text");
                    }
                    g.add(&row);
                }
            }
        };
        add(&events);
        b.append(&g.root);
        let count = Rc::new(Cell::new(events.len() as i64));
        let page = Rc::new(Cell::new(1i64));
        let more = gtk::Button::builder().label(t("Load more")).halign(gtk::Align::Center).margin_top(14).css_classes(["pill"]).visible(count.get() < total).build();
        let (w, s) = (win.clone(), server.clone());
        more.connect_clicked(move |btn| {
            let api = Api::new(&s);
            let next = page.get() + 1;
            let (add, page, count, btn) = (add.clone(), page.clone(), count.clone(), btn.clone());
            widgets::spawn(&w, async move { cleanuparr::events(&api, next, 30).await }, move |(list, t2)| {
                add(&list);
                page.set(next);
                count.set(count.get() + list.len() as i64);
                btn.set_visible(count.get() < t2 && !list.is_empty());
            });
        });
        b.append(&more);
    }
    widgets::scroll(&b).upcast()
}
