// SPDX-License-Identifier: GPL-3.0-only
//! The More tab (TabScreens.kt MoreScreen): Music and Wanted, the tools (Prowlarr, Bazarr, autobrr,
//! Cleanuparr), System health, profiles, statistics and server maintenance.

use adw::prelude::*;

use crate::data::servers::{self, ServiceType};
use crate::i18n::{f, t};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

pub fn tab(win: &Window, _header: &adw::HeaderBar) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
    let fill = {
        let (win, body) = (win.clone(), body.clone());
        move || {
            while let Some(c) = body.first_child() {
                body.remove(&c);
                crate::ui::release::removed(&c);
            }
            body.append(&widgets::tab_title(t("More")));
            let list = servers::all();
            let count = |k: ServiceType| list.iter().filter(|s| s.kind == k).count();
            if list.iter().any(|s| s.kind.is_media_arr()) {
                let g = Group::new(Some(t("Library")));
                // Music only once a Lidarr server is set up.
                if count(ServiceType::Lidarr) > 0 {
                    let w = win.clone();
                    g.add(&widgets::nav_row(t("Music"), Some(t("Your Lidarr artists and albums")), Some("folder-music-symbolic"), move || crate::ui::music::open_music(&w)));
                }
                let w = win.clone();
                g.add(&widgets::nav_row(t("Wanted"), Some(t("Missing and cutoff unmet, with search")), Some("edit-find-symbolic"), move || crate::ui::wanted::open(&w, None)));
                body.append(&g.root);
            }
            let tools = Group::new(Some(t("Tools"))).with_footer(t("Tools without a server offer to add one."));
            for k in [ServiceType::Prowlarr, ServiceType::Bazarr, ServiceType::Autobrr, ServiceType::Cleanuparr] {
                let n = count(k);
                let w = win.clone();
                let r = widgets::button_row(k.label(), Some(if n == 0 { t("Not set up") } else { k.role() }), Some(k.icon()), move || {
                    if n == 0 {
                        crate::ui::server_edit::open_new(&w, k, Default::default());
                    } else {
                        match k {
                            ServiceType::Prowlarr => crate::ui::prowlarr::open(&w),
                            ServiceType::Bazarr => crate::ui::bazarr::open(&w),
                            ServiceType::Autobrr => crate::ui::autobrr::open(&w),
                            _ => crate::ui::cleanuparr::open(&w),
                        }
                    }
                });
                let state = gtk::Box::builder().spacing(8).valign(gtk::Align::Center).build();
                let l = gtk::Label::builder().label(if n == 0 { t("OFF").to_string() } else { f("{a0} ON", &[("a0", &n)]) }).css_classes(["status-text"]).build();
                l.add_css_class(if n == 0 { "muted" } else { "accent-text" });
                state.append(&l);
                state.append(&widgets::dot(if n == 0 { "" } else { "on" }));
                r.add_suffix(&state);
                tools.add(&r);
            }
            body.append(&tools.root);
            let g = Group::new(None);
            let rows: [(&str, &str, &str, bool, fn(&Window)); 4] = [
                (t("System health"), t("Warnings and disk space from every server"), "security-medium-symbolic", !list.is_empty(), crate::ui::health::open),
                (t("Profiles and custom formats"), t("Quality profiles and custom formats of Radarr, Sonarr and Lidarr"), "preferences-system-symbolic", list.iter().any(|s| s.kind.is_media_arr()), crate::ui::profiles::open),
                (t("Statistics"), t("Your libraries and downloads in numbers"), "x-office-document-symbolic", !list.is_empty(), crate::ui::stats::open),
                (t("Backups, updates and logs"), t("Of your Radarr, Sonarr, Lidarr and Prowlarr servers"), "applications-engineering-symbolic", list.iter().any(|s| s.kind.is_media_arr() || s.kind == ServiceType::Prowlarr), crate::ui::maintenance::open),
            ];
            for (title, sub, icon, enabled, open) in rows {
                let w = win.clone();
                let r = widgets::nav_row(title, Some(sub), Some(icon), move || open(&w));
                r.set_sensitive(enabled);
                g.add(&r);
            }
            body.append(&g.root);
        }
    };
    fill();
    let f2 = fill.clone();
    servers::watch(&body, move || f2());
    outer.append(&widgets::scroll(&body));
    outer.upcast()
}
