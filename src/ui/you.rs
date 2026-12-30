// SPDX-License-Identifier: GPL-3.0-only
//! The You page, opened from the profile picture: servers, settings and About (SettingsScreens.kt YouScreen).

use adw::prelude::*;

use crate::data::servers::{self, ServiceType};
use crate::i18n::{f, p, t};
use crate::ui::status::{self, Check};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

const REPO_URL: &str = "https://github.com/VoidedKN0X/ArrCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/ArrCtrl-Linux/issues";
const SPONSORS_URL: &str = "https://github.com/sponsors/VoidedKN0X";
const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";

pub fn open(win: &Window) {
    let body = widgets::column();
    let header = gtk::Box::builder().spacing(16).margin_start(18).margin_end(18).margin_top(8).margin_bottom(8).build();
    let badge = gtk::Image::builder().icon_name("avatar-default-symbolic").pixel_size(32).css_classes(["avatar-tile"]).valign(gtk::Align::Center).build();
    badge.set_size_request(68, 68);
    header.append(&badge);
    let names = gtk::Box::new(gtk::Orientation::Vertical, 4);
    names.set_valign(gtk::Align::Center);
    names.append(&gtk::Label::builder().label("ArrCtrl").xalign(0.0).css_classes(["title-2"]).build());
    let addr = gtk::Label::builder().xalign(0.0).css_classes(["mono", "dim-label"]).ellipsize(gtk::pango::EllipsizeMode::End).build();
    let count = gtk::Label::builder().xalign(0.0).css_classes(["mono", "dim-label"]).build();
    names.append(&addr);
    names.append(&count);
    header.append(&names);
    body.append(&header);

    let group = Group::new(Some(t("Servers")));
    body.append(&group.root);

    let fill = {
        let (win, group, addr, count) = (win.clone(), group.clone(), addr.clone(), count.clone());
        move || {
            let list = servers::all();
            addr.set_label(&list.first().map(|s| s.url.split("://").nth(1).unwrap_or(&s.url).trim_end_matches('/').to_string()).unwrap_or_else(|| t("No servers yet").into()));
            count.set_label(&p("{n} server", "{n} servers", list.len() as i64, &[]));
            count.set_visible(list.len() > 1);
            group.clear();
            group.set_footer(Some(if let Some(why) = no_servers() {
                why
            } else if list.is_empty() {
                t("Add the services you run. Every one is optional, and you can add more than one of each (a second Radarr for 4K, say).")
            } else {
                t("Tap a server to edit it, test it again or remove it. Every service is optional, and you can add more than one of each.")
            }));
            for s in list {
                let check = match status::get(&s.id) {
                    None | Some(Check::Checking) => t("Checking…").to_string(),
                    Some(Check::Done(r)) => crate::api::test::result_text(&r, s.kind),
                };
                let mut parts = vec![s.kind.label().to_string()];
                if !s.is_encrypted() {
                    parts.push(t("Not encrypted (HTTP)").into());
                }
                parts.push(check);
                let (w, id) = (win.clone(), s.id.clone());
                let r = widgets::button_row(&s.display_name(), Some(&parts.join(" · ")), Some(s.kind.icon()), move || crate::ui::server_edit::open_edit(&w, &id));
                match status::get(&s.id) {
                    Some(Check::Done(res)) => {
                        let i = gtk::Image::from_icon_name(if res.is_ok() { "object-select-symbolic" } else { "dialog-error-symbolic" });
                        i.add_css_class(if res.is_ok() { "accent-text" } else { "error-text" });
                        i.set_tooltip_text(Some(if res.is_ok() { t("Connected") } else { t("Problem") }));
                        r.add_suffix(&i);
                    }
                    _ => r.add_suffix(&adw::Spinner::new()),
                }
                group.add(&r);
            }
            let w = win.clone();
            group.add(&widgets::nav_row(t("Add a server"), None, Some("list-add-symbolic"), move || {
                let w2 = w.clone();
                widgets::choose(&w, t("Which service?"), None, ServiceType::ALL.iter().map(|k| (*k, k.label().to_string())).collect(), None, move |k| {
                    crate::ui::server_edit::open_new(&w2, k, Default::default())
                });
            }));
            let w = win.clone();
            group.add(&widgets::nav_row(t("Import servers"), Some(t("Paste or scan all your servers at once")), Some("camera-photo-symbolic"), move || crate::ui::import::open(&w)));
        }
    };
    fill();
    let f2 = fill.clone();
    servers::watch(&group.root, move || {
        status::refresh();
        f2();
    });
    let f3 = fill.clone();
    status::watch(&group.root, move || f3());
    status::refresh();

    let settings = Group::new(None);
    let w = win.clone();
    settings.add(&widgets::nav_row(t("Settings"), Some(t("Appearance, notifications, privacy and app lock")), Some("emblem-system-symbolic"), move || crate::ui::settings::open(&w)));
    body.append(&settings.root);

    let about = Group::new(Some(t("About")));
    for (title, sub, icon, url) in [
        (t("Report a bug"), t("Found a problem or have an idea? Open an issue on GitHub"), "dialog-warning-symbolic", ISSUES_URL),
        (t("Source code"), t("github.com/VoidedKN0X/ArrCtrl-Linux"), "text-x-generic-symbolic", REPO_URL),
        (t("Licence"), t("GNU General Public License v3.0"), "x-office-document-symbolic", LICENCE_URL),
    ] {
        let w = win.clone();
        about.add(&widgets::nav_row(title, Some(sub), Some(icon), move || widgets::open_url(&w, url)));
    }
    body.append(&about.root);

    let w = win.clone();
    let support = widgets::cta(t("Support ArrCtrl"), Some("starred-symbolic"), move |_| widgets::open_url(&w, SPONSORS_URL));
    support.set_margin_start(12);
    support.set_margin_end(12);
    support.set_margin_top(16);
    body.append(&support);
    let sub = widgets::text(t("ArrCtrl is free and open source. Sponsor development on GitHub"), &["dim-label", "caption"]);
    sub.set_justify(gtk::Justification::Center);
    sub.set_xalign(0.5);
    sub.set_margin_top(8);
    sub.set_margin_start(20);
    sub.set_margin_end(20);
    body.append(&sub);
    for s in ["GOOGLE-FREE · TELEMETRY-FREE · AARCH64".to_string(), f("ArrCtrl {a0} · VKNXWorks", &[("a0", &env!("CARGO_PKG_VERSION"))]).to_uppercase()] {
        let l = gtk::Label::builder().label(s).css_classes(["ctrl-label"]).margin_top(10).margin_start(20).margin_end(20).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).build();
        body.append(&l);
    }
    let (page, _) = widgets::page(t("You"), &widgets::scroll(&body));
    win.push(&page);
}

/// Why there are no servers, when that isn't because none was added.
pub fn no_servers() -> Option<&'static str> {
    if servers::all().is_empty() { crate::ui::backup_whole::why_empty(&servers::path(), false) } else { None }
}
