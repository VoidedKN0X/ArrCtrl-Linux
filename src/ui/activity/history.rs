// SPDX-License-Identifier: GPL-3.0-only
//! The History segment (HistoryTab.kt): what Radarr, Sonarr and Lidarr did, newest first, filtered by
//! kind, with Load more. Tapping an event opens its movie, series or artist.

use std::rc::Rc;

use adw::prelude::*;

use super::{Model, errors_group, on_tap};
use crate::api::arr::{HistoryItem, HistoryKind};
use crate::data::servers::ServiceType;
use crate::fmt;
use crate::i18n::t;
use crate::ui::widgets::{self as w, Group};

const FILTERS: [Option<HistoryKind>; 5] = [None, Some(HistoryKind::Grabbed), Some(HistoryKind::Imported), Some(HistoryKind::Failed), Some(HistoryKind::Deleted)];

fn label(k: HistoryKind) -> &'static str {
    match k {
        HistoryKind::Grabbed => t("Grabbed"),
        HistoryKind::Imported => t("Imported"),
        HistoryKind::Failed => t("Failed"),
        HistoryKind::Deleted => t("Deleted"),
        HistoryKind::Renamed => t("Renamed"),
        HistoryKind::Ignored => t("Ignored"),
        HistoryKind::Other => t("Event"),
    }
}

fn icon(k: HistoryKind) -> &'static str {
    match k {
        HistoryKind::Grabbed => "folder-download-symbolic",
        HistoryKind::Imported => "object-select-symbolic",
        HistoryKind::Failed => "dialog-error-symbolic",
        HistoryKind::Deleted => "user-trash-symbolic",
        HistoryKind::Renamed => "document-edit-symbolic",
        HistoryKind::Ignored => "process-stop-symbolic",
        HistoryKind::Other => "dialog-information-symbolic",
    }
}

fn row(h: &HistoryItem, show_server: bool) -> gtk::Box {
    let bad = h.kind == HistoryKind::Failed;
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    r.set_margin_top(10);
    r.set_margin_bottom(10);
    r.set_margin_start(14);
    r.set_margin_end(14);
    let img = gtk::Image::from_icon_name(icon(h.kind));
    img.set_valign(gtk::Align::Start);
    img.set_margin_top(2);
    img.add_css_class(if bad { "error-text" } else { "accent-text" });
    img.set_tooltip_text(Some(label(h.kind)));
    r.append(&img);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_hexpand(true);
    col.append(&gtk::Label::builder().label(&h.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
    let parts: Vec<String> = [Some(label(h.kind).to_string()), h.detail.clone(), h.date.map(fmt::relative), show_server.then(|| h.server.display_name())].into_iter().flatten().collect();
    let sub = gtk::Label::builder().label(parts.join(" · ")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption"]).build();
    sub.add_css_class(if bad { "error-text" } else { "dim-label" });
    col.append(&sub);
    if let Some(rel) = h.release.as_ref().filter(|r| **r != h.title) {
        col.append(&gtk::Label::builder().label(rel).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label"]).build());
    }
    if bad {
        if let Some(reason) = &h.reason {
            col.append(&w::text(reason, &["caption", "error-text"]));
        }
    }
    if let Some(q) = &h.quality {
        let c = w::chip(q, "");
        c.set_halign(gtk::Align::Start);
        col.append(&c);
    }
    r.append(&col);
    r
}

pub(super) fn render(m: &Rc<Model>) {
    let items: Vec<(usize, String)> = FILTERS.iter().enumerate().map(|(i, k)| (i, k.map(label).unwrap_or(t("All")).to_string())).collect();
    let m2 = m.clone();
    m.body.append(&w::chips(items, Some(m.history_filter.get()), move |i| {
        m2.history_filter.set(i);
        m2.render();
    }));
    if let Some(g) = errors_group(&m.history_errors.borrow()) {
        m.body.append(&g.root);
    }
    if !m.history_loaded.get() {
        m.body.append(&w::loading());
        return;
    }
    let filter = FILTERS[m.history_filter.get()];
    let shown: Vec<HistoryItem> = m.history.borrow().iter().filter(|h| filter.is_none_or(|k| h.kind == k)).cloned().collect();
    if shown.is_empty() && m.history_end.get() {
        m.body.append(&w::empty("document-open-recent-symbolic", t("No history yet"), None));
    }
    if !shown.is_empty() {
        let g = Group::new(None);
        let multi = m.arr_servers.len() > 1;
        for h in shown {
            let r = gtk::ListBoxRow::builder().child(&row(&h, multi)).activatable(h.media_id.is_some()).build();
            if let Some(id) = h.media_id {
                let (win, sid, kind) = (m.win.clone(), h.server.id.clone(), h.server.kind);
                on_tap(&r, move || match kind {
                    ServiceType::Sonarr => crate::ui::series::open_series(&win, &sid, id),
                    ServiceType::Lidarr => crate::ui::music::open_artist(&win, &sid, id),
                    _ => crate::ui::movies::open_movie(&win, &sid, id),
                });
            }
            g.add(&r);
        }
        m.body.append(&g.root);
    }
    if !m.history_end.get() {
        let more: gtk::Widget = if m.history_loading.get() {
            let s = adw::Spinner::new();
            s.set_size_request(24, 24);
            s.upcast()
        } else {
            let b = gtk::Button::builder().label(t("Load more")).css_classes(["pill"]).build();
            let m3 = m.clone();
            b.connect_clicked(move |_| m3.load_history(false));
            b.upcast()
        };
        more.set_halign(gtk::Align::Center);
        more.set_margin_top(16);
        m.body.append(&more);
    }
}
