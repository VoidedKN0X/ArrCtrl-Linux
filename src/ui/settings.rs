// SPDX-License-Identifier: GPL-3.0-only
//! Settings (SettingsScreens.kt): notifications, appearance, privacy and security (the app lock),
//! and the configuration backup.

use adw::prelude::*;

use crate::data::{lock, prefs};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::lock::Request;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

/// "Off", or "Every 30 minutes · instant with ntfy".
pub fn notifications_summary() -> String {
    let p = prefs::load();
    if !p.notify_enabled {
        return t("Off").into();
    }
    let mut parts = vec![crate::ui::notifications::interval_label(p.notify_interval)];
    if p.push_enabled {
        parts.push(t("instant with ntfy").into());
    }
    parts.join(" · ")
}

thread_local! {
    /// The fingerprint row that shows now: this page is built anew every time it shows.
    static FP_ROW: std::cell::RefCell<gtk::glib::WeakRef<adw::SwitchRow>> = std::cell::RefCell::new(gtk::glib::WeakRef::new());
}

fn sync_fp_row() {
    if let Some(r) = FP_ROW.with(|r| r.borrow().upgrade()) {
        r.set_active(lock::biometric_enabled());
    }
}

pub fn open(win: &Window) {
    let body = widgets::column();
    let (page, _) = widgets::page(t("Settings"), &widgets::scroll(&body));
    fill(win, &body);
    let (w, b) = (win.clone(), body.clone());
    // Coming back from the PIN or notification screens: show the current state.
    page.connect_showing(move |_| fill(&w, &b));
    win.push(&page);
}

fn fill(win: &Window, body: &gtk::Box) {
    while let Some(c) = body.first_child() {
        body.remove(&c);
        crate::ui::release::removed(&c);
    }
    let p = prefs::load();
    let g = Group::new(Some(t("Notifications")));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Notifications"), Some(&notifications_summary()), Some("preferences-system-notifications-symbolic"), move || crate::ui::notifications::open(&w)));
    body.append(&g.root);

    let g = Group::new(Some(t("Appearance")));
    let themes = vec![("system".to_string(), t("Follow system").to_string()), ("dark".into(), t("Dark").into()), ("light".into(), t("Light").into()), ("black".into(), t("Pure black").into())];
    g.add(&widgets::choice_row(win, t("Theme"), Some("preferences-desktop-appearance-symbolic"), themes, p.theme.clone(), |v| {
        prefs::update(|p| p.theme = v.clone());
        crate::theme::apply(&v);
    }));
    g.add(&widgets::switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), Some("preferences-color-symbolic"), p.wallpaper_colour, |on| {
        let p = prefs::update(|p| p.wallpaper_colour = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
    }));
    g.add(&widgets::switch_row(t("Reduce transparency"), Some(t("Solid panels instead of glass, nothing blurred")), Some("view-reveal-symbolic"), p.reduce_transparency, |on| {
        let p = prefs::update(|p| p.reduce_transparency = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
    }));
    body.append(&g.root);

    let lock_on = lock::enabled();
    let background = p.notify_enabled || p.push_enabled;
    let footer = if lock_on && background {
        t("Notifications are on, so background checks can still sign in while ArrCtrl is locked: your API keys and passwords are then only encrypted with the keyring, as without the app lock. Turn off notifications to keep them sealed with your PIN too. ArrCtrl has no analytics or tracking.")
    } else {
        t("ArrCtrl has no analytics or tracking. It only talks to your own servers.")
    };
    let g = Group::new(Some(t("Privacy and security"))).with_footer(footer);
    let w = win.clone();
    let sw = widgets::switch_row(t("App lock"), Some(t("Ask for an app PIN (and optionally your fingerprint) when opening ArrCtrl. While locked, your API keys and passwords stay encrypted with the PIN")), Some("system-lock-screen-symbolic"), lock_on, move |on| {
        let w2 = w.clone();
        let req = if on { Request::Enable } else { Request::Disable };
        crate::ui::lock::pin_request(&w, req, move || w2.toast(t("Saved")));
    });
    g.add(&sw);
    if lock_on {
        let w = win.clone();
        g.add(&widgets::nav_row(t("Change app PIN"), Some(&f("At least {a0} digits, separate from your phone's PIN", &[("a0", &lock::PIN_MIN)])), Some("dialog-password-symbolic"), move || {
            let w2 = w.clone();
            crate::ui::lock::pin_request(&w, Request::Change, move || w2.toast(t("Saved")));
        }));
        let fp = widgets::switch_row(t("Unlock with fingerprint"), Some(t("Your fingerprint, checked by fprintd. The PIN is still needed after a restart and every 72 hours.")), Some("auth-fingerprint-symbolic"), lock::biometric_enabled(), |_| {});
        let w = win.clone();
        // Replace the plain handler: turning it on needs a fingerprint match first.
        fp.connect_active_notify(move |r| {
            if r.is_active() == lock::biometric_enabled() {
                return;
            }
            if !r.is_active() {
                lock::disable_biometric();
                return;
            }
            let w = w.clone();
            rt::spawn_local(async move {
                let fingers = crate::ui::lock::fingers().await;
                if fingers.as_deref().is_none_or(str::is_empty) {
                    w.toast(t("Set up a fingerprint on this phone first"));
                    sync_fp_row();
                    return;
                }
                // (Left without the PIN: the row is right again when this page shows, below.)
                let (w2, fingers) = (w.clone(), fingers.unwrap_or_default());
                crate::ui::lock::pin_request(&w, crate::ui::lock::Request::Fingerprint, move || {
                    let (w, fingers, at) = (w2.clone(), fingers.clone(), lock::locks());
                    w.toast(t("Confirm your fingerprint"));
                    rt::spawn_local(async move {
                        if crate::ui::lock::verify_fingerprint_since(at).await && lock::enable_biometric(&fingers) {
                            w.toast(t("Saved"));
                        } else if lock::locks() == at {
                            w.toast(t("Couldn't set up fingerprint unlock"));
                        }
                        sync_fp_row();
                    });
                });
            });
        });
        fp.connect_map(|r| r.set_active(lock::biometric_enabled()));
        FP_ROW.with(|r| r.replace(fp.downgrade()));
        g.add(&fp);
        let opts = vec![
            ("IMMEDIATELY".to_string(), t("As soon as you leave the app").to_string()),
            ("MINUTE_1".into(), t("After 1 minute away").into()),
            ("MINUTES_5".into(), t("After 5 minutes away").into()),
            ("MINUTES_15".into(), t("After 15 minutes away").into()),
            ("HOUR_1".into(), t("After 1 hour away").into()),
            ("RESTART".into(), t("Only when the app restarts").into()),
        ];
        g.add(&widgets::choice_row(win, t("Lock again"), Some("preferences-system-time-symbolic"), opts, p.lock_timeout.clone(), |v| {
            prefs::update(|p| p.lock_timeout = v.clone());
        }));
    }
    body.append(&g.root);
    body.append(&crate::ui::backup::group(win));
}
