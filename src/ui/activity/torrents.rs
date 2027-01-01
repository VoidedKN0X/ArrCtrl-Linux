// SPDX-License-Identifier: GPL-3.0-only
//! The Torrents segment (TorrentsTab.kt) and every action on one torrent (TorrentActions.kt): stop and
//! start, force start, recheck, category, tags, queue position, speed limits, set location with recent
//! folders, share limits and delete.

use std::rc::Rc;

use adw::prelude::*;

use super::{Model, errors_group, on_long_press, on_tap, sheet, sheet_box};
use crate::api::Api;
use crate::api::qbit::{self, LIMIT_GLOBAL, LIMIT_NONE, Move, Torrent, TorrentKind};
use crate::data::recent_paths;
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets::{self as w, Group};
use crate::ui::window::Window;

/// All, Downloading, Seeding, Stopped, Errored.
fn matches(filter: usize, t: &Torrent) -> bool {
    let k = t.kind();
    match filter {
        1 => k == TorrentKind::Downloading || (matches!(k, TorrentKind::Stalled | TorrentKind::Queued) && t.progress < 1.0) || k == TorrentKind::Checking,
        2 => k == TorrentKind::Seeding || (t.progress >= 1.0 && matches!(k, TorrentKind::Stalled | TorrentKind::Queued)),
        3 => k == TorrentKind::Stopped,
        4 => k == TorrentKind::Error,
        _ => true,
    }
}

pub(super) fn state_text(t: &Torrent) -> String {
    let base = match t.kind() {
        TorrentKind::Downloading if t.state.starts_with("meta") || t.state == "forcedMetaDL" => crate::i18n::t("Getting metadata"),
        TorrentKind::Downloading => crate::i18n::t("Downloading"),
        TorrentKind::Seeding => crate::i18n::t("Seeding"),
        TorrentKind::Stopped if t.progress >= 1.0 => crate::i18n::t("Completed"),
        TorrentKind::Stopped => crate::i18n::t("Stopped"),
        TorrentKind::Queued => crate::i18n::t("Queued"),
        TorrentKind::Checking if t.state == "moving" => crate::i18n::t("Moving"),
        TorrentKind::Checking => crate::i18n::t("Checking"),
        TorrentKind::Stalled => crate::i18n::t("Stalled"),
        TorrentKind::Error if t.state == "missingFiles" => crate::i18n::t("Missing files"),
        TorrentKind::Error => crate::i18n::t("Error"),
        TorrentKind::Other => crate::i18n::t("Unknown"),
    };
    if t.force_start { format!("{base} · {}", crate::i18n::t("Forced")) } else { base.to_string() }
}

/// "↓ 1.2 MB/s  ↑ 20 KB/s  Ratio 0.52 · Seeds 3 (10) · Peers 1 (4)"
pub(super) fn speeds_line(t: &Torrent) -> String {
    let rp = f(
        "Ratio {a0} · Seeds {a1} ({a2}) · Peers {a3} ({a4})",
        &[("a0", &fmt::ratio(Some(t.ratio))), ("a1", &t.seeds), ("a2", &t.seeds_total), ("a3", &t.peers), ("a4", &t.peers_total)],
    );
    f("↓ {a0}  ↑ {a1}  {a2}", &[("a0", &fmt::speed(t.dl_speed)), ("a1", &fmt::speed(t.up_speed)), ("a2", &rp)])
}

fn row(t: &Torrent, show_server: bool) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    b.set_margin_top(12);
    b.set_margin_bottom(12);
    b.set_margin_start(14);
    b.set_margin_end(14);
    let k = t.kind();
    let error = k == TorrentKind::Error;
    let color = if error {
        "error"
    } else if matches!(k, TorrentKind::Downloading | TorrentKind::Seeding | TorrentKind::Checking) {
        "on"
    } else {
        ""
    };
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    top.append(&gtk::Label::builder().label(&t.name).xalign(0.0).hexpand(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
    let pct = gtk::Label::builder().label(fmt::percent(t.progress)).css_classes(["status-text"]).valign(gtk::Align::Start).build();
    pct.add_css_class(match color {
        "error" => "error-text",
        "on" => "accent-text",
        _ => "muted",
    });
    top.append(&pct);
    let dot = w::dot(color);
    dot.set_valign(gtk::Align::Start);
    dot.set_margin_top(5);
    top.append(&dot);
    b.append(&top);
    b.append(&w::progress(t.progress, if error { "error" } else if k == TorrentKind::Stopped { "" } else { "accent" }));
    let mut parts = vec![state_text(t), fmt::percent(t.progress)];
    // (A magnet link has no size until its data is there.)
    parts.extend(Some(t.size).filter(|s| *s > 0).map(fmt::bytes));
    if t.progress < 1.0 {
        if let Some(e) = fmt::eta(t.eta) {
            parts.push(e);
        }
    }
    let l = gtk::Label::builder().label(parts.join(" · ")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines() + 1).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "caption"]).build();
    l.add_css_class(if error { "error-text" } else { "dim-label" });
    b.append(&l);
    b.append(&gtk::Label::builder().label(speeds_line(t)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines() + 1).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "caption", "dim-label"]).build());
    if !t.category.is_empty() || !t.tags.is_empty() || show_server {
        let chips = adw::WrapBox::builder().child_spacing(6).line_spacing(4).build();
        if show_server {
            chips.append(&w::chip(&t.server.display_name(), ""));
        }
        if !t.category.is_empty() {
            chips.append(&w::chip(&t.category, "accent"));
        }
        for tag in t.tags.iter().take(3) {
            chips.append(&w::chip(tag, ""));
        }
        b.append(&chips);
    }
    b
}

pub(super) fn render(m: &Rc<Model>) {
    let all = m.torrents.borrow().clone();
    let labels = [t("All"), t("Downloading"), t("Seeding"), t("Stopped"), t("Errored")];
    let items = labels.iter().enumerate().map(|(i, l)| (i, f("{a0} {a1}", &[("a0", l), ("a1", &all.iter().filter(|x| matches(i, x)).count())]))).collect();
    let m2 = m.clone();
    m.body.append(&w::chips(items, Some(m.torrent_filter.get()), move |i| {
        m2.torrent_filter.set(i);
        m2.render();
    }));
    if let Some(g) = errors_group(&m.torrent_errors.borrow()) {
        m.body.append(&g.root);
    }
    if !m.torrents_loaded.get() {
        m.body.append(&w::loading());
        return;
    }
    let shown: Vec<Torrent> = all.into_iter().filter(|x| matches(m.torrent_filter.get(), x)).collect();
    if shown.is_empty() && m.torrent_errors.borrow().is_empty() {
        m.body.append(&w::empty("folder-symbolic", t("No torrents"), Some(t("Nothing matches this filter."))));
        return;
    }
    let g = Group::new(None);
    let multi = m.qbit_servers.len() > 1;
    for tr in shown {
        let r = gtk::ListBoxRow::builder().child(&row(&tr, multi)).activatable(true).build();
        let (w2, sid, hash) = (m.win.clone(), tr.server.id.clone(), tr.hash.clone());
        on_tap(&r, move || super::open_torrent(&w2, &sid, &hash));
        let (m3, key) = (m.clone(), tr.key());
        on_long_press(&r, move || {
            let Some(cur) = m3.torrents.borrow().iter().find(|x| x.key() == key).cloned() else { return };
            let cats = m3.categories.borrow().get(&cur.server.id).cloned().unwrap_or_default();
            let m4 = m3.clone();
            actions_sheet(&m3.win, cur, cats, Rc::new(move || m4.refresh_torrents()), None);
        });
        g.add(&r);
    }
    m.body.append(&g.root);
}

// ---------------------------------------------------------------- actions

/// Runs a qBittorrent call; a toast on failure (409 means queueing is off), `then` on success.
pub(super) fn run(win: &Window, fut: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static, then: impl FnOnce() + 'static) {
    let w = win.clone();
    rt::spawn_local(async move {
        match rt::run(fut).await {
            Ok(()) => then(),
            Err(e) => w.toast(&crate::ui::util::humanize(&e)),
        }
    });
}

type Changed = Rc<dyn Fn()>;

/// Every action on one torrent, as a bottom sheet. `on_changed` after an action succeeds;
/// `on_deleted` after the torrent was removed (defaults to `on_changed`).
pub(super) fn actions_sheet(win: &Window, tr: Torrent, categories: Vec<String>, on_changed: Changed, on_deleted: Option<Changed>) {
    let b = sheet_box();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    b.append(&list);
    let d = sheet(win, &tr.name, &b);
    let h = vec![tr.hash.clone()];
    let item = |icon: &str, label: &str, danger: bool, act: Box<dyn Fn()>| {
        let r = w::button_row(label, None, Some(icon), {
            let d = d.clone();
            move || {
                d.close();
                act()
            }
        });
        if danger {
            r.add_css_class("error-text");
        }
        list.append(&r);
    };
    let api = Api::new(&tr.server);
    let simple = |f: fn(Api, Vec<String>) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>| -> Box<dyn Fn()> {
        let (w2, api, h, c) = (win.clone(), api.clone(), h.clone(), on_changed.clone());
        Box::new(move || {
            let c = c.clone();
            run(&w2, f(api.clone(), h.clone()), move || c())
        })
    };
    if tr.kind().is_stopped() {
        item("media-playback-start-symbolic", t("Start"), false, simple(|a, h| Box::pin(async move { qbit::start(&a, &h).await })));
    } else {
        item("media-playback-pause-symbolic", t("Stop"), false, simple(|a, h| Box::pin(async move { qbit::stop(&a, &h).await })));
    }
    if tr.force_start {
        item("media-seek-forward-symbolic", t("Stop forcing"), false, simple(|a, h| Box::pin(async move { qbit::force_start(&a, &h, false).await })));
    } else {
        item("media-seek-forward-symbolic", t("Force start"), false, simple(|a, h| Box::pin(async move { qbit::force_start(&a, &h, true).await })));
    }
    item("view-refresh-symbolic", t("Recheck"), false, simple(|a, h| Box::pin(async move { qbit::recheck(&a, &h).await })));
    let dlg = |which: u8| -> Box<dyn Fn()> {
        let (w2, tr, cats, c, del) = (win.clone(), tr.clone(), categories.clone(), on_changed.clone(), on_deleted.clone());
        Box::new(move || match which {
            0 => category(&w2, &tr, &cats, c.clone()),
            1 => tags(&w2, &tr, c.clone()),
            2 => queue_position(&w2, &tr, c.clone()),
            3 => speed_limit(&w2, &tr, c.clone()),
            4 => set_location(&w2, &tr, c.clone()),
            5 => share_limits(&w2, &tr, c.clone()),
            _ => delete(&w2, &tr, del.clone().unwrap_or_else(|| c.clone())),
        })
    };
    item("folder-symbolic", t("Category"), false, dlg(0));
    item("user-bookmarks-symbolic", t("Tags"), false, dlg(1));
    item("view-sort-ascending-symbolic", t("Queue position"), false, dlg(2));
    item("network-transmit-receive-symbolic", t("Speed limits"), false, dlg(3));
    item("folder-open-symbolic", t("Set location"), false, dlg(4));
    item("send-to-symbolic", t("Share limits"), false, dlg(5));
    item("user-trash-symbolic", t("Delete"), true, dlg(6));
}

pub(super) fn delete(win: &Window, tr: &Torrent, on_deleted: Changed) {
    let (api, h) = (Api::new(&tr.server), vec![tr.hash.clone()]);
    let w2 = win.clone();
    w::confirm_checks(win, t("Delete torrent?"), Some(&tr.name), vec![(t("Also delete the downloaded files").into(), false)], t("Delete"), true, move |c| {
        let (api, h, files, d) = (api.clone(), h.clone(), c[0], on_deleted.clone());
        run(&w2, async move { qbit::delete(&api, &h, files).await }, move || d());
    });
}

fn category(win: &Window, tr: &Torrent, categories: &[String], c: Changed) {
    let mut opts = vec![(String::new(), t("No category").to_string())];
    opts.extend(categories.iter().map(|x| (x.clone(), x.clone())));
    let (api, h, w2) = (Api::new(&tr.server), vec![tr.hash.clone()], win.clone());
    w::choose(win, t("Category"), None, opts, Some(tr.category.clone()), move |cat| {
        let (api, h, c) = (api.clone(), h.clone(), c.clone());
        run(&w2, async move { qbit::set_category(&api, &h, &cat).await }, move || c());
    });
}

fn tags(win: &Window, tr: &Torrent, c: Changed) {
    let old = tr.tags.clone();
    let (api, h, w2) = (Api::new(&tr.server), vec![tr.hash.clone()], win.clone());
    w::prompt(win, t("Tags"), Some(t("Separate tags with commas")), &tr.tags.join(", "), t("Tags"), t("Save"), gtk::InputPurpose::FreeForm, move |text| {
        let mut wanted: Vec<String> = vec![];
        for x in text.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            if !wanted.contains(&x) {
                wanted.push(x);
            }
        }
        let add: Vec<String> = wanted.iter().filter(|x| !old.contains(x)).cloned().collect();
        let remove: Vec<String> = old.iter().filter(|x| !wanted.contains(x)).cloned().collect();
        let (api, h, c) = (api.clone(), h.clone(), c.clone());
        run(
            &w2,
            async move {
                if !remove.is_empty() {
                    qbit::remove_tags(&api, &h, &remove).await?;
                }
                if !add.is_empty() {
                    qbit::add_tags(&api, &h, &add).await?;
                }
                Ok(())
            },
            move || c(),
        );
    });
}

fn queue_position(win: &Window, tr: &Torrent, c: Changed) {
    let (api, h, w2) = (Api::new(&tr.server), vec![tr.hash.clone()], win.clone());
    let opts = vec![(Move::Top, t("Move to top").to_string()), (Move::Up, t("Move up").into()), (Move::Down, t("Move down").into()), (Move::Bottom, t("Move to bottom").into())];
    w::choose(win, t("Queue position"), Some(t("Only works when queueing is turned on in qBittorrent.")), opts, None, move |mv| {
        let (api, h, c) = (api.clone(), h.clone(), c.clone());
        let w3 = w2.clone();
        rt::spawn_local(async move {
            match rt::run(async move { qbit::move_queue(&api, &h, mv).await }).await {
                Ok(()) => c(),
                Err(e) if qbit::is_conflict(&e) => w3.toast(t("Queueing is turned off in qBittorrent")),
                Err(e) => w3.toast(&crate::ui::util::humanize(&e)),
            }
        });
    });
}

/// A digits-only entry with a label above it.
fn number_entry(b: &gtk::Box, label: &str, value: &str, placeholder: &str) -> gtk::Entry {
    b.append(&gtk::Label::builder().label(label).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["caption-heading"]).build());
    let e = gtk::Entry::builder().text(value).placeholder_text(placeholder).input_purpose(gtk::InputPurpose::Digits).build();
    crate::ui::hint::fits(&e);
    b.append(&e);
    e
}

/// Limits are typed in KB/s; 0 or empty = unlimited.
fn speed_limit(win: &Window, tr: &Torrent, c: Changed) {
    let d = adw::AlertDialog::new(Some(t("Speed limits")), None);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let down = number_entry(&b, t("Download limit (KB/s)"), &super::limits::kb(tr.dl_limit), t("Unlimited"));
    let up = number_entry(&b, t("Upload limit (KB/s)"), &super::limits::kb(tr.up_limit), t("Unlimited"));
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Save"))]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_close_response("cancel");
    let (was_down, was_up) = (tr.dl_limit, tr.up_limit);
    let entries = [&down, &up].map(|e| e.clone());
    let values = move || {
        // (Both, so that each wrong one is marked.)
        let (down, up) = (super::limits::limit(&down, was_down), super::limits::limit(&up, was_up));
        Some((down?, up?))
    };
    for e in &entries {
        let (d, values) = (d.downgrade(), values.clone());
        e.connect_changed(move |_| {
            let right = values().is_some();
            if let Some(d) = d.upgrade() {
                d.set_response_enabled("ok", right);
            }
        });
    }
    let (api, h, w2) = (Api::new(&tr.server), vec![tr.hash.clone()], win.clone());
    d.connect_response(None, move |_, r| {
        if r != "ok" {
            return;
        }
        let Some((dl, ul)) = values() else { return };
        let (api, h, c) = (api.clone(), h.clone(), c.clone());
        run(
            &w2,
            async move {
                qbit::set_download_limit(&api, &h, dl).await?;
                qbit::set_upload_limit(&api, &h, ul).await
            },
            move || c(),
        );
    });
    d.present(Some(win.widget()));
}

/// Set location: moves the files to another folder on the qBittorrent machine; recent folders (per
/// server, newest first) fill the field in.
fn set_location(win: &Window, tr: &Torrent, c: Changed) {
    let d = adw::AlertDialog::new(Some(t("Set location")), Some(&tr.name));
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    b.append(&gtk::Label::builder().label(t("Folder on the qBittorrent machine")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["caption-heading"]).build());
    let e = gtk::Entry::builder().text(tr.save_path.clone().unwrap_or_default()).input_purpose(gtk::InputPurpose::Url).build();
    b.append(&e);
    b.append(&w::text(t("The files are moved there. qBittorrent creates the folder if needed and turns automatic management off for this torrent."), &["caption", "dim-label"]));
    let recent_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    b.append(&recent_box);
    let sid = tr.server.id.clone();
    fill_recent(&recent_box, &e, &sid);
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Move"))]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_close_response("cancel");
    let current = tr.save_path.clone().unwrap_or_default();
    let d2 = d.clone();
    let update = move |e: &gtk::Entry| {
        let v = e.text().trim().to_string();
        d2.set_response_enabled("ok", !v.is_empty() && v != current);
    };
    update(&e);
    e.connect_changed(update);
    let (api, h, w2) = (Api::new(&tr.server), vec![tr.hash.clone()], win.clone());
    d.connect_response(None, move |_, r| {
        if r != "ok" {
            return;
        }
        let target = e.text().trim().to_string();
        let (api, h, c, w3, sid, tg) = (api.clone(), h.clone(), c.clone(), w2.clone(), sid.clone(), target.clone());
        rt::spawn_local(async move {
            match rt::run(async move { qbit::set_location(&api, &h, &tg).await }).await {
                Ok(()) => {
                    recent_paths::add(&sid, &target);
                    w3.toast(t("Moving files"));
                    c();
                }
                Err(e) if qbit::is_conflict(&e) => w3.toast(t("qBittorrent couldn't create that folder")),
                Err(e) => w3.toast(&crate::ui::util::humanize(&e)),
            }
        });
    });
    d.present(Some(win.widget()));
}

/// The recent folders under the field; tap one to fill it in, or forget it.
fn fill_recent(rb: &gtk::Box, e: &gtk::Entry, sid: &str) {
    while let Some(c) = rb.first_child() {
        rb.remove(&c);
        crate::ui::release::removed(&c);
    }
    let recent = recent_paths::get(sid);
    if recent.is_empty() {
        return;
    }
    rb.append(&gtk::Label::builder().label(t("Recent folders")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["caption-heading"]).margin_top(6).build());
    for p in recent {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let pick = gtk::Button::builder().css_classes(["flat"]).hexpand(true).build();
        pick.set_child(Some(&crate::ui::widgets::wraps(adw::ButtonContent::builder().label(&p).icon_name("document-open-recent-symbolic").halign(gtk::Align::Start).build())));
        let (e2, p2) = (e.clone(), p.clone());
        pick.connect_clicked(move |_| e2.set_text(&p2));
        let (rb2, e3, sid2) = (rb.clone(), e.clone(), sid.to_string());
        let forget = w::icon_button("window-close-symbolic", t("Forget this folder"), move |_| {
            recent_paths::remove(&sid2, &p);
            fill_recent(&rb2, &e3, &sid2);
        });
        row.append(&pick);
        row.append(&forget);
        rb.append(&row);
    }
}

/// Share limits: ratio, seeding time and inactive seeding time, each Global, Unlimited or a value.
fn share_limits(win: &Window, tr: &Torrent, c: Changed) {
    let d = adw::AlertDialog::new(Some(t("Share limits")), None);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    // 0 = global, 1 = unlimited, 2 = a value.
    let mode = |v: f64| if v <= LIMIT_GLOBAL as f64 { 0 } else if v < 0.0 { 1 } else { 2 };
    let check: Rc<std::cell::RefCell<Option<Rc<dyn Fn()>>>> = Rc::default();
    let field = |label: &str, v: f64, text: String| -> (Rc<std::cell::Cell<usize>>, gtk::Entry) {
        b.append(&gtk::Label::builder().label(label).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["caption-heading"]).margin_top(4).build());
        let m = Rc::new(std::cell::Cell::new(mode(v)));
        let e = gtk::Entry::builder().text(text).input_purpose(gtk::InputPurpose::Number).visible(m.get() == 2).build();
        let (m2, e2, ch) = (m.clone(), e.clone(), check.clone());
        b.append(&w::chips(vec![(0usize, t("Global").to_string()), (1, t("Unlimited").into()), (2, t("Set").into())], Some(m.get()), move |x| {
            m2.set(x);
            e2.set_visible(x == 2);
            if let Some(f) = ch.borrow().clone() {
                f();
            }
        }));
        let ch = check.clone();
        e.connect_changed(move |_| {
            if let Some(f) = ch.borrow().clone() {
                f();
            }
        });
        b.append(&e);
        (m, e)
    };
    let (rm, re) = field(t("Ratio"), tr.ratio_limit, if tr.ratio_limit >= 0.0 { format!("{:.2}", tr.ratio_limit) } else { String::new() });
    let (sm, se) = field(t("Seeding time (minutes)"), tr.seeding_time_limit as f64, if tr.seeding_time_limit >= 0 { tr.seeding_time_limit.to_string() } else { String::new() });
    let (im, ie) = field(t("Inactive seeding time (minutes)"), tr.inactive_seeding_time_limit as f64, if tr.inactive_seeding_time_limit >= 0 { tr.inactive_seeding_time_limit.to_string() } else { String::new() });
    b.append(&w::text(t("Global uses qBittorrent's own share limits. What happens when a limit is reached is set in qBittorrent."), &["caption", "dim-label"]));
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Save"))]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_close_response("cancel");
    let values = Rc::new(move || -> Option<(f64, f64, f64)> {
        let pick = |m: usize, custom: Option<f64>| -> Option<f64> {
            match m {
                0 => Some(LIMIT_GLOBAL as f64),
                1 => Some(LIMIT_NONE as f64),
                _ => custom,
            }
        };
        let minutes = |e: &gtk::Entry| e.text().trim().parse::<i64>().ok().filter(|v| (0..=525_600).contains(v)).map(|v| v as f64);
        Some((
            pick(rm.get(), re.text().replace(',', ".").trim().parse::<f64>().ok().filter(|v| (0.0..=9998.0).contains(v)))?,
            pick(sm.get(), minutes(&se))?,
            pick(im.get(), minutes(&ie))?,
        ))
    });
    let (d2, v2) = (d.clone(), values.clone());
    let validate: Rc<dyn Fn()> = Rc::new(move || d2.set_response_enabled("ok", v2().is_some()));
    validate();
    check.replace(Some(validate));
    let (api, h, w2) = (Api::new(&tr.server), tr.hash.clone(), win.clone());
    d.connect_response(None, move |_, r| {
        if r != "ok" {
            return;
        }
        let Some((ratio, seed, idle)) = values() else { return };
        let (api, h, c) = (api.clone(), h.clone(), c.clone());
        run(&w2, async move { qbit::set_share_limits(&api, &h, ratio, seed as i64, idle as i64).await }, move || c());
    });
    d.present(Some(win.widget()));
}
