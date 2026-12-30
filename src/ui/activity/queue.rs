// SPDX-License-Identifier: GPL-3.0-only
//! The Queue segment (QueueTab.kt): downloads Radarr, Sonarr and Lidarr are tracking, the ones that
//! need attention first; tap one for its details, manual import and removing it.

use std::rc::Rc;

use adw::prelude::*;

use super::{Model, detail, errors_group, sheet, sheet_box};
use crate::api::Api;
use crate::api::arr::{self, QueueItem};
use crate::fmt;
use crate::i18n::{f, t};
use crate::ui::widgets::{self as w, Group};

pub(super) fn status_text(q: &QueueItem) -> &'static str {
    match () {
        _ if q.tracked_state == "importBlocked" => t("Import blocked"),
        _ if q.tracked_state == "importPending" => t("Waiting to import"),
        _ if q.tracked_state == "importing" => t("Importing"),
        _ if q.tracked_state == "failedPending" || q.status == "failed" => t("Failed"),
        _ if q.status == "paused" => t("Paused"),
        _ if q.status == "queued" => t("Queued"),
        _ if q.status == "delay" => t("Delayed"),
        _ if q.status == "completed" => t("Completed"),
        _ if q.status == "downloadClientUnavailable" => t("Download client unavailable"),
        _ if q.status == "warning" => t("Warning"),
        _ => t("Downloading"),
    }
}

/// Accent while it's moving, red when it needs you, grey when it's waiting.
fn color(q: &QueueItem) -> &'static str {
    if q.has_warning() {
        "error"
    } else if matches!(q.status.as_str(), "paused" | "queued" | "delay") {
        ""
    } else {
        "on"
    }
}

fn row(q: &QueueItem, show_server: bool) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    b.set_margin_top(12);
    b.set_margin_bottom(12);
    b.set_margin_start(14);
    b.set_margin_end(14);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let icon = gtk::Image::from_icon_name(q.server.kind.icon());
    icon.add_css_class("dim-label");
    top.append(&icon);
    top.append(&gtk::Label::builder().label(&q.title).xalign(0.0).hexpand(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
    if q.has_warning() {
        let warn = gtk::Image::from_icon_name("dialog-warning-symbolic");
        warn.add_css_class("error-text");
        warn.set_tooltip_text(Some(t("Needs attention")));
        top.append(&warn);
    }
    let c = color(q);
    let pct = gtk::Label::builder().label(fmt::percent(q.progress())).css_classes(["status-text"]).build();
    pct.add_css_class(match c {
        "error" => "error-text",
        "on" => "accent-text",
        _ => "muted",
    });
    top.append(&pct);
    top.append(&w::dot(c));
    b.append(&top);
    let sub: Vec<String> = [q.detail.clone(), show_server.then(|| q.server.display_name())].into_iter().flatten().collect();
    if !sub.is_empty() {
        b.append(&gtk::Label::builder().label(sub.join(" · ")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label"]).build());
    }
    b.append(&w::progress(q.progress(), if q.has_warning() { "error" } else { "accent" }));
    let line = adw::WrapBox::builder().child_spacing(8).line_spacing(4).build();
    if let Some(ql) = &q.quality {
        line.append(&w::chip(ql, ""));
    }
    let mut parts = vec![status_text(q).to_string(), fmt::bytes(q.size)];
    if let Some(e) = fmt::eta(q.eta_seconds) {
        parts.push(f("{a0} left", &[("a0", &e)]));
    }
    let l = gtk::Label::builder().label(parts.join(" · ")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).css_classes(["mono", "caption"]).build();
    l.add_css_class(if q.has_warning() { "error-text" } else { "dim-label" });
    line.append(&l);
    b.append(&line);
    if let Some(m) = q.messages.first() {
        b.append(&w::text(m, &["caption", "error-text"]));
    }
    b
}

pub(super) fn render(m: &Rc<Model>) {
    if let Some(g) = errors_group(&m.queue_errors.borrow()) {
        m.body.append(&g.root);
    }
    let items = m.queue.borrow().clone();
    if !m.queue_loaded.get() {
        m.body.append(&w::loading());
        return;
    }
    if m.all_live() && !items.is_empty() {
        // Every server is connected live: the list follows the servers instead of a timer.
        let live = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        live.set_margin_start(22);
        live.set_margin_top(6);
        live.append(&w::dot("on"));
        live.append(&w::label(t("Live: updates as your servers report them")));
        m.body.append(&live);
    }
    if items.is_empty() && m.queue_errors.borrow().is_empty() {
        m.body.append(&w::empty("object-select-symbolic", t("Nothing in the queue"), Some(t("Downloads that Radarr, Sonarr and Lidarr are tracking show up here."))));
        return;
    }
    let g = Group::new(None);
    let multi = m.arr_servers.len() > 1;
    for q in items {
        let r = gtk::ListBoxRow::builder().child(&row(&q, multi)).activatable(true).build();
        let m2 = m.clone();
        let key = q.key();
        super::on_tap(&r, move || open_sheet(&m2, &key));
        g.add(&r);
    }
    m.body.append(&g.root);
}

/// The download's details, manual import and removing it (QueueSheet).
fn open_sheet(m: &Rc<Model>, key: &str) {
    let Some(q) = m.queue.borrow().iter().find(|x| x.key() == key).cloned() else { return };
    let win = m.win.clone();
    let b = sheet_box();
    b.append(&gtk::Label::builder().label(&q.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["title-3"]).build());
    if let Some(d) = &q.detail {
        b.append(&w::text(d, &["dim-label"]));
    }
    b.append(&w::text(&q.release, &["caption", "dim-label"]));
    b.append(&w::progress(q.progress(), ""));
    b.append(&detail(t("Status"), status_text(&q)));
    b.append(&detail(t("Progress"), &format!("{} / {}", fmt::bytes(q.size - q.size_left), fmt::bytes(q.size))));
    if let Some(e) = fmt::eta(q.eta_seconds) {
        b.append(&detail(t("Time left"), &e));
    }
    for (label, v) in [(t("Quality"), &q.quality), (t("Client"), &q.client), (t("Indexer"), &q.indexer), (t("Protocol"), &q.protocol)] {
        if let Some(v) = v {
            b.append(&detail(label, v));
        }
    }
    b.append(&detail(t("Server"), &q.server.display_name()));
    if let Some(p) = &q.output_path {
        b.append(&detail(t("Path"), p));
    }
    let mut msgs = q.messages.clone();
    if let Some(e) = &q.error_message {
        if !msgs.contains(e) {
            msgs.push(e.clone());
        }
    }
    for msg in msgs {
        b.append(&w::text(&msg, &["caption", "error-text"]));
    }
    let d = sheet(&win, &q.title, &b);
    if q.can_manual_import() {
        let btn = gtk::Button::builder().css_classes(["suggested-action"]).margin_top(6).build();
        btn.set_child(Some(&crate::ui::widgets::wraps(adw::ButtonContent::builder().label(t("Manual import")).icon_name("document-send-symbolic").build())));
        let (d2, w2, q2) = (d.clone(), win.clone(), q.clone());
        btn.connect_clicked(move |_| {
            d2.close();
            super::open_manual_import(&w2, &q2.server.id, q2.download_id.as_deref().unwrap_or(""), &q2.title);
        });
        b.append(&btn);
    }
    let rm = gtk::Button::builder().build();
    rm.set_child(Some(&crate::ui::widgets::wraps(adw::ButtonContent::builder().label(t("Remove from queue")).icon_name("user-trash-symbolic").build())));
    let m2 = m.clone();
    rm.connect_clicked(move |_| confirm_remove(&m2, &q, &d));
    b.append(&rm);
}

fn confirm_remove(m: &Rc<Model>, q: &QueueItem, sheet: &adw::Dialog) {
    let d = adw::AlertDialog::new(Some(&f("Remove {a0}?", &[("a0", &q.title)])), None);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let from_client = gtk::CheckButton::builder().label(t("Also remove it from the download client")).active(true).build();
    let blocklist = gtk::CheckButton::builder().label(t("Add the release to the blocklist")).build();
    let skip = gtk::CheckButton::builder().label(t("Don't search for a replacement")).visible(false).build();
    [&from_client, &blocklist, &skip].into_iter().for_each(crate::ui::widgets::wrap_check);
    let s2 = skip.clone();
    blocklist.connect_toggled(move |b| s2.set_visible(b.is_active()));
    for c in [&from_client, &blocklist, &skip] {
        if let Some(l) = c.child().and_downcast::<gtk::Label>() {
            l.set_wrap(true);
        }
        col.append(c);
    }
    d.set_extra_child(Some(&col));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Remove"))]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
    d.set_close_response("cancel");
    let (m2, q2, sh) = (m.clone(), q.clone(), sheet.clone());
    d.connect_response(None, move |_, r| {
        if r != "ok" {
            return;
        }
        let (fc, bl, sk) = (from_client.is_active(), blocklist.is_active(), skip.is_active());
        let api = Api::new(&q2.server);
        let id = q2.id;
        let (m3, sh2) = (m2.clone(), sh.clone());
        w::act(&m2.win, async move { arr::remove_from_queue(&api, id, fc, bl, sk).await }, t("Removed from the queue"), move || {
            sh2.close();
            m3.refresh_queue();
        });
    });
    d.present(Some(m.win.widget()));
}
