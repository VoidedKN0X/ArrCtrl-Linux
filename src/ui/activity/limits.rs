// SPDX-License-Identifier: GPL-3.0-only
//! qBittorrent's global speed limits (SpeedLimitsSheet.kt): the normal download and upload limits and the
//! alternative ones. Typed in KB/s; empty or 0 means unlimited. One server at a time.

use std::rc::Rc;

use adw::prelude::*;

use super::{sheet, sheet_box};
use crate::api::Api;
use crate::api::qbit::{self, SpeedLimits};
use crate::data::servers::Server;
use crate::i18n::t;
use crate::rt;
use crate::ui::widgets as w;
use crate::ui::window::Window;

pub(super) fn open(win: &Window, servers: Vec<Server>, on_saved: Rc<dyn Fn()>) {
    let Some(first) = servers.first().cloned() else { return };
    let b = sheet_box();
    let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let d = sheet(win, t("Global speed limits"), &b);
    let show: Rc<dyn Fn(Server)> = {
        let (form, win, d, saved) = (form.clone(), win.clone(), d.clone(), on_saved.clone());
        Rc::new(move |s: Server| load(&form, &win, &d, s, saved.clone()))
    };
    if servers.len() > 1 {
        let sh = show.clone();
        let items = servers.iter().map(|s| (s.id.clone(), s.display_name())).collect();
        let list = servers.clone();
        b.append(&w::chips(items, Some(first.id.clone()), move |id| {
            if let Some(s) = list.iter().find(|s| s.id == id) {
                sh(s.clone());
            }
        }));
    }
    b.append(&form);
    show(first);
}

fn kb(v: i64) -> String {
    if v <= 0 { String::new() } else { (v / 1024).to_string() }
}

fn field(b: &gtk::Box, label: &str, v: i64) -> gtk::Entry {
    b.append(&gtk::Label::builder().label(label).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["caption-heading"]).build());
    let e = gtk::Entry::builder().text(kb(v)).placeholder_text(t("Unlimited")).input_purpose(gtk::InputPurpose::Digits).max_length(7).build();
    crate::ui::hint::fits(&e);
    b.append(&e);
    e
}

fn load(form: &gtk::Box, win: &Window, d: &adw::Dialog, server: Server, on_saved: Rc<dyn Fn()>) {
    while let Some(c) = form.first_child() {
        form.remove(&c);
        crate::ui::release::removed(&c);
    }
    form.append(&w::loading());
    let (form, win, d) = (form.clone(), win.clone(), d.clone());
    let api = Api::new(&server);
    rt::spawn_local(async move {
        let a2 = api.clone();
        let r = rt::run(async move { Ok::<_, anyhow::Error>((qbit::speed_limits(&a2).await?, qbit::alt_speed_active(&a2).await?)) }).await;
        while let Some(c) = form.first_child() {
            form.remove(&c);
            crate::ui::release::removed(&c);
        }
        let (l, alt) = match r {
            Ok(v) => v,
            Err(e) => {
                form.append(&w::text(&crate::ui::util::humanize(&e), &["error-text"]));
                return;
            }
        };
        form.append(&w::label(t("Normal limits")));
        let down = field(&form, t("Download limit (KB/s)"), l.download);
        let up = field(&form, t("Upload limit (KB/s)"), l.upload);
        form.append(&w::label(t("Alternative limits")));
        let adown = field(&form, t("Download limit (KB/s)"), l.alt_download);
        let aup = field(&form, t("Upload limit (KB/s)"), l.alt_upload);
        form.append(&w::text(if alt { t("Alternative limits are in use now. Empty or 0 means unlimited.") } else { t("Normal limits are in use now. Empty or 0 means unlimited.") }, &["caption", "dim-label"]));
        let save = w::cta(t("Save"), None, move |b| {
            let bytes = |e: &gtk::Entry| e.text().chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse::<i64>().unwrap_or(0).clamp(0, 2_000_000) * 1024;
            let limits = SpeedLimits { download: bytes(&down), upload: bytes(&up), alt_download: bytes(&adown), alt_upload: bytes(&aup), default_save_path: None };
            b.set_sensitive(false);
            let (api, b, win, d, saved) = (api.clone(), b.clone(), win.clone(), d.clone(), on_saved.clone());
            rt::spawn_local(async move {
                let r = rt::run(async move { qbit::set_speed_limits(&api, &limits, alt).await }).await;
                b.set_sensitive(true);
                match r {
                    Ok(()) => {
                        win.toast(t("Speed limits saved"));
                        d.close();
                        saved();
                    }
                    Err(e) => win.toast(&crate::ui::util::humanize(&e)),
                }
            });
        });
        save.set_margin_top(8);
        form.append(&save);
    });
}
