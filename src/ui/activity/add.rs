// SPDX-License-Identifier: GPL-3.0-only
//! Add torrent (AddTorrentScreen.kt): magnet links or http(s) .torrent links (several at once, one per
//! line), or a .torrent file; category, server and "add stopped". Also opened for magnet: links and
//! .torrent files handed to ArrCtrl.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;

use super::qbit_error;
use crate::api::Api;
use crate::api::qbit;
use crate::data::servers::{self, ServiceType};
use crate::i18n::{p, t};
use crate::rt;
use crate::ui::util::{Message, fail};
use crate::ui::widgets::{self as w, Group};
use crate::ui::window::Window;

/// Largest .torrent file accepted; real ones are a few hundred KB at most.
const MAX_TORRENT_BYTES: u64 = 10 * 1024 * 1024;

/// Links that qBittorrent can add: magnets, and http(s) links to .torrent files.
pub fn extract_links(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>')) {
        let l = word.to_lowercase();
        if (l.starts_with("magnet:?") || l.starts_with("http://") || l.starts_with("https://")) && word.len() > 8 && !out.iter().any(|x| x == word) {
            out.push(word.to_string());
        }
    }
    out
}

/// A file name safe to hand to qBittorrent: no folders, only plain characters, ending in .torrent.
fn safe_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let base: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || " ._()[]-".contains(c) { c } else { '_' }).collect();
    let base = base.trim().trim_start_matches('.').chars().take(120).collect::<String>();
    if base.trim().is_empty() {
        return "file.torrent".into();
    }
    if base.to_lowercase().ends_with(".torrent") { base } else { format!("{base}.torrent") }
}

fn read_torrent(path: &PathBuf) -> anyhow::Result<Vec<u8>> {
    let meta = std::fs::metadata(path).map_err(|_| Message(t("Couldn't read the file").into()))?;
    if meta.len() > MAX_TORRENT_BYTES {
        return fail(t("That file is too big to be a .torrent file"));
    }
    let bytes = std::fs::read(path).map_err(|_| Message(t("Couldn't read the file").into()))?;
    // Every .torrent file is a bencoded dictionary, so it starts with "d".
    if bytes.first() != Some(&b'd') {
        return fail(t("That isn't a .torrent file"));
    }
    Ok(bytes)
}

pub(super) fn open(win: &Window, link: Option<String>, file: Option<PathBuf>) {
    let qbits = servers::of_type(ServiceType::Qbittorrent);
    if qbits.is_empty() {
        let wn = win.clone();
        let e = w::empty_with_button(
            "folder-download-symbolic",
            t("No qBittorrent server"),
            Some(t("Add your qBittorrent server to add torrents from ArrCtrl.")),
            &crate::i18n::f("Add {a0}", &[("a0", &"qBittorrent")]),
            move || crate::ui::server_edit::open_new(&wn, ServiceType::Qbittorrent, Default::default()),
        );
        let (page, _) = w::page(t("Add torrent"), &e);
        win.push(&page);
        return;
    }
    let col = w::column();
    let file = Rc::new(RefCell::new(file));
    let server = Rc::new(RefCell::new(qbits[0].clone()));
    let category = Rc::new(RefCell::new(String::new()));
    let stopped = Rc::new(std::cell::Cell::new(false));

    // Link or file.
    let link_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    link_box.set_margin_start(14);
    link_box.set_margin_end(14);
    link_box.set_margin_top(8);
    link_box.append(&gtk::Label::builder().label(t("Magnet link or URL")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["caption-heading"]).build());
    let view = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).input_hints(gtk::InputHints::NO_SPELLCHECK).accepts_tab(false).top_margin(10).bottom_margin(10).left_margin(10).right_margin(10).css_classes(["card"]).build();
    view.set_size_request(-1, 110);
    view.buffer().set_text(link.as_deref().unwrap_or(""));
    w::follows_cursor(&view);
    link_box.append(&view);
    link_box.append(&w::text(t("Several links at once work too, one per line"), &["caption", "dim-label"]));
    let pick = gtk::Button::builder().halign(gtk::Align::Start).margin_top(4).build();
    let pick_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    pick_row.append(&gtk::Image::from_icon_name("document-open-symbolic"));
    pick_row.append(&gtk::Label::builder().label(t("Choose a .torrent file")).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build());
    pick.set_child(Some(&pick_row));
    link_box.append(&pick);
    col.append(&link_box);

    let file_group = Group::new(Some(t("File")));
    col.append(&file_group.root);

    let options = Group::new(Some(t("Options")));
    col.append(&options.root);
    // The Category row, swapped in place in the options list when the categories (re)load.
    let cat_holder = CatSlot { list: options.list.clone(), row: Rc::new(RefCell::new(None)), pos: if qbits.len() > 1 { 1 } else { 0 } };
    if qbits.len() > 1 {
        let (srv, cat, ch, wn) = (server.clone(), category.clone(), cat_holder.clone(), win.clone());
        let list = qbits.clone();
        options.add(&w::choice_row(win, t("qBittorrent server"), Some("network-server-symbolic"), qbits.iter().map(|s| (s.id.clone(), s.display_name())).collect(), qbits[0].id.clone(), move |id| {
            if let Some(s) = list.iter().find(|s| s.id == id) {
                srv.replace(s.clone());
                load_categories(&wn, &ch, s.clone(), cat.clone());
            }
        }));
    }
    let st = stopped.clone();
    options.add(&w::switch_row(t("Add stopped"), Some(t("Don't start downloading straight away")), None, false, move |v| st.set(v)));
    load_categories(win, &cat_holder, qbits[0].clone(), category.clone());

    let add = w::cta(t("Add torrent"), None, |_| {});
    add.set_margin_start(14);
    add.set_margin_end(14);
    add.set_margin_top(16);
    col.append(&add);

    // What's shown depends on whether a file is chosen, and the button on what's typed.
    let refresh: Rc<dyn Fn()> = {
        let (file, view, link_box, fg, add) = (file.clone(), view.clone(), link_box.clone(), file_group.clone(), add.clone());
        let me: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::default();
        let me2 = me.clone();
        let f: Rc<dyn Fn()> = Rc::new(move || {
            let chosen = file.borrow().clone();
            link_box.set_visible(chosen.is_none());
            fg.clear();
            fg.set_visible(chosen.is_some());
            if let Some(p) = &chosen {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| t("Torrent file").into());
                let r = w::row(&name, None, Some("text-x-generic-symbolic"));
                let (file, me) = (file.clone(), me2.clone());
                r.add_suffix(&w::icon_button("window-close-symbolic", t("Remove"), move |_| {
                    file.replace(None);
                    if let Some(f) = me.borrow().clone() {
                        f();
                    }
                }));
                fg.add(&r);
            }
            let buf = view.buffer();
            let links = extract_links(&buf.text(&buf.start_iter(), &buf.end_iter(), false));
            add.set_sensitive(chosen.is_some() || !links.is_empty());
            let label = if chosen.is_none() && links.len() > 1 { p("Add {n} torrent", "Add {n} torrents", links.len() as i64, &[]) } else { t("Add torrent").to_string() };
            if let Some(c) = add.child().and_downcast::<gtk::Label>() {
                c.set_label(&label);
            }
        });
        me.replace(Some(f.clone()));
        f
    };
    let r2 = refresh.clone();
    // The buffer isn't a widget (release.rs doesn't drop its handlers): drop them with the view.
    crate::ui::release::on_close(&view, { let b: gtk::glib::Object = view.buffer().upcast(); move || unsafe { gtk::glib::gobject_ffi::g_signal_handlers_destroy(b.as_ptr()) } });
    view.buffer().connect_changed(move |_| r2());
    {
        let (wn, file, r3) = (win.clone(), file.clone(), refresh.clone());
        pick.connect_clicked(move |_| {
            crate::ui::lock::expect_return();
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(t("Torrent file")));
            filter.add_mime_type("application/x-bittorrent");
            filter.add_suffix("torrent");
            let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let dialog = gtk::FileDialog::builder().title(t("Choose a .torrent file")).filters(&filters).modal(true).build();
            let (file, r4) = (file.clone(), r3.clone());
            dialog.open(Some(wn.widget()), gtk::gio::Cancellable::NONE, move |res| {
                if let Some(p) = res.ok().and_then(|f| f.path()) {
                    file.replace(Some(p));
                    r4();
                }
            });
        });
    }
    {
        let (wn, file, view, server, category, stopped) = (win.clone(), file.clone(), view.clone(), server.clone(), category.clone(), stopped.clone());
        add.connect_clicked(move |b| {
            let buf = view.buffer();
            let links = extract_links(&buf.text(&buf.start_iter(), &buf.end_iter(), false));
            let (api, chosen, cat, stop) = (Api::new(&server.borrow()), file.borrow().clone(), category.borrow().clone(), stopped.get());
            b.set_sensitive(false);
            let (b, wn) = (b.clone(), wn.clone());
            rt::spawn_local(async move {
                let r = rt::run(async move {
                    let cat = Some(cat.as_str()).filter(|c| !c.is_empty());
                    match chosen {
                        Some(p) => {
                            let bytes = read_torrent(&p)?;
                            let name = safe_name(&p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                            qbit::add_file(&api, &name, bytes, cat, stop).await
                        }
                        None => qbit::add_links(&api, &links, cat, stop).await,
                    }
                })
                .await;
                b.set_sensitive(true);
                match r {
                    Ok(()) => {
                        wn.toast(t("Added to qBittorrent"));
                        wn.pop();
                    }
                    Err(e) => wn.toast(&qbit_error(&e)),
                }
            });
        });
    }
    refresh();
    let (page, _) = w::page(t("Add torrent"), &w::scroll(&col));
    win.push(&page);
}

#[derive(Clone)]
struct CatSlot {
    list: gtk::ListBox,
    row: Rc<RefCell<Option<adw::ActionRow>>>,
    pos: i32,
}

fn load_categories(win: &Window, holder: &CatSlot, server: crate::data::servers::Server, category: Rc<RefCell<String>>) {
    let (holder, win) = (holder.clone(), win.clone());
    let api = Api::new(&server);
    rt::spawn_local(async move {
        let cats = rt::run(async move { qbit::categories(&api).await.unwrap_or_default() }).await;
        if !category.borrow().is_empty() && !cats.contains(&category.borrow()) {
            category.replace(String::new());
        }
        let mut opts = vec![(String::new(), t("No category").to_string())];
        opts.extend(cats.into_iter().map(|c| (c.clone(), c)));
        let cur = category.borrow().clone();
        let row = w::choice_row(&win, t("Category"), Some("folder-symbolic"), opts, cur, move |c| {
            category.replace(c);
        });
        if let Some(old) = holder.row.borrow_mut().take() {
            holder.list.remove(&old);
        }
        holder.list.insert(&row, holder.pos);
        holder.row.replace(Some(row));
    });
}
