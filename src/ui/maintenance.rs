// SPDX-License-Identifier: GPL-3.0-only
//! Backups, updates and logs of a Radarr, Sonarr, Lidarr or Prowlarr server (MaintenanceScreen.kt):
//! what the server's own System pages show. A chip per server, then three tabs.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::Api;
use crate::api::system::{self, ServerBackup, ServerLogEntry, ServerUpdate, ServerVersion};
use crate::data::servers::{self, Server};
use crate::fmt;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets::{self as w, Group, Loader};
use crate::ui::window::Window;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Backups,
    Updates,
    Logs,
}

fn note(text: &str) -> gtk::Label {
    let l = w::text(text, &["dim-label", "caption"]);
    l.set_margin_start(22);
    l.set_margin_end(22);
    l.set_margin_top(8);
    l.set_margin_bottom(8);
    l
}

fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
        crate::ui::release::removed(&c);
    }
}

type Reload = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// The tab closed: `r` lets go of `mine` (unless another tab's reload is in it by now).
fn forget(r: &Reload, mine: Option<Rc<dyn Fn()>>) {
    let ours = matches!((&*r.borrow(), &mine), (Some(a), Some(b)) if Rc::ptr_eq(a, b));
    if ours {
        r.take();
    }
}

fn reload(r: &Reload) {
    if let Some(f) = r.borrow().clone() {
        f();
    }
}

// ---------------------------------------------------------------- backups

fn backups(win: &Window, server: &Server, refresh: &Reload) -> gtk::Widget {
    let api = Api::new(server);
    let holder: Reload = Rc::new(RefCell::new(None));
    let (win2, server2, h2) = (win.clone(), server.clone(), holder.clone());
    let a = api.clone();
    let loader = Loader::new(
        move || {
            let a = a.clone();
            async move { system::backups(&a).await }
        },
        move |list: Vec<ServerBackup>| {
            let col = w::column();
            let (win, server, h) = (win2.clone(), server2.clone(), h2.clone());
            let btn = w::cta(t("Back up now"), Some("document-save-symbolic"), move |b| {
                let api = Api::new(&server);
                let (win, h, b) = (win.clone(), h.clone(), b.clone());
                b.set_sensitive(false);
                if let Some(c) = b.child().and_downcast::<adw::ButtonContent>() {
                    c.set_label(t("Starting the backup…"));
                }
                rt::spawn_local(async move {
                    match rt::run(async move { system::backup_now(&api).await }).await {
                        Ok(()) => {
                            win.toast(t("Backup started on the server"));
                            // The server makes the backup in the background; look again in a moment.
                            gtk::glib::timeout_future_seconds(4).await;
                            reload(&h);
                        }
                        Err(e) => {
                            win.toast(&crate::ui::util::humanize(&e));
                            b.set_sensitive(true);
                            if let Some(c) = b.child().and_downcast::<adw::ButtonContent>() {
                                c.set_label(t("Back up now"));
                            }
                        }
                    }
                });
            });
            btn.set_margin_start(12);
            btn.set_margin_end(12);
            btn.set_margin_top(8);
            col.append(&btn);
            let g = Group::new(None);
            if list.is_empty() {
                col.append(&note(t("This server has no backups yet.")));
            }
            for b in list {
                let kind = match b.kind.as_str() {
                    "manual" => t("Manual"),
                    "update" => t("Before an update"),
                    _ => t("Scheduled"),
                };
                let sub = [Some(kind.to_string()), Some(fmt::bytes(b.size)), b.time.map(fmt::relative)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                let r = w::row(&b.name, Some(&sub), None);
                r.add_css_class("mono");
                let (win, server, h) = (win2.clone(), server2.clone(), h2.clone());
                let del = w::icon_button("user-trash-symbolic", t("Delete backup"), move |_| {
                    let (win2, server, h, b) = (win.clone(), server.clone(), h.clone(), b.clone());
                    let body = f("{a0} is deleted from {a1} for good. This can't be undone.", &[("a0", &b.name), ("a1", &server.display_name())]);
                    w::confirm(&win, t("Delete this backup?"), Some(&body), t("Delete backup"), true, move || {
                        let api = Api::new(&server);
                        let id = b.id;
                        let h = h.clone();
                        w::spawn(&win2, async move { system::delete_backup(&api, id).await }, move |_| reload(&h));
                    });
                });
                del.set_valign(gtk::Align::Center);
                r.add_suffix(&del);
                g.add(&r);
            }
            if !g.is_empty() {
                col.append(&g.root);
            }
            col.append(&note(t("These are the server's own backups of its database and settings, kept on the server. Restoring one replaces the server's whole database, so that is left to the server's own web page (System > Backup).")));
            w::scroll(&col).upcast()
        },
    );
    let l = loader.clone();
    holder.replace(Some(Rc::new(move || l.reload())));
    refresh.replace(holder.borrow().clone());
    // The loader holds itself through these: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&loader.stack, { let (c, r) = (holder.clone(), refresh.clone()); move || forget(&r, c.take()) });
    loader.stack.clone().upcast()
}

// ---------------------------------------------------------------- updates

fn updates(win: &Window, server: &Server, refresh: &Reload) -> gtk::Widget {
    let a = Api::new(server);
    let (win2, server2) = (win.clone(), server.clone());
    let started = Rc::new(std::cell::Cell::new(false));
    let loader = Loader::new(
        move || {
            let a = a.clone();
            async move {
                let v = system::version(&a).await?;
                let u = system::updates(&a).await?;
                Ok((v, u))
            }
        },
        move |(v, list): (ServerVersion, Vec<ServerUpdate>)| {
            let col = w::column();
            let head = gtk::Box::new(gtk::Orientation::Vertical, 2);
            head.set_margin_start(22);
            head.set_margin_end(22);
            head.set_margin_top(10);
            head.append(&w::text(&f("Running version {a0}", &[("a0", &v.version.clone().unwrap_or_else(|| "?".into()))]), &["title-4"]));
            if let Some(b) = &v.branch {
                head.append(&w::text(&f("Branch: {a0}", &[("a0", b)]), &["dim-label", "caption"]));
            }
            col.append(&head);
            // The same rule the server's own Updates page uses for its "Install latest" button.
            match list.iter().find(|u| u.installable && u.latest && !u.installed) {
                None => col.append(&note(if list.iter().any(|u| u.installed && u.latest) { t("The latest version is installed.") } else { t("No update to install.") })),
                Some(p) if v.can_install() => {
                    let version = p.version.clone();
                    let label = if started.get() { f("Installing version {a0}…", &[("a0", &version)]) } else { f("Install version {a0}", &[("a0", &version)]) };
                    let (win, server, started) = (win2.clone(), server2.clone(), started.clone());
                    let b = w::cta(&label, Some("system-software-install-symbolic"), move |b| {
                        if started.get() {
                            return;
                        }
                        let (win2, server, started, b, version) = (win.clone(), server.clone(), started.clone(), b.clone(), version.clone());
                        let body = f(
                            "The server downloads and installs version {a0} and restarts. {a1} is unreachable for a minute or so, and downloads being imported at that moment wait until it is back. The server makes a backup of itself first.",
                            &[("a0", &version), ("a1", &server.display_name())],
                        );
                        w::confirm(&win, &f("Update {a0}?", &[("a0", &server.display_name())]), Some(&body), t("Install update"), false, move || {
                            let api = Api::new(&server);
                            let (win3, started, b, version) = (win2.clone(), started.clone(), b.clone(), version.clone());
                            w::spawn(&win2, async move { system::install_update(&api).await }, move |_| {
                                started.set(true);
                                if let Some(c) = b.child().and_downcast::<adw::ButtonContent>() {
                                    c.set_label(&f("Installing version {a0}…", &[("a0", &version)]));
                                }
                                win3.toast(t("Update started. The server restarts when it is done."));
                            });
                        });
                    });
                    b.set_margin_start(12);
                    b.set_margin_end(12);
                    b.set_margin_top(8);
                    col.append(&b);
                }
                Some(p) => {
                    let docker = v.is_docker || v.update_mechanism.as_deref() == Some("docker");
                    let mut s = if docker {
                        f("Version {a0} is available. This server runs in Docker, so it is updated by pulling a new image, not from here.", &[("a0", &p.version)])
                    } else {
                        f("Version {a0} is available. This server is updated outside the app itself (by its package manager or an external updater), not from here.", &[("a0", &p.version)])
                    };
                    if let Some(m) = &v.update_message {
                        s = format!("{s}\n{m}");
                    }
                    col.append(&note(&s));
                }
            }
            for u in list {
                let g = Group::new(None);
                let r = w::row(&u.version, u.release_date.map(fmt::relative).as_deref(), None);
                if u.installed {
                    r.add_suffix(&w::chip(t("Installed"), ""));
                } else if u.latest {
                    r.add_suffix(&w::chip(t("Latest"), "accent"));
                }
                g.add(&r);
                let mut changes = String::new();
                for (title, list) in [(t("New"), &u.added), (t("Fixed"), &u.fixed)] {
                    if !list.is_empty() {
                        changes.push_str(&format!("{}\n", title.to_uppercase()));
                        for c in list {
                            changes.push_str(&format!("• {c}\n"));
                        }
                    }
                }
                let body = if changes.is_empty() { t("Maintenance release: no changes listed.").to_string() } else { changes.trim_end().to_string() };
                let l = w::text(&body, &["caption"]);
                l.set_margin_start(14);
                l.set_margin_end(14);
                l.set_margin_top(10);
                l.set_margin_bottom(10);
                l.set_selectable(true);
                g.add(&gtk::ListBoxRow::builder().child(&l).activatable(false).build());
                col.append(&g.root);
            }
            let sc = w::scroll(&col);
            // A tap on a long list of changes doesn't jump to its end.
            crate::ui::stays::stays(&sc);
            sc.upcast()
        },
    );
    let l = loader.clone();
    refresh.replace(Some(Rc::new(move || l.reload())));
    // The loader holds itself through this: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&loader.stack, { let (r, mine) = (refresh.clone(), refresh.borrow().clone()); move || forget(&r, mine.clone()) });
    loader.stack.clone().upcast()
}

// ---------------------------------------------------------------- logs

fn log_dialog(win: &Window, e: &ServerLogEntry) {
    let title = [Some(e.level.to_uppercase()), e.logger.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let d = adw::AlertDialog::new(Some(&title), None);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if let Some(ts) = e.time {
        b.append(&w::text(&fmt::date_time(ts), &["dim-label"]));
    }
    let m = w::text(&e.message, &[]);
    m.set_selectable(true);
    b.append(&m);
    for x in [&e.exception_type, &e.exception].into_iter().flatten() {
        let l = w::text(x, &["mono", "caption"]);
        l.set_selectable(true);
        b.append(&l);
    }
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(420).child(&b).build();
    // A click in a long text doesn't jump.
    crate::ui::stays::stays(&sc);
    d.set_extra_child(Some(&sc));
    d.add_response("ok", t("OK"));
    d.present(Some(win.widget()));
}

fn log_row(win: &Window, e: ServerLogEntry) -> adw::ActionRow {
    let sub = [Some(e.level.to_uppercase()), e.logger.clone(), e.time.map(fmt::relative)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let w2 = win.clone();
    let e2 = e.clone();
    let r = w::button_row(&e.message, Some(&sub), None, move || log_dialog(&w2, &e2));
    r.set_title_lines(3);
    r.set_subtitle_lines(1);
    match e.level.as_str() {
        "error" | "fatal" => r.add_css_class("log-error"),
        "warn" => r.add_css_class("log-warn"),
        _ => {}
    }
    r
}

fn logs(win: &Window, server: &Server, refresh: &Reload) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    area.set_vexpand(true);
    let level: Rc<RefCell<Option<&'static str>>> = Rc::new(RefCell::new(None));
    let show = {
        let (win, server, area, level, refresh) = (win.clone(), server.clone(), area.clone(), level.clone(), refresh.clone());
        Rc::new(move || {
            clear(&area);
            let api = Api::new(&server);
            let lv = *level.borrow();
            let win2 = win.clone();
            let a0 = api.clone();
            let a = api.clone();
            let loader = Loader::new(
                move || {
                    let a = a0.clone();
                    async move { system::logs(&a, 1, lv).await }
                },
                move |(list, total): (Vec<ServerLogEntry>, i64)| {
                    let col = w::column();
                    if list.is_empty() {
                        col.append(&note(t("No log entries. The server may have its log database turned off.")));
                        return w::scroll(&col).upcast();
                    }
                    let g = Group::new(None);
                    let seen: Rc<RefCell<Vec<i64>>> = Rc::new(RefCell::new(list.iter().map(|e| e.id).collect()));
                    for e in list {
                        g.add(&log_row(&win2, e));
                    }
                    col.append(&g.root);
                    let more = gtk::Button::builder().label(t("Load more")).halign(gtk::Align::Center).margin_top(14).css_classes(["pill"]).build();
                    more.set_visible((seen.borrow().len() as i64) < total);
                    let page = Rc::new(std::cell::Cell::new(1i64));
                    let (win3, a2, g2) = (win2.clone(), a.clone(), g.clone());
                    more.connect_clicked(move |b| {
                        b.set_sensitive(false);
                        let (a, win4, g, seen, page, b) = (a2.clone(), win3.clone(), g2.clone(), seen.clone(), page.clone(), b.clone());
                        let next = page.get() + 1;
                        let b2 = b.clone();
                        rt::spawn_local(async move {
                            let r = rt::run(async move { system::logs(&a, next, lv).await }).await;
                            b2.set_sensitive(true);
                            if let Ok((more, total)) = r {
                                page.set(next);
                                for e in more {
                                    if !seen.borrow().contains(&e.id) {
                                        seen.borrow_mut().push(e.id);
                                        g.add(&log_row(&win4, e));
                                    }
                                }
                                b.set_visible((seen.borrow().len() as i64) < total);
                            }
                        });
                    });
                    col.append(&more);
                    w::scroll(&col).upcast()
                },
            );
            area.append(&loader.stack);
            let l = loader.clone();
            refresh.replace(Some(Rc::new(move || l.reload())));
            // The loader holds itself through this: let go of it when the screen closes (release.rs).
            crate::ui::release::on_close(&loader.stack, { let (r, mine) = (refresh.clone(), refresh.borrow().clone()); move || forget(&r, mine.clone()) });
        })
    };
    let levels: Vec<(Option<&'static str>, String)> =
        vec![(None, t("Everything").into()), (Some("info"), t("Info and worse").into()), (Some("warn"), t("Warnings and errors").into()), (Some("error"), t("Errors").into())];
    let (lv, s2) = (level.clone(), show.clone());
    outer.append(&w::chips(levels, Some(None), move |v| {
        lv.replace(v);
        s2();
    }));
    outer.append(&area);
    show();
    outer.upcast()
}

pub fn open(win: &Window) {
    let list: Vec<Server> = servers::all().into_iter().filter(|s| system::TYPES.contains(&s.kind)).collect();
    if list.is_empty() {
        let e = w::empty("network-offline-symbolic", t("No server for this yet"), Some(t("Backups, updates and logs are shown for Radarr, Sonarr, Lidarr and Prowlarr. Add one under your profile picture.")));
        let (p, _) = w::page(t("Backups, updates and logs"), &e);
        win.push(&p);
        return;
    }
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    area.set_vexpand(true);
    let chosen = Rc::new(RefCell::new(list[0].clone()));
    let tab = Rc::new(std::cell::Cell::new(Tab::Backups));
    let refresh: Reload = Rc::new(RefCell::new(None));
    let show = {
        let (win, area, chosen, tab, refresh) = (win.clone(), area.clone(), chosen.clone(), tab.clone(), refresh.clone());
        Rc::new(move || {
            clear(&area);
            let s = chosen.borrow().clone();
            let wdg = match tab.get() {
                Tab::Backups => backups(&win, &s, &refresh),
                Tab::Updates => updates(&win, &s, &refresh),
                Tab::Logs => logs(&win, &s, &refresh),
            };
            wdg.set_vexpand(true);
            area.append(&wdg);
        })
    };
    let (c2, s2, l2) = (chosen.clone(), show.clone(), list.clone());
    root.append(&w::server_chips(&list, &list[0].id, move |id| {
        if let Some(s) = l2.iter().find(|s| s.id == id) {
            c2.replace(s.clone());
            s2();
        }
    }));
    let (t2, s3) = (tab.clone(), show.clone());
    root.append(&w::chips(vec![(Tab::Backups, t("Backups").to_string()), (Tab::Updates, t("Updates").into()), (Tab::Logs, t("Logs").into())], Some(Tab::Backups), move |v| {
        t2.set(v);
        s3();
    }));
    root.append(&area);
    show();
    let (page, header) = w::page(t("Backups, updates and logs"), &root);
    header.pack_end(&w::icon_button("view-refresh-symbolic", t("Retry"), move |_| reload(&refresh)));
    win.push(&page);
}
