// SPDX-License-Identifier: GPL-3.0-only
//! Music (More → Library → Music, only with a Lidarr server): your Lidarr artists, one server at a
//! time, with search, filters and add (MusicScreen.kt). Tap an artist for its albums.

mod add;
mod artist;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::Api;
use crate::api::arr::{HistoryKind, Tag};
use crate::api::lidarr::{self, Artist};
use crate::data::servers::{self, ServiceType};
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::window::Window;
use crate::ui::{images, widgets as w};

pub use add::open as open_add;
pub use artist::open as open_artist;

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Monitored,
    Unmonitored,
    Missing,
    Downloading,
}

fn filter_label(f: Filter) -> &'static str {
    match f {
        Filter::All => t("All"),
        Filter::Monitored => t("Monitored"),
        Filter::Unmonitored => t("Unmonitored"),
        Filter::Missing => t("Missing"),
        Filter::Downloading => t("Downloading"),
    }
}

/// A square picture (artist posters and album covers), exactly `size` wide: a picture on its own grew with a row that got
/// higher, and took the room of the name beside it.
pub(crate) fn square(server: &servers::Server, path: &str, size: i32) -> gtk::Overlay {
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).css_classes(["poster-small"]).overflow(gtk::Overflow::Hidden).build();
    images::load(&pic, server, path);
    let room = gtk::Box::new(gtk::Orientation::Vertical, 0);
    room.set_size_request(size, size);
    let o = gtk::Overlay::builder().child(&room).halign(gtk::Align::Start).valign(gtk::Align::Center).build();
    o.add_overlay(&pic);
    o
}

pub(crate) fn history_label(k: HistoryKind) -> &'static str {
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

pub(crate) fn new_items_label(v: &str) -> String {
    match v {
        "new" => t("Only albums newer than the latest"),
        "none" => t("None"),
        _ => t("All new albums"),
    }
    .into()
}

/// The tags picker (TagsPicker): every tag with a check box; `on` gets the chosen ids.
pub(crate) fn tags_dialog(win: &Window, all: &[Tag], initial: &[i64], on: impl Fn(Vec<i64>) + 'static) {
    let d = adw::AlertDialog::new(Some(t("Tags")), None);
    let mut sorted = all.to_vec();
    sorted.sort_by_key(|x| x.label.to_lowercase());
    let checks: Vec<(i64, gtk::CheckButton)> = sorted.iter().map(|x| (x.id, gtk::CheckButton::builder().label(&x.label).active(initial.contains(&x.id)).build())).collect();
    checks.iter().for_each(|(_, c)| crate::ui::widgets::wrap_check(c));
    if all.is_empty() {
        d.set_body(t("No tags yet. Create them in the web UI."));
    } else {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for (_, c) in &checks {
            b.append(c);
        }
        d.set_extra_child(Some(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(360).child(&b).build()));
    }
    d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Save"))]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on(checks.iter().filter(|(_, c)| c.is_active()).map(|(i, _)| *i).collect());
        }
    });
    d.present(Some(win.widget()));
}

/// A flat action button with a label under it (ActionButton).
pub(crate) fn action_button(icon: &str, label: &str, danger: bool, on: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.append(&gtk::Image::from_icon_name(icon));
    b.append(&gtk::Label::builder().label(crate::ui::movies::page::short_lines(label)).css_classes(["caption"]).justify(gtk::Justification::Center).build());
    let btn = gtk::Button::builder().child(&b).css_classes(["flat"]).width_request(84).build();
    if danger {
        btn.add_css_class("error-text");
    }
    btn.connect_clicked(move |_| on());
    btn
}

/// A list row with any content that opens something when tapped.
pub(crate) fn tap_row(child: &impl IsA<gtk::Widget>, on: impl Fn() + 'static) -> gtk::ListBoxRow {
    let r = gtk::ListBoxRow::builder().child(child).activatable(true).build();
    let g = gtk::GestureClick::new();
    g.connect_released(move |g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        on();
    });
    r.add_controller(g);
    r
}

fn artist_row(a: &Artist, downloading: bool) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    row.set_margin_start(12);
    row.set_margin_end(12);
    row.set_margin_top(8);
    row.set_margin_bottom(8);
    row.append(&square(&a.server, &lidarr::poster(a.id, false), 54));
    let col = gtk::Box::new(gtk::Orientation::Vertical, 3);
    col.set_hexpand(true);
    col.append(&gtk::Label::builder().label(&a.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(crate::ui::widgets::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
    let mut meta = vec![p("{n} album", "{n} albums", a.album_count, &[]), format!("{}/{}", a.track_file_count, a.track_count)];
    if a.size_on_disk > 0 {
        meta.push(fmt::bytes(a.size_on_disk));
    }
    col.append(&gtk::Label::builder().label(meta.join(" · ")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(w::name_lines()).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["mono", "dim-label", "caption"]).build());
    col.append(&w::progress(a.progress(), if a.monitored && !a.complete() { "accent" } else { "" }));
    let chips = adw::WrapBox::builder().child_spacing(6).line_spacing(4).build();
    if downloading {
        chips.append(&w::chip(t("Downloading"), "accent"));
    }
    if !a.monitored {
        chips.append(&w::chip(t("Unmonitored"), ""));
    }
    if chips.first_child().is_some() {
        col.append(&chips);
    }
    row.append(&col);
    row
}

struct State {
    server: String,
    artists: Vec<Artist>,
    downloading: HashSet<i64>,
    loaded: bool,
    error: Option<anyhow::Error>,
    query: String,
    filter: Filter,
}

type Hook = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

fn call(h: &Hook) {
    let f = h.borrow().clone();
    if let Some(f) = f {
        f()
    }
}

/// Opens Music.
pub fn open_music(win: &Window) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let (page, header) = w::page(t("Music"), &body);
    let st = Rc::new(RefCell::new(State { server: String::new(), artists: vec![], downloading: HashSet::new(), loaded: false, error: None, query: String::new(), filter: Filter::All }));
    let build_hook: Hook = Rc::new(RefCell::new(None));
    let load_hook: Hook = Rc::new(RefCell::new(None));

    let search_entry = gtk::SearchEntry::builder().placeholder_text(t("Search artists")).margin_start(14).margin_end(14).margin_top(4).margin_bottom(4).visible(false).build();
    crate::ui::hint::fits(&search_entry);
    let list_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list_box.set_vexpand(true);

    // Fills the artist list from the state.
    let show_list: Rc<dyn Fn()> = {
        let (st, list_box, win, load_hook) = (st.clone(), list_box.clone(), win.clone(), load_hook.clone());
        Rc::new(move || {
            while let Some(c) = list_box.first_child() {
                list_box.remove(&c);
                crate::ui::release::removed(&c);
            }
            let s = st.borrow();
            let Some(server) = servers::by_id(&s.server) else { return };
            if !s.loaded {
                list_box.append(&w::loading());
                return;
            }
            if s.artists.is_empty() {
                if let Some(e) = &s.error {
                    let l = load_hook.clone();
                    list_box.append(&w::error_view(e, move || call(&l)));
                    return;
                }
            }
            let q = s.query.trim().to_lowercase();
            let visible: Vec<&Artist> = s
                .artists
                .iter()
                .filter(|a| {
                    (q.is_empty() || a.name.to_lowercase().contains(&q))
                        && match s.filter {
                            Filter::All => true,
                            Filter::Monitored => a.monitored,
                            Filter::Unmonitored => !a.monitored,
                            Filter::Missing => a.monitored && a.track_count > 0 && !a.complete(),
                            Filter::Downloading => s.downloading.contains(&a.id),
                        }
                })
                .collect();
            if visible.is_empty() {
                list_box.append(&w::empty("folder-music-symbolic", if s.artists.is_empty() { t("No artists yet") } else { t("No artists match") }, None));
                return;
            }
            let lb = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list", "group-body"]).build();
            lb.set_margin_top(4);
            if let Some(e) = &s.error {
                lb.append(&w::row(&server.display_name(), Some(&crate::ui::util::humanize(e)), Some("dialog-warning-symbolic")));
            }
            for a in visible {
                let (win, sid, id) = (win.clone(), server.id.clone(), a.id);
                lb.append(&tap_row(&artist_row(a, s.downloading.contains(&a.id)), move || open_artist(&win, &sid, id)));
            }
            let col = w::column();
            col.append(&lb);
            list_box.append(&w::scroll(&col));
        })
    };
    let load: Rc<dyn Fn()> = {
        let (st, show_list) = (st.clone(), show_list.clone());
        Rc::new(move || {
            let Some(server) = servers::by_id(&st.borrow().server) else { return };
            let api = Api::new(&server);
            let (st, show_list) = (st.clone(), show_list.clone());
            let sid = server.id.clone();
            rt::spawn_local(async move {
                let (a, q) = rt::run(async move {
                    let a = lidarr::artists(&api).await;
                    let q = lidarr::queued_artist_ids(&api).await.unwrap_or_default();
                    (a, q)
                })
                .await;
                {
                    let mut s = st.borrow_mut();
                    if s.server != sid {
                        return;
                    }
                    match a {
                        Ok(mut list) => {
                            list.sort_by(|a, b| a.sort_name.cmp(&b.sort_name));
                            s.artists = list;
                            s.error = None;
                        }
                        Err(e) => s.error = Some(e),
                    }
                    s.downloading = q.into_iter().collect();
                    s.loaded = true;
                }
                show_list();
            });
        })
    };
    load_hook.replace(Some(load.clone()));
    // The closure holds itself through load_hook: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&list_box, { let c = load_hook.clone(); move || drop(c.take()) });

    // Builds the screen for the chosen server (or the empty state without a Lidarr server).
    let build: Rc<dyn Fn()> = {
        let (st, body, win, load, search_entry, list_box, show_list, build_hook) = (st.clone(), body.clone(), win.clone(), load.clone(), search_entry.clone(), list_box.clone(), show_list.clone(), build_hook.clone());
        Rc::new(move || {
            while let Some(c) = body.first_child() {
                body.remove(&c);
                crate::ui::release::removed(&c);
            }
            let lidarrs = servers::of_type(ServiceType::Lidarr);
            let chosen = st.borrow().server.clone();
            let Some(server) = lidarrs.iter().find(|s| s.id == chosen).or(lidarrs.first()).cloned() else {
                let win2 = win.clone();
                body.append(&w::empty_with_button(
                    "folder-music-symbolic",
                    t("No Lidarr server yet"),
                    Some(crate::ui::you::no_servers().unwrap_or(t("Add your Lidarr server to see your artists and albums here."))),
                    &f("Add {a0}", &[("a0", &"Lidarr")]),
                    move || crate::ui::server_edit::open_new(&win2, ServiceType::Lidarr, Default::default()),
                ));
                return;
            };
            {
                let mut s = st.borrow_mut();
                if s.server != server.id {
                    s.server = server.id.clone();
                    s.artists.clear();
                    s.loaded = false;
                    s.error = None;
                }
            }
            let (st2, bh) = (st.clone(), build_hook.clone());
            body.append(&w::server_chips(&lidarrs, &server.id, move |id| {
                st2.borrow_mut().server = id;
                call(&bh);
            }));
            let (st3, sl) = (st.clone(), show_list.clone());
            let filter = st.borrow().filter;
            body.append(&w::chips(
                [Filter::All, Filter::Monitored, Filter::Unmonitored, Filter::Missing, Filter::Downloading].into_iter().map(|x| (x, filter_label(x).to_string())).collect(),
                Some(filter),
                move |x| {
                    st3.borrow_mut().filter = x;
                    sl();
                },
            ));
            body.append(&search_entry);
            body.append(&list_box);
            show_list();
            load();
        })
    };
    build_hook.replace(Some(build.clone()));
    // The closure holds itself through build_hook: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&list_box, { let c = build_hook.clone(); move || drop(c.take()) });
    {
        let (st, sl) = (st.clone(), show_list.clone());
        search_entry.connect_search_changed(move |e| {
            st.borrow_mut().query = e.text().to_string();
            sl();
        });
    }
    let (se, st2) = (search_entry.clone(), st.clone());
    let search = w::icon_button("system-search-symbolic", t("Search"), move |_| {
        let on = !se.is_visible();
        se.set_visible(on);
        if on {
            se.grab_focus();
        } else {
            se.set_text("");
            st2.borrow_mut().query.clear();
        }
    });
    let (w2, st3) = (win.clone(), st.clone());
    let add = w::icon_button("list-add-symbolic", t("Add artist"), move |_| {
        let id = st3.borrow().server.clone();
        if !id.is_empty() {
            open_add(&w2, &id);
        }
    });
    let (w3, st4) = (win.clone(), st.clone());
    // Not a second magnifier next to Search.
    let wanted = w::icon_button("find-location-symbolic", t("Wanted"), move |_| {
        let id = st4.borrow().server.clone();
        crate::ui::wanted::open(&w3, Some(id).filter(|i| !i.is_empty()));
    });
    header.pack_end(&add);
    header.pack_end(&wanted);
    header.pack_end(&search);
    build();
    // Loads again whenever the screen comes back (after adding, editing or deleting an artist).
    let first = std::cell::Cell::new(true);
    page.connect_shown(move |_| {
        if !first.replace(false) {
            load();
        }
    });
    drop(build);
    win.push(&page);
}
