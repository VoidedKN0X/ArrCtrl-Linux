// SPDX-License-Identifier: GPL-3.0-only
//! Manual import (ManualImportScreen.kt): the files of a stuck download, what Radarr or Sonarr thinks each
//! one is (re-mappable to another movie, or series and episodes), and importing the chosen ones.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;

use super::{on_tap, sheet, sheet_box};
use crate::api::Api;
use crate::api::arr::{self, EpisodeEntry, ImportFile, LibraryEntry};
use crate::data::servers::{self, ServiceType};
use crate::fmt;
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::widgets::{self as w, Group};
use crate::ui::window::Window;

struct State {
    win: Window,
    api: Api,
    sonarr: bool,
    download_id: String,
    title: String,
    files: RefCell<Option<Vec<ImportFile>>>,
    selected: RefCell<HashSet<String>>,
    body: gtk::Box,
    button: gtk::Button,
    failed: std::cell::Cell<bool>,
}

fn mapped(f: &ImportFile, sonarr: bool) -> bool {
    if sonarr { f.series_id.is_some() && !f.episode_ids.is_empty() } else { f.movie_id.is_some() }
}

impl State {
    fn render(self: &Rc<Self>) {
        while let Some(c) = self.body.first_child() {
            self.body.remove(&c);
            crate::ui::release::removed(&c);
        }
        let Some(list) = self.files.borrow().clone() else {
            self.body.append(&w::loading());
            self.button.set_visible(false);
            return;
        };
        if list.is_empty() {
            self.body.append(&w::empty("folder-symbolic", t("No files to import"), Some(t("Nothing importable was found for this download. It may still be moving, or the files were already imported."))));
            self.button.set_visible(false);
            return;
        }
        let head = w::text(&self.title, &["heading"]);
        head.set_margin_start(18);
        head.set_margin_end(18);
        head.set_margin_top(8);
        self.body.append(&head);
        let g = Group::new(None);
        let sel = self.selected.borrow().clone();
        for fl in &list {
            let r = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            r.set_margin_top(8);
            r.set_margin_bottom(8);
            r.set_margin_start(8);
            r.set_margin_end(14);
            let check = gtk::CheckButton::builder().active(sel.contains(&fl.path)).valign(gtk::Align::Start).build();
            let (me, path) = (self.clone(), fl.path.clone());
            check.connect_toggled(move |c| {
                if c.is_active() {
                    me.selected.borrow_mut().insert(path.clone());
                } else {
                    me.selected.borrow_mut().remove(&path);
                }
                me.update_button();
            });
            r.append(&check);
            let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
            col.set_hexpand(true);
            col.append(&gtk::Label::builder().label(&fl.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build());
            let meta = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            if let Some(q) = &fl.quality {
                meta.append(&w::chip(q, ""));
            }
            meta.append(&gtk::Label::builder().label(fmt::bytes(fl.size)).css_classes(["caption", "dim-label", "mono"]).build());
            col.append(&meta);
            let target = if self.sonarr { [fl.series_title.clone(), fl.episode_label.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ") } else { fl.movie_title.clone().unwrap_or_default() };
            let ok = mapped(fl, self.sonarr) && !target.is_empty();
            let tl = w::text(if ok { &target } else { t("Not matched. Tap to choose") }, &["caption"]);
            tl.add_css_class(if ok { "accent-text" } else { "warning-text" });
            col.append(&tl);
            for rej in &fl.rejections {
                col.append(&w::text(rej, &["caption", "error-text"]));
            }
            r.append(&col);
            let row = gtk::ListBoxRow::builder().child(&r).activatable(true).build();
            let (me, file) = (self.clone(), fl.clone());
            on_tap(&col, move || me.map(&file));
            g.add(&row);
        }
        self.body.append(&g.root);
        self.update_button();
    }

    fn chosen(&self) -> Vec<ImportFile> {
        let sel = self.selected.borrow();
        self.files.borrow().clone().unwrap_or_default().into_iter().filter(|f| sel.contains(&f.path)).collect()
    }

    fn update_button(&self) {
        let c = self.chosen();
        self.button.set_visible(true);
        self.button.set_label(&p("Import {n} file", "Import {n} files", c.len() as i64, &[]));
        self.button.set_sensitive(!c.is_empty() && c.iter().all(|f| mapped(f, self.sonarr)));
    }

    fn replace(self: &Rc<Self>, updated: ImportFile) {
        if let Some(list) = self.files.borrow_mut().as_mut() {
            for f in list.iter_mut() {
                if f.path == updated.path {
                    *f = updated.clone();
                }
            }
        }
        self.selected.borrow_mut().insert(updated.path);
        self.render();
    }

    /// Radarr: pick the movie. Sonarr: pick the series, then one or more episodes.
    fn map(self: &Rc<Self>, file: &ImportFile) {
        let me = self.clone();
        let fl = file.clone();
        if self.sonarr && file.series_id.is_some() {
            let s = LibraryEntry { id: file.series_id.unwrap_or(0), title: file.series_title.clone().unwrap_or_default(), year: None };
            episode_picker(&me, fl, s);
            return;
        }
        library_picker(self, move |entry| {
            if me.sonarr {
                episode_picker(&me, fl.clone(), entry);
            } else {
                let title = match entry.year {
                    Some(y) => f("{a0} ({a1})", &[("a0", &entry.title), ("a1", &y)]),
                    None => entry.title.clone(),
                };
                me.replace(ImportFile { movie_id: Some(entry.id), movie_title: Some(title), ..fl.clone() });
            }
        });
    }

    fn run_import(self: &Rc<Self>) {
        let chosen = self.chosen();
        self.button.set_sensitive(false);
        let (api, id, me) = (self.api.clone(), self.download_id.clone(), self.clone());
        rt::spawn_local(async move {
            match rt::run(async move { arr::manual_import(&api, &chosen, &id).await }).await {
                Ok(()) => {
                    me.win.toast(t("Import started"));
                    me.win.pop();
                }
                Err(e) => {
                    me.button.set_sensitive(true);
                    me.win.toast(&crate::ui::util::humanize(&e));
                }
            }
        });
    }
}

fn library_picker(st: &Rc<State>, on_pick: impl Fn(LibraryEntry) + 'static) {
    let b = sheet_box();
    let search = gtk::SearchEntry::builder().placeholder_text(t("Search")).build();
    crate::ui::hint::fits(&search);
    b.append(&search);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let spinner = w::loading();
    b.append(&spinner);
    b.append(&list);
    let d = sheet(&st.win, if st.sonarr { t("Series") } else { t("Movies") }, &b);
    let api = st.api.clone();
    let on_pick = Rc::new(on_pick);
    let b2 = b.clone();
    rt::spawn_local(async move {
        let r = rt::run(async move { arr::library(&api).await }).await;
        b2.remove(&spinner);
        let all = match r {
            Ok(v) => Rc::new(v),
            Err(e) => {
                b2.append(&w::text(&crate::ui::util::humanize(&e), &["error-text"]));
                return;
            }
        };
        let fill = {
            let (list, all, d, on_pick) = (list.clone(), all.clone(), d.clone(), on_pick.clone());
            move |q: &str| {
                while let Some(c) = list.first_child() {
                    list.remove(&c);
                    crate::ui::release::removed(&c);
                }
                let q = q.trim().to_lowercase();
                for e in all.iter().filter(|e| q.is_empty() || e.title.to_lowercase().contains(&q)).take(200) {
                    let label = match e.year {
                        Some(y) => f("{a0} ({a1})", &[("a0", &e.title), ("a1", &y)]),
                        None => e.title.clone(),
                    };
                    let (d, on_pick, e) = (d.clone(), on_pick.clone(), e.clone());
                    list.append(&w::button_row(&label, None, None, move || {
                        d.close();
                        on_pick(e.clone());
                    }));
                }
            }
        };
        fill("");
        search.connect_search_changed(move |s| fill(&s.text()));
    });
}

fn episode_picker(st: &Rc<State>, file: ImportFile, series: LibraryEntry) {
    let b = sheet_box();
    b.append(&w::text(&series.title, &["heading"]));
    let change = gtk::Button::builder().label(t("Change series")).css_classes(["flat"]).halign(gtk::Align::Start).build();
    b.append(&change);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let spinner = w::loading();
    b.append(&spinner);
    b.append(&list);
    let use_btn = w::cta(t("Use these episodes"), None, |_| {});
    use_btn.set_sensitive(!file.episode_ids.is_empty());
    b.append(&use_btn);
    let d = sheet(&st.win, t("Manual import"), &b);
    let chosen: Rc<RefCell<HashSet<i64>>> = Rc::new(RefCell::new(file.episode_ids.iter().copied().collect()));
    let eps: Rc<RefCell<Vec<EpisodeEntry>>> = Rc::default();
    {
        let (d, st, file) = (d.clone(), st.clone(), file.clone());
        change.connect_clicked(move |_| {
            d.close();
            let (st2, f2) = (st.clone(), file.clone());
            library_picker(&st, move |entry| episode_picker(&st2, f2.clone(), entry));
        });
    }
    {
        let (d, st, chosen, eps, series) = (d.clone(), st.clone(), chosen.clone(), eps.clone(), series.clone());
        use_btn.connect_clicked(move |_| {
            let picked: Vec<EpisodeEntry> = eps.borrow().iter().filter(|e| chosen.borrow().contains(&e.id)).cloned().collect();
            let label = if picked.len() == 1 {
                [fmt::episode(Some(picked[0].season), Some(picked[0].number)), picked[0].title.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ")
            } else {
                picked.iter().filter_map(|e| fmt::episode(Some(e.season), Some(e.number))).collect::<Vec<_>>().join(", ")
            };
            d.close();
            st.replace(ImportFile {
                series_id: Some(series.id),
                series_title: Some(series.title.clone()),
                season_number: picked.first().map(|e| e.season),
                episode_ids: picked.iter().map(|e| e.id).collect(),
                episode_label: Some(label),
                ..file.clone()
            });
        });
    }
    let api = st.api.clone();
    let sid = series.id;
    rt::spawn_local(async move {
        let r = rt::run(async move { arr::episodes(&api, sid).await }).await;
        b.remove(&spinner);
        match r {
            Ok(v) => {
                for e in &v {
                    let label = [fmt::episode(Some(e.season), Some(e.number)), e.title.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                    let row = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(&label)).activatable(true).build();
                    let check = gtk::CheckButton::builder().active(chosen.borrow().contains(&e.id)).build();
                    row.add_prefix(&check);
                    row.set_activatable_widget(Some(&check));
                    let (chosen, id, ub) = (chosen.clone(), e.id, use_btn.clone());
                    check.connect_toggled(move |c| {
                        if c.is_active() {
                            chosen.borrow_mut().insert(id);
                        } else {
                            chosen.borrow_mut().remove(&id);
                        }
                        ub.set_sensitive(!chosen.borrow().is_empty());
                    });
                    list.append(&row);
                }
                eps.replace(v);
            }
            Err(e) => b.append(&w::text(&crate::ui::util::humanize(&e), &["error-text"])),
        }
    });
}

pub(super) fn open(win: &Window, server_id: &str, download_id: &str, title: &str) {
    let Some(server) = servers::by_id(server_id) else {
        let (p, _) = w::page(t("Manual import"), &w::empty("dialog-error-symbolic", t("This server no longer exists."), None));
        win.push(&p);
        return;
    };
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_margin_bottom(24);
    col.append(&w::scroll(&body));
    let button = gtk::Button::builder().css_classes(["cta"]).margin_start(12).margin_end(12).margin_bottom(12).margin_top(6).visible(false).build();
    col.append(&button);
    let (page, _) = w::page(t("Manual import"), &col);
    let st = Rc::new(State {
        win: win.clone(),
        api: Api::new(&server),
        sonarr: server.kind == ServiceType::Sonarr,
        download_id: download_id.to_string(),
        title: title.to_string(),
        files: RefCell::new(None),
        selected: RefCell::default(),
        body,
        button: button.clone(),
        failed: Default::default(),
    });
    let s2 = st.clone();
    button.connect_clicked(move |_| {
        if s2.chosen().iter().any(|f| !f.rejections.is_empty()) {
            let s3 = s2.clone();
            w::confirm(&s2.win, t("Import files with problems?"), Some(t("Some selected files were rejected (shown in red). They'll be imported anyway, which may replace better files.")), t("Import anyway"), true, move || s3.run_import());
        } else {
            s2.run_import();
        }
    });
    st.render();
    win.push(&page);
    load(&st);
    // (The saved login couldn't be read before, and now it can.)
    let weak = Rc::downgrade(&st);
    servers::watch(&page, move || {
        if let Some(st) = weak.upgrade().filter(|s| s.failed.get()) {
            st.render();
            load(&st);
        }
    });
}

fn load(st: &Rc<State>) {
    st.failed.set(false);
    let (api, id, s2) = (st.api.clone(), st.download_id.clone(), st.clone());
    rt::spawn_local(async move {
        match rt::run(async move { arr::import_files(&api, &id).await }).await {
            Ok(list) => {
                // Pre-select files that are matched and have nothing against them.
                *s2.selected.borrow_mut() = list.iter().filter(|f| f.rejections.is_empty() && mapped(f, s2.sonarr)).map(|f| f.path.clone()).collect();
                s2.files.replace(Some(list));
                s2.render();
            }
            Err(e) => {
                s2.failed.set(true);
                while let Some(c) = s2.body.first_child() {
                    s2.body.remove(&c);
                    crate::ui::release::removed(&c);
                }
                s2.body.append(&w::empty("dialog-error-symbolic", &crate::ui::util::humanize(&e), None));
            }
        }
    });
}
