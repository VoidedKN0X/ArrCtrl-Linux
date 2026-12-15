// SPDX-License-Identifier: GPL-3.0-only
//! The Notifications screen (NotificationsScreen.kt): on/off, background checks, instant wake-ups
//! through your ntfy server, check now, which events and servers, and the active downloads notification.

use adw::prelude::*;

use crate::data::{prefs, servers};
use crate::i18n::{f, p, t};
use crate::notify::{self, Event, PushState};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

const INTERVALS: [u32; 5] = [15, 30, 60, 180, 0];

pub fn interval_label(minutes: u32) -> String {
    match minutes {
        0 => t("Never (only when woken by push)").into(),
        m if m < 60 => f("Every {a0} minutes", &[("a0", &m)]),
        m => p("Every hour", "Every {n} hours", (m / 60) as i64, &[]),
    }
}

/// Splits a push address into the ntfy server and topic that services with an ntfy option ask for.
fn ntfy_parts(endpoint: &str) -> Option<(String, String)> {
    let u = url::Url::parse(endpoint).ok()?;
    let topic = u.path_segments()?.next_back()?.to_string();
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some((format!("{}://{}{}", u.scheme(), u.host_str()?, port), topic))
}

pub fn open(win: &Window) {
    let body = widgets::column();
    let (page, _) = widgets::page(t("Notifications"), &widgets::scroll(&body));
    fill(win, &body);
    let (w, b) = (win.clone(), body.clone());
    notify::watch(&body, move || fill(&w, &b));
    win.push(&page);
}

fn update(f: impl FnOnce(&mut prefs::Prefs)) {
    prefs::update(f);
    notify::apply();
}

fn fill(win: &Window, body: &gtk::Box) {
    while let Some(c) = body.first_child() {
        body.remove(&c);
        crate::ui::release::removed(&c);
    }
    let s = prefs::load();
    let g = Group::new(None).with_footer(t("ArrCtrl checks your servers itself and tells you what's new. Nothing goes through any outside service."));
    let b2 = body.clone();
    let w2 = win.clone();
    g.add(&widgets::switch_row(t("Notifications"), Some(&crate::ui::settings::notifications_summary()), Some("preferences-system-notifications-symbolic"), s.notify_enabled, move |on| {
        if on {
            // Start from a clean slate so turning notifications on doesn't report everything that already happened.
            notify::reset_seen();
        }
        update(|p| p.notify_enabled = on);
        if on {
            notify::check_now(false);
        }
        let (w, b) = (w2.clone(), b2.clone());
        gtk::glib::idle_add_local_once(move || fill(&w, &b));
    }));
    body.append(&g.root);
    if !s.notify_enabled {
        return;
    }

    let how = Group::new(Some(t("How ArrCtrl finds out"))).with_footer(t("Background checks run while ArrCtrl is open or in the background (it starts at login while notifications are on). With ntfy, your servers wake ArrCtrl the moment something happens; ArrCtrl then checks and notifies you. The README explains how to point each service at the address below."));
    how.add(&widgets::switch_row(t("Run in the background"), Some(t("Keeps ArrCtrl running after you close it, and starts it when you log in. Off: no checks, push or download updates while it's closed.")), Some("system-run-symbolic"), s.run_in_background, |on| update(|p| p.run_in_background = on)));
    how.add(&widgets::choice_row(win, t("Check in the background"), Some("preferences-system-time-symbolic"), INTERVALS.iter().map(|m| (*m, interval_label(*m))).collect(), s.notify_interval, |v| update(|p| p.notify_interval = v)));
    // ntfy
    let state = notify::push_state();
    let sub = if s.push_enabled {
        match state {
            PushState::Connected => t("On. Give your servers the address below"),
            PushState::Unavailable => t("ntfy temporarily unavailable: its server can't be reached. Your address stays the same, and background checks keep running."),
            _ if s.push_server.is_empty() => t("Enter your ntfy server below"),
            _ => t("Connecting to your ntfy server…"),
        }
    } else {
        t("Your servers wake ArrCtrl through your own ntfy server")
    };
    let (w2, b2) = (win.clone(), body.clone());
    how.add(&widgets::switch_row(t("Instant with ntfy"), Some(sub), Some("network-transmit-receive-symbolic"), s.push_enabled, move |on| {
        update(|p| {
            p.push_enabled = on;
            if on && p.push_topic.is_empty() {
                p.push_topic = notify::new_topic();
            }
        });
        let (w, b) = (w2.clone(), b2.clone());
        gtk::glib::idle_add_local_once(move || fill(&w, &b));
    }));
    if s.push_enabled {
        let server = widgets::entry_row(t("ntfy server"), &s.push_server);
        server.set_input_purpose(gtk::InputPurpose::Url);
        server.set_show_apply_button(true);
        let (w2, b2) = (win.clone(), body.clone());
        server.connect_apply(move |e| match crate::data::servers::urls::normalise(&e.text()) {
            Some(u) => {
                update(|p| p.push_server = u.clone());
                let (w, b) = (w2.clone(), b2.clone());
                gtk::glib::idle_add_local_once(move || fill(&w, &b));
            }
            None => w2.toast(t("That isn't a valid web address")),
        });
        how.add(&server);
        if let Some(endpoint) = s.push_endpoint() {
            let w = win.clone();
            let e2 = endpoint.clone();
            let r = widgets::button_row(t("Push address"), Some(&endpoint), Some("edit-copy-symbolic"), move || widgets::copy(&w, &e2));
            how.add(&r);
            if let Some((srv, topic)) = ntfy_parts(&endpoint) {
                let w = win.clone();
                let s2 = srv.clone();
                how.add(&widgets::button_row(t("ntfy server"), Some(&srv), None, move || widgets::copy(&w, &s2)));
                let w = win.clone();
                let t2 = topic.clone();
                how.add(&widgets::button_row(t("ntfy topic"), Some(&topic), None, move || widgets::copy(&w, &t2)));
            }
            let w = win.clone();
            how.add(&widgets::button_row(t("Send a test wake-up"), Some(t("Posts to the push address, like your servers will, so ArrCtrl checks straight away")), Some("mail-send-symbolic"), move || {
                let e = endpoint.clone();
                let w2 = w.clone();
                crate::rt::spawn_local(async move {
                    let ok = crate::rt::run(notify::send_test(e)).await;
                    w2.toast(if ok { t("Sent. “Last wake-up” updates when it arrives.") } else { t("Couldn't reach the push address. Is your ntfy server reachable from this phone?") });
                });
            }));
        }
    }
    let st = notify::state();
    let mut when = vec![];
    if st.last_check > 0 {
        when.push(f("last check {a0}", &[("a0", &crate::fmt::relative(st.last_check))]));
    }
    if st.last_push > 0 && s.push_enabled {
        when.push(f("last wake-up {a0}", &[("a0", &crate::fmt::relative(st.last_push))]));
    }
    let w = win.clone();
    how.add(&widgets::button_row(t("Check now"), Some(when.join(" · ")).filter(|x| !x.is_empty()).as_deref(), Some("view-refresh-symbolic"), move || {
        notify::check_now(false);
        w.toast(t("Checking your servers…"));
    }));
    body.append(&how.root);

    let ev = Group::new(Some(t("Notify me about"))).with_footer(t("Each kind has its own name in the phone's notification settings, where you can change how it appears."));
    for e in Event::ALL {
        let on = s.notify_events.iter().any(|x| x == e.name());
        ev.add(&widgets::switch_row(e.label(), Some(e.description()), None, on, move |v| {
            update(|p| {
                p.notify_events.retain(|x| x != e.name());
                if v {
                    p.notify_events.push(e.name().into());
                }
            })
        }));
    }
    body.append(&ev.root);

    let list = servers::all();
    if !list.is_empty() {
        let g = Group::new(Some(t("Servers"))).with_footer(t("Turn a server off to stop notifications from it."));
        for srv in list {
            let id = srv.id.clone();
            g.add(&widgets::switch_row(&srv.display_name(), Some(srv.kind.label()), Some(srv.kind.icon()), !s.notify_muted.contains(&srv.id), move |on| {
                update(|p| {
                    p.notify_muted.retain(|x| x != &id);
                    if !on {
                        p.notify_muted.push(id.clone());
                    }
                })
            }));
        }
        body.append(&g.root);
    }
    let g = Group::new(None).with_footer(t("Updates about once a minute while something downloads, and goes away when nothing does. This uses more battery, so it's off by default."));
    g.add(&widgets::switch_row(t("Active downloads"), Some(t("A quiet, ongoing notification with what's downloading and how fast")), Some("folder-download-symbolic"), s.notify_ongoing, |on| update(|p| p.notify_ongoing = on)));
    body.append(&g.root);
}
