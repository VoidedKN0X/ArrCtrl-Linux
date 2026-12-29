// SPDX-License-Identifier: GPL-3.0-only
//! System health (HealthScreen.kt): warnings and disk space from every server in one place.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::health::{ServerHealth, Severity, check_health};
use crate::api::test::{TestResult, result_text};
use crate::data::{prefs, servers};
use crate::data::servers::Server;
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::widgets::{self as w, Group};
use crate::ui::window::Window;

/// A server that couldn't be reached, with the reason (ServerErrorCard).
pub fn server_error(server: &Server, r: &TestResult) -> gtk::Widget {
    let g = Group::new(None);
    let row = w::row(&server.display_name(), Some(&result_text(r, server.kind)), Some("dialog-warning-symbolic"));
    row.add_css_class("error");
    g.add(&row);
    g.root.upcast()
}

fn build(win: &Window, body: &gtk::Box, results: &[ServerHealth], rerender: Rc<dyn Fn()>) {
    while let Some(c) = body.first_child() {
        body.remove(&c);
        crate::ui::release::removed(&c);
    }
    let threshold = prefs::load().disk_warn_percent;
    let count: usize = results.iter().map(|h| h.problem_count(threshold)).sum();
    // The summary card.
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    card.add_css_class("ctrl-card");
    card.set_margin_start(12);
    card.set_margin_end(12);
    card.set_margin_top(8);
    let icon = gtk::Image::from_icon_name(if count == 0 { "security-high-symbolic" } else { "dialog-warning-symbolic" });
    icon.add_css_class(if count == 0 { "ok-text" } else { "error-text" });
    card.append(&icon);
    let title = if count == 0 { t("Everything looks healthy").to_string() } else { p("{n} problem", "{n} problems", count as i64, &[]) };
    card.append(&gtk::Label::builder().label(title).css_classes(["heading"]).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build());
    if count > 0 {
        card.add_css_class("chip-error");
    }
    body.append(&card);
    let g = Group::new(None);
    let opts = [5u32, 10, 15, 20, 25].iter().map(|v| (*v, f("{a0}%", &[("a0", v)]))).collect();
    g.add(&w::choice_row(win, t("Warn when free disk space is below"), Some("drive-harddisk-symbolic"), opts, threshold, move |v| {
        prefs::update(|p| p.disk_warn_percent = v);
        rerender();
    }));
    body.append(&g.root);
    for h in results {
        let low = h.low_disks(threshold);
        let ok = h.failure.is_none() && h.problems.iter().all(|p| p.severity == Severity::Notice) && low.is_empty();
        let g = Group::new(Some(&h.server.display_name()));
        let head = w::row(&h.server.display_name(), Some(h.server.kind.label()), Some(h.server.kind.icon()));
        let st = gtk::Image::from_icon_name(if ok { "security-high-symbolic" } else { "dialog-error-symbolic" });
        st.add_css_class(if ok { "ok-text" } else { "error-text" });
        head.add_suffix(&st);
        g.add(&head);
        if let Some(f) = &h.failure {
            let r = w::row(&result_text(f, h.server.kind), None, Some("network-error-symbolic"));
            r.add_css_class("error-text");
            g.add(&r);
        }
        if h.failure.is_none() && h.problems.is_empty() && h.disks.is_empty() {
            g.add(&w::row(t("No issues"), None, None));
        }
        let mut problems = h.problems.clone();
        problems.sort_by_key(|p| p.severity);
        for p in problems {
            let icon = match p.severity {
                Severity::Error => "dialog-error-symbolic",
                Severity::Warning => "dialog-warning-symbolic",
                Severity::Notice => "dialog-information-symbolic",
            };
            let text = match &p.source {
                Some(s) => format!("{} ({s})", p.message),
                None => p.message.clone(),
            };
            // Only real web links: the address comes from the server.
            let link = p.wiki_url.clone().filter(|u| u.to_lowercase().starts_with("http://") || u.to_lowercase().starts_with("https://"));
            let r = match link {
                Some(u) => {
                    let w2 = win.clone();
                    let r = w::button_row(&text, None, Some(icon), move || w::open_url(&w2, &u));
                    r.add_suffix(&gtk::Image::from_icon_name("web-browser-symbolic"));
                    r
                }
                None => w::row(&text, None, Some(icon)),
            };
            r.set_title_lines(0);
            g.add(&r);
        }
        for d in &h.disks {
            let is_low = low.contains(&d);
            let mut sub = f("{a0} free of {a1}", &[("a0", &fmt::bytes(d.free)), ("a1", &fmt::bytes(d.total))]);
            if is_low {
                sub = format!("{sub}\n{}", f("Less than {a0}% free", &[("a0", &threshold)]));
            }
            let name = d.label.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| d.path.clone());
            let r = w::row(&name, Some(&sub), Some("drive-harddisk-symbolic"));
            let bar = w::progress(1.0 - d.free_fraction(), if is_low { "error" } else { "accent" });
            bar.set_size_request(80, -1);
            r.add_suffix(&bar);
            if is_low {
                r.add_css_class("error-text");
            }
            g.add(&r);
        }
        body.append(&g.root);
    }
}

pub fn open(win: &Window) {
    let stack = gtk::Stack::new();
    let body = w::column();
    stack.add_named(&w::loading(), Some("loading"));
    stack.add_named(&w::scroll(&body), Some("content"));
    stack.add_named(&w::empty("dialog-information-symbolic", t("Add a server to see its health here."), None), Some("empty"));
    let (page, header) = w::page(t("System health"), &stack);
    let results: Rc<RefCell<Vec<ServerHealth>>> = Rc::new(RefCell::new(vec![]));
    let render: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let (win, body, results, holder) = (win.clone(), body.clone(), results.clone(), render.clone());
        render.replace(Some(Rc::new(move || {
            // An answer that comes after the screen has closed has nothing to draw.
            let Some(again) = holder.borrow().clone() else { return };
            build(&win, &body, &results.borrow(), again);
        })));
        // The closure holds itself through render: let go of it when the screen closes (release.rs).
        crate::ui::release::on_close(&stack, { let c = render.clone(); move || drop(c.take()) });
    }
    let load = {
        let (stack, results, render) = (stack.clone(), results.clone(), render.clone());
        Rc::new(move || {
            let list = servers::all();
            if list.is_empty() {
                stack.set_visible_child_name("empty");
                return;
            }
            if results.borrow().is_empty() {
                stack.set_visible_child_name("loading");
            }
            let (stack, results, render) = (stack.clone(), results.clone(), render.clone());
            let pct = prefs::load().disk_warn_percent;
            rt::spawn_local(async move {
                let r = rt::run(check_health(list, pct)).await;
                results.replace(r);
                if let Some(f) = render.borrow().clone() {
                    f();
                }
                stack.set_visible_child_name("content");
            });
        })
    };
    let l2 = load.clone();
    header.pack_end(&w::icon_button("view-refresh-symbolic", t("Retry"), move |_| l2()));
    let l3 = load.clone();
    servers::watch(&stack, move || l3());
    load();
    win.push(&page);
}
