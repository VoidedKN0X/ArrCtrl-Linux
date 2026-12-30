// SPDX-License-Identifier: GPL-3.0-only
//! Wanted (WantedScreen.kt): monitored movies and episodes (and albums, with Lidarr) that are missing,
//! or whose file is below the quality profile's cutoff. One server at a time, 50 per page. Tap to open,
//! long-press to select, then search the selection; or search the whole list from the header.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use serde_json::{Value, json};

use crate::api::{Api, J, arr, lidarr};
use crate::data::servers::{self, Server, ServiceType};
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::widgets as w;
use crate::ui::window::Window;

/// Which services have a Wanted list.
pub const WANTED_TYPES: [ServiceType; 3] = [ServiceType::Radarr, ServiceType::Sonarr, ServiceType::Lidarr];

const PAGE: i64 = 50;

/// Where tapping an item goes.
#[derive(Clone)]
enum Target {
    Movie(i64),
    Series(i64),
    Artist(i64),
}

#[derive(Clone)]
struct Item {
    id: i64,
    title: String,
    subtitle: Option<String>,
    /// Cutoff unmet: the quality the current file has.
    quality: Option<String>,
    date: Option<i64>,
    target: Target,
}

fn join(parts: &[Option<String>]) -> Option<String> {
    let s = parts.iter().flatten().cloned().collect::<Vec<_>>().join(" · ");
    Some(s).filter(|s| !s.is_empty())
}

/// The earliest home release, else the cinema date (Movie.releaseDate).
fn movie_release(o: &Value) -> Option<i64> {
    let home = [fmt::instant(o.s("digitalRelease").as_deref()), fmt::instant(o.s("physicalRelease").as_deref())].into_iter().flatten().min();
    home.or_else(|| fmt::instant(o.s("inCinemas").as_deref()))
}

/// One page from `s`: missing or (with `cutoff`) cutoff unmet, plus the total.
async fn load_page(s: Server, cutoff: bool, page: i64) -> anyhow::Result<(Vec<Item>, i64)> {
    let api = Api::new(&s);
    let path = if cutoff { "/wanted/cutoff" } else { "/wanted/missing" };
    match s.kind {
        ServiceType::Lidarr => {
            let (list, total) = lidarr::wanted(&api, cutoff, page, PAGE).await?;
            Ok((
                list.into_iter()
                    .map(|a| Item {
                        id: a.id,
                        title: a.artist.as_ref().map(|x| x.name.clone()).unwrap_or_else(|| a.title.clone()),
                        subtitle: join(&[a.artist.as_ref().map(|_| a.title.clone()), a.album_type.clone()]),
                        quality: None,
                        date: a.release_date,
                        target: Target::Artist(a.artist_id),
                    })
                    .collect(),
                total,
            ))
        }
        ServiceType::Sonarr => {
            let extra = if cutoff { "&includeEpisodeFile=true" } else { "" };
            let body = api.get(&format!("{path}?page={page}&pageSize={PAGE}&monitored=true&includeSeries=true{extra}&sortKey=episodes.airDateUtc&sortDirection=descending")).await?;
            let items: Vec<Item> = body
                .a("records")
                .iter()
                .filter_map(|o| {
                    let series_id = o.i("seriesId").unwrap_or(0);
                    Some(Item {
                        id: o.i("id")?,
                        title: o.o("series").s("title").unwrap_or_else(|| format!("#{series_id}")),
                        subtitle: join(&[fmt::episode(o.i("seasonNumber"), o.i("episodeNumber")), o.s("title")]),
                        quality: o.o("episodeFile").o("quality").o("quality").s("name"),
                        date: fmt::instant(o.s("airDateUtc").as_deref()),
                        target: Target::Series(series_id),
                    })
                })
                .collect();
            let total = body.i("totalRecords").unwrap_or(items.len() as i64);
            Ok((items, total))
        }
        _ => {
            let body = api.get(&format!("{path}?page={page}&pageSize={PAGE}&monitored=true")).await?;
            let items: Vec<Item> = body
                .a("records")
                .iter()
                .filter_map(|o| {
                    let id = o.i("id")?;
                    Some(Item {
                        id,
                        title: o.s("title").unwrap_or_else(|| format!("#{id}")),
                        subtitle: o.i("year").filter(|y| *y > 0).map(|y| y.to_string()),
                        quality: if cutoff { o.o("movieFile").o("quality").o("quality").s("name") } else { None },
                        date: movie_release(o),
                        target: Target::Movie(id),
                    })
                })
                .collect();
            let total = body.i("totalRecords").unwrap_or(items.len() as i64);
            Ok((items, total))
        }
    }
}

/// Searches the chosen items (MoviesSearch / EpisodeSearch / AlbumSearch).
async fn search(s: Server, ids: Vec<i64>) -> anyhow::Result<()> {
    let api = Api::new(&s);
    match s.kind {
        ServiceType::Radarr => arr::command(&api, "MoviesSearch", json!({ "movieIds": ids })).await,
        ServiceType::Sonarr => arr::command(&api, "EpisodeSearch", json!({ "episodeIds": ids })).await,
        _ => lidarr::search_albums(&api, &ids).await,
    }
}

/// Searches everything on the list (MissingMoviesSearch, CutoffUnmetMoviesSearch, MissingEpisodeSearch, …).
async fn search_all(s: Server, cutoff: bool) -> anyhow::Result<()> {
    let api = Api::new(&s);
    match s.kind {
        ServiceType::Radarr => {
            let name = if cutoff { "CutoffUnmetMoviesSearch" } else { "MissingMoviesSearch" };
            arr::command(&api, name, json!({ "filterKey": "monitored", "filterValue": "true" })).await
        }
        ServiceType::Sonarr => {
            let name = if cutoff { "CutoffUnmetEpisodeSearch" } else { "MissingEpisodeSearch" };
            arr::command(&api, name, json!({ "monitored": true })).await
        }
        _ => {
            if cutoff {
                lidarr::search_all_cutoff_unmet(&api).await
            } else {
                lidarr::search_all_missing(&api).await
            }
        }
    }
}

struct State {
    server: String,
    cutoff: bool,
    rows: Vec<Item>,
    total: i64,
    page: i64,
    loading: bool,
    error: Option<anyhow::Error>,
    selection: HashSet<i64>,
    /// Bumped on every server or list change, so late answers are dropped.
    generation: u64,
}

type Hook = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

fn call(h: &Hook) {
    let f = h.borrow().clone();
    if let Some(f) = f {
        f()
    }
}

pub fn open(win: &Window, server_id: Option<String>) {
    let all: Vec<Server> = servers::all().into_iter().filter(|s| WANTED_TYPES.contains(&s.kind)).collect();
    let Some(first) = server_id.as_ref().and_then(|id| all.iter().find(|s| &s.id == id)).or(all.first()).cloned() else {
        let w2 = win.clone();
        let (p, _) = w::page(
            t("Wanted"),
            &w::empty_with_button("network-offline-symbolic", t("No Radarr, Sonarr or Lidarr server yet"), None, &f("Add {a0}", &[("a0", &"Radarr")]), move || {
                crate::ui::server_edit::open_new(&w2, ServiceType::Radarr, Default::default())
            }),
        );
        win.push(&p);
        return;
    };
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let (page, header) = w::page(t("Wanted"), &body);
    let title = page.clone();
    let st = Rc::new(RefCell::new(State { server: first.id.clone(), cutoff: false, rows: vec![], total: 0, page: 0, loading: false, error: None, selection: HashSet::new(), generation: 0 }));
    let render_hook: Hook = Rc::new(RefCell::new(None));
    let load_hook: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>> = Rc::new(RefCell::new(None));

    let segment_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let list_holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list_holder.set_vexpand(true);
    let chips_holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&chips_holder);
    body.append(&segment_box);
    body.append(&list_holder);

    // Header buttons: search all, or (with a selection) clear, select all and search selected.
    let clear = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text(t("Clear selection")).css_classes(["flat"]).visible(false).build();
    let select_all = gtk::Button::builder().icon_name("edit-select-all-symbolic").tooltip_text(t("Select all")).css_classes(["flat"]).visible(false).build();
    let search_sel = gtk::Button::builder().icon_name("system-search-symbolic").tooltip_text(t("Search selected")).css_classes(["flat"]).visible(false).build();
    let search_all_btn = gtk::Button::builder().icon_name("system-search-symbolic").tooltip_text(t("Search all")).css_classes(["flat"]).build();
    header.pack_start(&clear);
    header.pack_end(&search_sel);
    header.pack_end(&select_all);
    header.pack_end(&search_all_btn);

    let render: Rc<dyn Fn()> = {
        let (st, list_holder, segment_box, win, title, rh, lh) = (st.clone(), list_holder.clone(), segment_box.clone(), win.clone(), title.clone(), render_hook.clone(), load_hook.clone());
        let (clear, select_all, search_sel, search_all_btn) = (clear.clone(), select_all.clone(), search_sel.clone(), search_all_btn.clone());
        Rc::new(move || {
            let s = st.borrow();
            let Some(server) = servers::by_id(&s.server) else { return };
            let selecting = !s.selection.is_empty();
            title.set_title(&if selecting { f("{a0} selected", &[("a0", &s.selection.len())]) } else { t("Wanted").to_string() });
            clear.set_visible(selecting);
            select_all.set_visible(selecting);
            search_sel.set_visible(selecting);
            search_all_btn.set_visible(!selecting);
            search_all_btn.set_sensitive(s.total > 0);
            // Missing / Cutoff unmet, with the count on the chosen one.
            while let Some(c) = segment_box.first_child() {
                segment_box.remove(&c);
                crate::ui::release::removed(&c);
            }
            let label = |cut: bool| {
                let l = if cut { t("Cutoff unmet") } else { t("Missing") };
                if cut == s.cutoff && s.page > 0 && s.total > 0 { f("{a0} {a1}", &[("a0", &l), ("a1", &s.total)]) } else { l.to_string() }
            };
            let (st2, lh2) = (st.clone(), lh.clone());
            segment_box.append(&w::chips(vec![(false, label(false)), (true, label(true))], Some(s.cutoff), move |cut| {
                if st2.borrow().cutoff == cut {
                    return;
                }
                st2.borrow_mut().cutoff = cut;
                if let Some(l) = lh2.borrow().clone() {
                    l(true);
                }
            }));
            while let Some(c) = list_holder.first_child() {
                list_holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            let col = w::column();
            if let Some(e) = &s.error {
                let g = w::Group::new(None);
                let lh3 = lh.clone();
                g.add(&w::button_row(&server.display_name(), Some(&crate::ui::util::humanize(e)), Some("dialog-warning-symbolic"), move || {
                    if let Some(l) = lh3.borrow().clone() {
                        l(true);
                    }
                }));
                col.append(&g.root);
            }
            if s.page == 0 && s.loading {
                list_holder.append(&w::loading());
                return;
            }
            if s.page > 0 && s.rows.is_empty() && s.error.is_none() {
                list_holder.append(&w::empty("checkbox-checked-symbolic", if s.cutoff { t("Everything meets its cutoff") } else { t("Nothing missing") }, Some(t("Only monitored items are listed."))));
                return;
            }
            let lb = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list", "group-body"]).build();
            lb.set_margin_top(4);
            for it in &s.rows {
                lb.append(&row(&win, &server, it, s.selection.contains(&it.id), &st, &rh));
            }
            if !s.rows.is_empty() {
                col.append(&lb);
            }
            if s.page > 0 && (s.rows.len() as i64) < s.total {
                if s.loading {
                    col.append(&w::loading());
                } else {
                    let lh4 = lh.clone();
                    let more = gtk::Button::builder().label(t("Load more")).halign(gtk::Align::Center).margin_top(14).css_classes(["pill"]).build();
                    more.connect_clicked(move |_| {
                        if let Some(l) = lh4.borrow().clone() {
                            l(false);
                        }
                    });
                    col.append(&more);
                }
            }
            list_holder.append(&w::scroll(&col));
        })
    };
    render_hook.replace(Some(render.clone()));
    // The closure holds itself through render_hook: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&body, { let c = render_hook.clone(); move || drop(c.take()) });

    let load: Rc<dyn Fn(bool)> = {
        let (st, render) = (st.clone(), render.clone());
        Rc::new(move |reset: bool| {
            let (server, cutoff, next, generation) = {
                let mut s = st.borrow_mut();
                if s.loading && !reset {
                    return;
                }
                if reset {
                    s.generation += 1;
                    s.rows.clear();
                    s.page = 0;
                    s.total = 0;
                    s.selection.clear();
                }
                s.loading = true;
                (servers::by_id(&s.server), s.cutoff, if reset { 1 } else { s.page + 1 }, s.generation)
            };
            render();
            let Some(server) = server else { return };
            let (st, render) = (st.clone(), render.clone());
            rt::spawn_local(async move {
                let r = rt::run(load_page(server, cutoff, next)).await;
                {
                    let mut s = st.borrow_mut();
                    if s.generation != generation {
                        return;
                    }
                    s.loading = false;
                    match r {
                        Ok((list, total)) => {
                            for it in list {
                                if !s.rows.iter().any(|x| x.id == it.id) {
                                    s.rows.push(it);
                                }
                            }
                            s.total = total;
                            s.page = next;
                            s.error = None;
                        }
                        Err(e) => s.error = Some(e),
                    }
                }
                render();
            });
        })
    };
    load_hook.replace(Some(load.clone()));
    // The closure holds itself through load_hook: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&body, { let c = load_hook.clone(); move || drop(c.take()) });

    let (st2, l2) = (st.clone(), load.clone());
    chips_holder.append(&w::server_chips(&all, &first.id, move |id| {
        st2.borrow_mut().server = id;
        l2(true);
    }));
    let (st3, r3) = (st.clone(), render.clone());
    clear.connect_clicked(move |_| {
        st3.borrow_mut().selection.clear();
        r3();
    });
    let (st4, r4) = (st.clone(), render.clone());
    select_all.connect_clicked(move |_| {
        {
            let mut s = st4.borrow_mut();
            s.selection = s.rows.iter().map(|x| x.id).collect();
        }
        r4();
    });
    let (st5, r5, w5) = (st.clone(), render.clone(), win.clone());
    search_sel.connect_clicked(move |_| {
        let (server, ids) = {
            let s = st5.borrow();
            (servers::by_id(&s.server), s.selection.iter().copied().collect::<Vec<_>>())
        };
        let Some(server) = server else { return };
        let (st, r) = (st5.clone(), r5.clone());
        w::act(&w5, search(server, ids), t("Search started"), move || {
            st.borrow_mut().selection.clear();
            r();
        });
    });
    let (st6, w6) = (st.clone(), win.clone());
    search_all_btn.connect_clicked(move |_| {
        let (server, cutoff, total) = {
            let s = st6.borrow();
            (servers::by_id(&s.server), s.cutoff, s.total)
        };
        let Some(server) = server else { return };
        let name = server.display_name();
        let text = if cutoff {
            p(
                "Search for an upgrade for the {n} item below its cutoff on {a1}?",
                "Search for upgrades for all {n} items below their cutoff on {a1}? This can take a while.",
                total,
                &[("a1", &name)],
            )
        } else {
            p(
                "Search for the {n} missing item on {a1}? This asks your indexers for it.",
                "Search for all {n} missing items on {a1}? This asks your indexers for each one and can take a while.",
                total,
                &[("a1", &name)],
            )
        };
        let w7 = w6.clone();
        w::confirm(&w6, t("Search all"), Some(&text), t("Search"), false, move || {
            w::act(&w7, search_all(server.clone(), cutoff), t("Search started"), || {});
        });
    });
    call(&render_hook);
    load(true);
    win.push(&page);
}

fn row(win: &Window, server: &Server, it: &Item, selected: bool, st: &Rc<RefCell<State>>, render: &Hook) -> gtk::ListBoxRow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    b.set_margin_start(14);
    b.set_margin_end(6);
    b.set_margin_top(8);
    b.set_margin_bottom(8);
    let icon = gtk::Image::from_icon_name(if selected { "object-select-symbolic" } else { server.kind.icon() });
    icon.add_css_class(if selected { "accent-text" } else { "dim-label" });
    b.append(&icon);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_hexpand(true);
    col.append(&gtk::Label::builder().label(&it.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
    if let Some(sub) = join(&[it.subtitle.clone(), it.date.map(fmt::date)]) {
        col.append(&gtk::Label::builder().label(sub).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label", "caption"]).build());
    }
    if let Some(q) = &it.quality {
        let c = w::chip(q, "");
        c.set_halign(gtk::Align::Start);
        col.append(&c);
    }
    b.append(&col);
    let (w1, s1, id) = (win.clone(), server.clone(), it.id);
    b.append(&w::icon_button("system-search-symbolic", t("Search"), move |_| {
        w::act(&w1, search(s1.clone(), vec![id]), t("Search started"), || {});
    }));
    let r = gtk::ListBoxRow::builder().child(&b).activatable(true).build();
    if selected {
        r.add_css_class("wanted-selected");
    }
    let toggle = {
        let (st, render) = (st.clone(), render.clone());
        move || {
            {
                let mut s = st.borrow_mut();
                if !s.selection.remove(&id) {
                    s.selection.insert(id);
                }
            }
            call(&render);
        }
    };
    let lp = gtk::GestureLongPress::new();
    let t1 = toggle.clone();
    lp.connect_pressed(move |g, _, _| {
        crate::haptic::haptic(crate::app_id(), crate::haptic::FIRM);
        g.set_state(gtk::EventSequenceState::Claimed);
        t1();
    });
    r.add_controller(lp);
    let click = gtk::GestureClick::new();
    let (st2, w2, sid, target) = (st.clone(), win.clone(), server.id.clone(), it.target.clone());
    click.connect_released(move |g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        if !st2.borrow().selection.is_empty() {
            toggle();
            return;
        }
        match target {
            Target::Movie(m) => crate::ui::movies::open_movie(&w2, &sid, m),
            Target::Series(s) => crate::ui::series::open_series(&w2, &sid, s),
            Target::Artist(a) => crate::ui::music::open_artist(&w2, &sid, a),
        }
    });
    r.add_controller(click);
    r
}
