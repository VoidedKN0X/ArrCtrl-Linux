// SPDX-License-Identifier: GPL-3.0-only
//! The frame shared by the More tools (ToolScaffold.kt): a page with a chip per server when there's
//! more than one of the kind, an offer to add one when there's none, plus stat tiles, text tabs,
//! multi-line list entries and paged lists with "Load more".

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use adw::prelude::*;

use crate::data::servers::{self, Server, ServiceType};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

/// Opens a tool page for `kind`. `build` makes the content for the chosen server; the refresh button
/// and switching server build it again.
pub fn scaffold(win: &Window, title: &str, kind: ServiceType, build: impl Fn(&Window, &Server) -> gtk::Widget + 'static) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let (page, header) = widgets::page(title, &body);
    let list = servers::of_type(kind);
    if list.is_empty() {
        let w = win.clone();
        body.append(&widgets::empty_with_button(
            "network-offline-symbolic",
            &f("No {a0} server yet", &[("a0", &kind.label())]),
            None,
            &f("Add {a0}", &[("a0", &kind.label())]),
            move || crate::ui::server_edit::open_new(&w, kind, Default::default()),
        ));
        win.push(&page);
        return;
    }
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.set_vexpand(true);
    let chosen = Rc::new(RefCell::new(list[0].id.clone()));
    let build: Rc<dyn Fn(&Window, &Server) -> gtk::Widget> = Rc::new(build);
    let fill: Rc<dyn Fn()> = {
        let (holder, chosen, w, build) = (holder.clone(), chosen.clone(), win.clone(), build.clone());
        Rc::new(move || {
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            if let Some(s) = servers::by_id(&chosen.borrow()) {
                holder.append(&build(&w, &s));
            }
        })
    };
    let fill2 = fill.clone();
    let c2 = chosen.clone();
    body.append(&widgets::server_chips(&list, &list[0].id, move |id| {
        c2.replace(id);
        fill2();
    }));
    body.append(&holder);
    let fill3 = fill.clone();
    header.pack_end(&widgets::icon_button("view-refresh-symbolic", t("Refresh"), move |_| fill3()));
    fill();
    win.push(&page);
}

/// Text tabs (SecondaryTabRow): chips on top, the chosen tab's content built fresh below.
pub fn tabs(names: Vec<String>, build: impl Fn(usize) -> gtk::Widget + 'static) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_vexpand(true);
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.set_vexpand(true);
    let build = Rc::new(build);
    let show = {
        let (holder, build) = (holder.clone(), build.clone());
        move |i: usize| {
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
                crate::ui::release::removed(&c);
            }
            holder.append(&build(i));
        }
    };
    let items = names.into_iter().enumerate().collect();
    let s2 = show.clone();
    b.append(&widgets::chips(items, Some(0), move |i| s2(i)));
    b.append(&holder);
    show(0);
    b.upcast()
}

/// A row of number tiles: (label, value, highlight in red).
pub fn stat_tiles(items: &[(String, String, bool)]) -> gtk::Widget {
    // (Next to each other when there is room, otherwise in two columns.)
    let b = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).min_children_per_line(2).max_children_per_line(items.len().max(2) as u32).column_spacing(8).row_spacing(6).homogeneous(true).margin_start(20).margin_end(20).margin_top(6).margin_bottom(6).build();
    for (label, value, hi) in items {
        let c = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let v = gtk::Label::builder().label(value).xalign(0.0).css_classes(["stat-value"]).ellipsize(gtk::pango::EllipsizeMode::End).build();
        if *hi {
            v.add_css_class("error-text");
        }
        c.append(&v);
        c.append(&gtk::Label::builder().label(label.as_str()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["stat-label"]).build());
        b.append(&gtk::FlowBoxChild::builder().focusable(false).css_classes(["plain"]).child(&c).build());
    }
    b.upcast()
}

/// A wrapping row of chips.
pub fn chip_flow(chips: Vec<gtk::Label>) -> adw::WrapBox {
    let fb = adw::WrapBox::builder().child_spacing(6).line_spacing(4).build();
    for c in chips {
        fb.append(&c);
    }
    fb.set_visible(fb.first_child().is_some());
    fb
}

/// A multi-line list row: title, chips, then lines as (text, css class). Tappable when `on` is set.
pub fn entry(title: &str, chips: Vec<gtk::Label>, lines: Vec<(String, &str)>, on: Option<Rc<dyn Fn()>>) -> gtk::ListBoxRow {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).margin_start(14).margin_end(14).margin_top(10).margin_bottom(10).build();
    let tl = widgets::text(title, &[]);
    tl.set_lines(3);
    tl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    b.append(&tl);
    let fb = chip_flow(chips);
    b.append(&fb);
    for (l, css) in lines.into_iter().filter(|(l, _)| !l.is_empty()) {
        let lab = widgets::text(&l, &["caption"]);
        lab.add_css_class(if css.is_empty() { "dim-label" } else { css });
        b.append(&lab);
    }
    let row = gtk::ListBoxRow::builder().child(&b).activatable(on.is_some()).build();
    if let Some(on) = on {
        let g = gtk::GestureClick::new();
        g.connect_released(move |_, _, _, _| on());
        row.add_controller(g);
    }
    row
}

/// The chips box inside an [entry] row (to add "Sent" later).
pub fn entry_chips(row: &gtk::ListBoxRow) -> Option<adw::WrapBox> {
    row.child()?.first_child()?.next_sibling()?.downcast().ok()
}

pub type PageFuture<T> = Pin<Box<dyn Future<Output = anyhow::Result<(Vec<T>, i64)>> + Send>>;

/// A list that loads in pages: `load(offset)` gives a page and the total; "Load more" fetches the next.
/// `head` builds a line over the list from the total; `row` builds each item.
pub fn paged<T: Send + 'static>(
    load: impl Fn(usize) -> PageFuture<T> + 'static,
    head: impl Fn(i64) -> Option<gtk::Widget> + 'static,
    row: impl Fn(&T) -> gtk::Widget + 'static,
    empty: (&'static str, String),
) -> gtk::Widget {
    let stack = gtk::Stack::builder().vexpand(true).build();
    stack.add_named(&widgets::loading(), Some("loading"));
    let body = widgets::column();
    let top = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&top);
    let group = Group::new(None);
    body.append(&group.root);
    let more = gtk::Button::builder().label(t("Load more")).halign(gtk::Align::Center).margin_top(14).css_classes(["pill"]).visible(false).build();
    body.append(&more);
    stack.add_named(&widgets::scroll(&body), Some("content"));
    let count = Rc::new(Cell::new(0usize));
    let load: Rc<dyn Fn(usize) -> PageFuture<T>> = Rc::new(load);
    let row: Rc<dyn Fn(&T) -> gtk::Widget> = Rc::new(row);
    let head = Rc::new(head);
    let fetch: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>> = Rc::new(RefCell::new(None));
    let f: Rc<dyn Fn(bool)> = {
        let (stack, top, group, more, count, load, row, head, fetch_ref) = (stack.clone(), top.clone(), group.clone(), more.clone(), count.clone(), load.clone(), row.clone(), head.clone(), fetch.clone());
        Rc::new(move |reset: bool| {
            let offset = if reset { 0 } else { count.get() };
            let fut = load(offset);
            more.set_sensitive(false);
            let (stack, top, group, more, count, row, head, fetch_ref) = (stack.clone(), top.clone(), group.clone(), more.clone(), count.clone(), row.clone(), head.clone(), fetch_ref.clone());
            let empty = empty.clone();
            rt::spawn_local(async move {
                more.set_sensitive(true);
                match rt::run(fut).await {
                    Ok((items, total)) => {
                        if reset {
                            group.clear();
                            count.set(0);
                            while let Some(c) = top.first_child() {
                                top.remove(&c);
                                crate::ui::release::removed(&c);
                            }
                            if let Some(h) = head(total) {
                                top.append(&h);
                            }
                        }
                        if reset && items.is_empty() {
                            if let Some(old) = stack.child_by_name("empty") {
                                stack.remove(&old);
                                // Never shown again: its handlers go with it (release.rs).
                                crate::ui::release::removed(&old);
                            }
                            stack.add_named(&widgets::empty(empty.0, &empty.1, None), Some("empty"));
                            stack.set_visible_child_name("empty");
                            return;
                        }
                        for it in &items {
                            group.add(&row(it));
                        }
                        count.set(count.get() + items.len());
                        more.set_visible((count.get() as i64) < total && !items.is_empty());
                        stack.set_visible_child_name("content");
                    }
                    Err(e) => {
                        if reset {
                            if let Some(old) = stack.child_by_name("error") {
                                stack.remove(&old);
                                // Never shown again: its handlers go with it (release.rs).
                                crate::ui::release::removed(&old);
                            }
                            let fr = fetch_ref.clone();
                            stack.add_named(&widgets::error_view(&e, move || if let Some(f) = fr.borrow().clone() { f(true) }), Some("error"));
                            stack.set_visible_child_name("error");
                        } else if let Some(w) = Window::current() {
                            w.toast(&crate::ui::util::humanize(&e));
                        }
                    }
                }
            });
        })
    };
    fetch.replace(Some(f.clone()));
    // The closure holds itself through fetch: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&stack, { let c = fetch.clone(); move || drop(c.take()) });
    let f2 = f.clone();
    more.connect_clicked(move |_| f2(false));
    f(true);
    stack.upcast()
}

/// A muted line of text with the usual side margins (summaries over lists).
pub fn summary(text: &str) -> gtk::Widget {
    let l = widgets::text(text, &["dim-label"]);
    l.set_margin_start(22);
    l.set_margin_end(22);
    l.set_margin_top(8);
    l.upcast()
}

/// A small dialog (CtrlSheet): title, then `content`, scrolling when tall.
pub fn sheet(win: &Window, title: &str, content: &impl IsA<gtk::Widget>) -> adw::Dialog {
    let d = adw::Dialog::builder().title(title).build();
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.set_margin_start(18);
    b.set_margin_end(18);
    b.set_margin_bottom(18);
    b.append(content);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(600).child(&b).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    crate::ui::sheet::follow(&d, 420);
    crate::ui::says::says(&d);
    d.present(Some(win.widget()));
    d
}

/// A full-width button for sheets.
pub fn sheet_button(label: &str, icon: &str, suggested: bool, on: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().child(&adw::ButtonContent::builder().label(label).icon_name(icon).build()).build();
    if suggested {
        b.add_css_class("suggested-action");
    }
    b.connect_clicked(move |_| on());
    b
}
