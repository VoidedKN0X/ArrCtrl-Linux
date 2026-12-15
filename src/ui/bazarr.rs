// SPDX-License-Identifier: GPL-3.0-only
//! Bazarr (BazarrScreen.kt): wanted subtitles for movies and episodes with search, the subtitle
//! history, and the providers with a reset for throttled ones.

use std::rc::Rc;

use adw::prelude::*;

use crate::api::Api;
use crate::api::bazarr::{self, SubHistory, SubProvider, WantedItem};
use crate::data::servers::{Server, ServiceType};
use crate::i18n::{f, t};
use crate::ui::prowlarr::tool::{self, entry, summary};
use crate::ui::subtitles;
use crate::ui::widgets::{self, Group, Loader};
use crate::ui::window::Window;

const PAGE: usize = 50;

pub fn open(win: &Window) {
    tool::scaffold(win, "Bazarr", ServiceType::Bazarr, |w, s| {
        let (w, s) = (w.clone(), s.clone());
        tool::tabs(vec![t("Wanted").into(), t("History").into(), t("Providers").into()], move |i| match i {
            0 => wanted(&w, &s),
            1 => history(&s),
            _ => providers(&w, &s),
        })
    });
}

/// Movies / Episodes chips, an optional button beside them, and the content for the choice below.
fn kind_switch(extra: Option<gtk::Button>, build: impl Fn(bool) -> gtk::Widget + 'static) -> (gtk::Widget, Rc<std::cell::Cell<bool>>, Rc<dyn Fn(bool)>) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_vexpand(true);
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.set_vexpand(true);
    let episodes = Rc::new(std::cell::Cell::new(false));
    let show: Rc<dyn Fn(bool)> = {
        let (holder, ep) = (holder.clone(), episodes.clone());
        Rc::new(move |e: bool| {
            ep.set(e);
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            holder.append(&build(e));
        })
    };
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let s2 = show.clone();
    let chips = widgets::chips(vec![(false, t("Movies").to_string()), (true, t("Episodes").to_string())], Some(false), move |e| s2(e));
    chips.set_hexpand(true);
    top.append(&chips);
    if let Some(x) = extra {
        x.set_margin_end(10);
        x.set_valign(gtk::Align::Center);
        top.append(&x);
    }
    b.append(&top);
    b.append(&holder);
    show(false);
    (b.upcast(), episodes, show)
}

fn wanted(win: &Window, server: &Server) -> gtk::Widget {
    let api = Api::new(server);
    let all = gtk::Button::builder().icon_name("system-search-symbolic").tooltip_text(t("Search all wanted")).css_classes(["flat"]).build();
    let rebuild: Rc<std::cell::RefCell<Option<Rc<dyn Fn()>>>> = Rc::default();
    let (w, a, srv, rb) = (win.clone(), api.clone(), server.clone(), rebuild.clone());
    let (widget, episodes, show) = kind_switch(Some(all.clone()), move |ep| {
        let (a2, w2, s2, rb2) = (a.clone(), w.clone(), srv.clone(), rb.clone());
        tool::paged(
            move |start| {
                let a = a2.clone();
                Box::pin(async move { if ep { bazarr::wanted_episodes(&a, start, PAGE).await } else { bazarr::wanted_movies(&a, start, PAGE).await } })
            },
            |total| Some(summary(&f("{a0} missing subtitles", &[("a0", &total)]))),
            move |wi: &WantedItem| {
                let chips = wi.missing.iter().map(|l| widgets::chip(&l.label(), "error")).collect();
                let lines = wi.detail.clone().map(|d| (d, "")).into_iter().collect();
                let (w3, s3, wi2, rb3) = (w2.clone(), s2.clone(), wi.clone(), rb2.clone());
                entry(&wi.title, chips, lines, Some(Rc::new(move || wanted_sheet(&w3, &s3, &wi2, rb3.clone())))).upcast()
            },
            ("object-select-symbolic", t("No subtitles missing").into()),
        )
    });
    // Building the content again reloads the list (after changing a languages profile).
    let ep2 = episodes.clone();
    rebuild.replace(Some(Rc::new(move || show(ep2.get()))));
    let (w, a) = (win.clone(), api.clone());
    all.connect_clicked(move |_| {
        let ep = episodes.get();
        let a = a.clone();
        let w2 = w.clone();
        let body = if ep { t("Bazarr searches every provider for all missing episode subtitles. This can take a while.") } else { t("Bazarr searches every provider for all missing movie subtitles. This can take a while.") };
        widgets::confirm(&w, t("Search all wanted"), Some(body), t("Search"), false, move || {
            let a = a.clone();
            widgets::act(&w2, async move { if ep { bazarr::search_all_episodes(&a).await } else { bazarr::search_all_movies(&a).await } }, t("Search started"), || {});
        });
    });
    widget
}

fn wanted_sheet(win: &Window, server: &Server, w: &WantedItem, reload: Rc<std::cell::RefCell<Option<Rc<dyn Fn()>>>>) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if let Some(d) = &w.detail {
        b.append(&widgets::text(d, &["dim-label"]));
    }
    b.append(&widgets::text(&f("Missing: {a0}", &[("a0", &w.missing.iter().map(|l| l.display()).collect::<Vec<_>>().join(", "))]), &[]));
    let dialog: Rc<std::cell::RefCell<Option<adw::Dialog>>> = Rc::default();
    let close = {
        let d = dialog.clone();
        move || {
            let d = d.borrow().clone();
            if let Some(d) = &d {
                d.close();
            }
        }
    };
    let api = Api::new(server);
    let (win2, a, wi, c) = (win.clone(), api.clone(), w.clone(), close.clone());
    b.append(&tool::sheet_button(if w.radarr_id.is_some() { t("Search automatically") } else { t("Search the whole series") }, "system-search-symbolic", true, move || {
        c();
        let a = a.clone();
        let (r, s) = (wi.radarr_id, wi.series_id);
        widgets::act(
            &win2,
            async move {
                match (r, s) {
                    (Some(r), _) => bazarr::search_movie(&a, r).await,
                    (None, Some(s)) => bazarr::search_series(&a, s).await,
                    _ => Ok(()),
                }
            },
            t("Search started"),
            || {},
        );
    }));
    let (win2, srv, wi, c) = (win.clone(), server.clone(), w.clone(), close.clone());
    b.append(&tool::sheet_button(t("Search manually"), "edit-find-symbolic", false, move || {
        c();
        let title = [Some(wi.title.clone()), wi.detail.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        subtitles::search_page(&win2, &srv, wi.radarr_id, wi.series_id, wi.episode_id, title);
    }));
    let (win2, a, wi, c) = (win.clone(), api.clone(), w.clone(), close.clone());
    b.append(&tool::sheet_button(t("Change languages"), "preferences-desktop-locale-symbolic", false, move || {
        c();
        let r = reload.clone();
        subtitles::profile_dialog(&win2, &a, wi.radarr_id, if wi.radarr_id.is_none() { wi.series_id } else { None }, Rc::new(move || {
            let f = r.borrow().clone();
            if let Some(f) = &f {
                f();
            }
        }));
    }));
    dialog.replace(Some(tool::sheet(win, &w.title, &b)));
}

fn history(server: &Server) -> gtk::Widget {
    let api = Api::new(server);
    kind_switch(None, move |ep| {
        let a = api.clone();
        Loader::new(
            move || {
                let a = a.clone();
                async move { if ep { bazarr::episode_history(&a, 50).await } else { bazarr::movie_history(&a, 50).await } }
            },
            |list: Vec<SubHistory>| {
                if list.is_empty() {
                    return widgets::empty("media-view-subtitles-symbolic", t("No history yet"), None).upcast();
                }
                let g = Group::new(None);
                for h in list {
                    let mut lines = vec![];
                    if let Some(d) = &h.detail {
                        lines.push((d.clone(), ""));
                    }
                    if let Some(d) = &h.description {
                        lines.push((d.clone(), "caption"));
                    }
                    let meta = [h.language.clone(), h.provider.clone(), h.score.as_ref().map(|s| f("score {a0}", &[("a0", s)])), h.time.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                    lines.push((meta, ""));
                    g.add(&entry(&h.title, vec![], lines, None));
                }
                let body = widgets::column();
                body.append(&g.root);
                widgets::scroll(&body).upcast()
            },
        )
        .stack
        .clone()
        .upcast()
    })
    .0
}

fn providers(win: &Window, server: &Server) -> gtk::Widget {
    let api = Api::new(server);
    let holder: Rc<std::cell::RefCell<Option<Rc<Loader<Vec<SubProvider>>>>>> = Rc::default();
    let (w, a2, h2) = (win.clone(), api.clone(), holder.clone());
    let loader = Loader::new(
        move || {
            let a = api.clone();
            async move { bazarr::providers(&a).await }
        },
        move |mut list: Vec<SubProvider>| {
            if list.is_empty() {
                return widgets::empty("media-view-subtitles-symbolic", t("No subtitle providers enabled in Bazarr"), None).upcast();
            }
            let body = widgets::column();
            let throttled = list.iter().filter(|p| !p.working()).count();
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let s = summary(&f("{a0} of {a1} providers working", &[("a0", &(list.len() - throttled)), ("a1", &list.len())]));
            s.set_hexpand(true);
            top.append(&s);
            if throttled > 0 {
                let (w2, a3, h3) = (w.clone(), a2.clone(), h2.clone());
                let reset = gtk::Button::builder().child(&adw::ButtonContent::builder().label(t("Reset")).icon_name("view-refresh-symbolic").build()).css_classes(["flat"]).margin_end(10).margin_top(6).build();
                reset.connect_clicked(move |_| {
                    let (w3, a4, h4) = (w2.clone(), a3.clone(), h3.clone());
                    widgets::confirm(&w2, t("Reset throttled providers?"), Some(t("Bazarr stops waiting and uses every throttled provider again straight away. If the problem is still there, they'll be throttled again.")), t("Reset"), false, move || {
                        let (a, h) = (a4.clone(), h4.clone());
                        widgets::act(&w3, async move { bazarr::reset_providers(&a).await }, t("Providers reset"), move || {
                            let l = h.borrow().clone();
                            if let Some(l) = &l {
                                l.reload();
                            }
                        });
                    });
                });
                top.append(&reset);
            }
            body.append(&top);
            // Throttled providers first, so problems are on top.
            list.sort_by_key(|p| p.working());
            let g = Group::new(None);
            for p in list {
                let r = if p.working() {
                    widgets::row(&p.name, Some(t("Working")), Some("object-select-symbolic"))
                } else {
                    let sub = [Some(p.status.clone()), p.retry.as_ref().map(|r| f("retry {a0}", &[("a0", r)]))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                    let r = widgets::row(&p.name, Some(&sub), Some("dialog-warning-symbolic"));
                    r.add_css_class("error-text");
                    r
                };
                g.add(&r);
            }
            body.append(&g.root);
            widgets::scroll(&body).upcast()
        },
    );
    holder.replace(Some(loader.clone()));
    loader.stack.clone().upcast()
}
