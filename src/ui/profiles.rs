// SPDX-License-Identifier: GPL-3.0-only
//! Quality profiles and custom formats of Radarr, Sonarr and Lidarr (ProfilesScreen.kt): which
//! qualities a profile allows and where it stops upgrading, its custom format scores, and the custom
//! formats themselves with their conditions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use serde_json::{Value, json};

use crate::api::profiles::{self as pr, ProfileProblem, ServerRefused};
use crate::api::{Api, J};
use crate::data::servers::{self, Server};
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::widgets::{self as w, Group, Loader};
use crate::ui::window::Window;

type Draft = Rc<RefCell<Value>>;
type Hook = Rc<dyn Fn()>;

/// What a failed save says: the server's own reasons when it gave them.
fn save_failure(e: &anyhow::Error) -> String {
    match e.downcast_ref::<ServerRefused>() {
        Some(r) => f("The server didn't accept this:\n{a0}", &[("a0", &r.0.join("\n"))]),
        None => crate::ui::util::humanize(e),
    }
}

fn hint(text: &str) -> gtk::Label {
    let l = w::text(text, &["dim-label", "caption"]);
    l.set_margin_start(22);
    l.set_margin_end(22);
    l.set_margin_top(4);
    l
}

fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
        crate::ui::release::removed(&c);
    }
}

/// Whether every field in `body` holds something that can be saved.
fn right(body: &impl IsA<gtk::Widget>) -> bool {
    let mut c = body.first_child();
    while let Some(w) = c {
        if (w.is::<adw::EntryRow>() && w.has_css_class("error")) || !right(&w) {
            return false;
        }
        c = w.next_sibling();
    }
    true
}

/// A whole-number entry that keeps what's typed and reports every valid number, or None for a text that is none.
fn int_entry(title: &str, value: i64, on: impl Fn(Option<i64>) + 'static) -> adw::EntryRow {
    let e = w::entry_row(title, &value.to_string());
    e.set_input_purpose(gtk::InputPurpose::Number);
    e.connect_changed(move |e| match e.text().trim().parse::<i64>() {
        Ok(n) => {
            e.remove_css_class("error");
            on(Some(n))
        }
        Err(_) => {
            e.add_css_class("error");
            on(None)
        }
    });
    e
}

/// An editor page with a Save button that is only on while `can_save` holds.
fn editor(title: &str, body: &gtk::Box) -> (adw::NavigationPage, gtk::Button) {
    let (page, header) = w::page(title, &w::scroll(body));
    let save = gtk::Button::builder().label(t("Save")).css_classes(["suggested-action"]).sensitive(false).build();
    header.pack_end(&save);
    (page, save)
}

fn run_save(win: &Window, save: &gtk::Button, fut: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static, done: &'static str, after: Hook) {
    save.set_sensitive(false);
    let (win, save) = (win.clone(), save.clone());
    rt::spawn_local(async move {
        match rt::run(fut).await {
            Ok(()) => {
                win.toast(t(done));
                win.pop();
                after();
            }
            Err(e) => {
                save.set_sensitive(true);
                win.toast(&save_failure(&e));
            }
        }
    });
}

// ---------------------------------------------------------------- quality profiles

fn open_profile(win: &Window, server: &Server, original: Value, reload: Hook) {
    let draft: Draft = Rc::new(RefCell::new(original.clone()));
    let body = w::column();
    let (page, save) = editor(&original.s("name").unwrap_or_default(), &body);
    let problem_hint = hint("");
    problem_hint.add_css_class("error-text");
    let radios: Rc<RefCell<Vec<(usize, gtk::CheckButton)>>> = Rc::new(RefCell::new(vec![]));
    let check: Hook = {
        let (draft, save, problem_hint, original, radios, body) = (draft.clone(), save.clone(), problem_hint.clone(), original.clone(), radios.clone(), body.downgrade());
        Rc::new(move || {
            let d = draft.borrow();
            let problem = pr::problem(&d);
            save.set_sensitive(problem.is_none() && *d != original && body.upgrade().is_some_and(|b| right(&b)));
            let text = match problem {
                Some(ProfileProblem::NothingAllowed) => t("Allow at least one quality."),
                Some(ProfileProblem::CutoffNotAllowed) => t("The quality to upgrade until is switched off. Mark another one with the circle."),
                _ => "",
            };
            problem_hint.set_label(text);
            problem_hint.set_visible(!text.is_empty());
            let rows = pr::quality_rows(&d);
            for (i, r) in radios.borrow().iter() {
                r.set_sensitive(rows.iter().any(|x| x.index == *i && x.allowed));
            }
        })
    };
    let g = Group::new(None);
    let (d2, c2) = (draft.clone(), check.clone());
    let name = w::entry_row(t("Name"), &original.s("name").unwrap_or_default());
    name.connect_changed(move |e| {
        pr::set(&mut d2.borrow_mut(), "name", json!(e.text().to_string()));
        if e.text().trim().is_empty() { e.add_css_class("error") } else { e.remove_css_class("error") }
        c2();
    });
    g.add(&name);
    let (d2, c2) = (draft.clone(), check.clone());
    g.add(&w::switch_row(t("Upgrades allowed"), Some(t("Replace a file with a better one until the chosen quality is reached")), None, original.b("upgradeAllowed") == Some(true), move |on| {
        pr::set(&mut d2.borrow_mut(), "upgradeAllowed", json!(on));
        c2();
    }));
    body.append(&g.root);
    // Best quality first, as on the server's own page (it keeps them lowest first).
    let q = Group::new(Some(t("Qualities")));
    body.append(&q.root);
    body.append(&hint(t("The switch allows a quality. The circle marks the quality to upgrade until. Best quality first.")));
    body.append(&problem_hint);
    let mut first: Option<gtk::CheckButton> = None;
    for row in pr::quality_rows(&original).into_iter().rev() {
        let r = w::row(&row.name, (!row.members.is_empty()).then(|| row.members.join(", ")).as_deref(), None);
        let radio = gtk::CheckButton::builder().valign(gtk::Align::Center).active(Some(row.cutoff_id) == original.i("cutoff")).sensitive(row.allowed).build();
        if let Some(f) = &first { radio.set_group(Some(f)) } else { first = Some(radio.clone()) }
        let (d2, c2, cid) = (draft.clone(), check.clone(), row.cutoff_id);
        radio.connect_toggled(move |b| {
            if b.is_active() {
                pr::set(&mut d2.borrow_mut(), "cutoff", json!(cid));
                c2();
            }
        });
        radios.borrow_mut().push((row.index, radio.clone()));
        let sw = gtk::Switch::builder().active(row.allowed).valign(gtk::Align::Center).build();
        let (d2, c2, idx) = (draft.clone(), check.clone(), row.index);
        sw.connect_active_notify(move |s| {
            pr::set_allowed(&mut d2.borrow_mut(), idx, s.is_active());
            c2();
        });
        r.add_suffix(&radio);
        r.add_suffix(&sw);
        r.set_activatable_widget(Some(&sw));
        q.add(&r);
    }
    let s = Group::new(Some(t("Custom format scores")));
    body.append(&s.root);
    body.append(&hint(t("A release's score is the sum of the scores of the custom formats it matches.")));
    for (key, label) in [("minFormatScore", t("Minimum score")), ("cutoffFormatScore", t("Upgrade until score")), ("minUpgradeFormatScore", t("Minimum score increase for an upgrade"))] {
        // Radarr and Sonarr only for the last one; Lidarr's profiles don't have it.
        if key == "minUpgradeFormatScore" && original.get(key).is_none() {
            continue;
        }
        let (d2, c2) = (draft.clone(), check.clone());
        let def = if key == "minUpgradeFormatScore" { 1 } else { 0 };
        s.add(&int_entry(label, original.i(key).unwrap_or(def), move |n| {
            if let Some(n) = n {
                pr::set(&mut d2.borrow_mut(), key, json!(n));
            }
            c2();
        }));
    }
    let scores = pr::format_scores(&original);
    if scores.is_empty() {
        body.append(&hint(t("This server has no custom formats yet.")));
    } else {
        let fs = Group::new(None);
        for sc in scores {
            let (d2, c2, id) = (draft.clone(), check.clone(), sc.format_id);
            fs.add(&int_entry(&format!("{} · {}", sc.name, t("Score")), sc.score, move |n| {
                if let Some(n) = n {
                    pr::set_format_score(&mut d2.borrow_mut(), id, n);
                }
                c2();
            }));
        }
        body.append(&fs.root);
    }
    check();
    let (win2, server2, d2) = (win.clone(), server.clone(), draft.clone());
    save.connect_clicked(move |b| {
        let api = Api::new(&server2);
        let v = d2.borrow().clone();
        run_save(&win2, b, async move { pr::save_quality_profile(&api, &v).await.map(|_| ()) }, "Saved on the server", reload.clone());
    });
    win.push(&page);
}

fn quality_tab(win: &Window, server: &Server, refresh: &RefCell<Option<Hook>>) -> gtk::Widget {
    let a = Api::new(server);
    let holder: Rc<RefCell<Option<Hook>>> = Rc::new(RefCell::new(None));
    let (win2, server2, h2) = (win.clone(), server.clone(), holder.clone());
    let loader = Loader::new(
        move || {
            let a = a.clone();
            async move { pr::quality_profiles(&a).await }
        },
        move |list: Vec<Value>| {
            let col = w::column();
            let g = Group::new(None);
            for pf in list {
                let rows = pr::quality_rows(&pf);
                let allowed = rows.iter().filter(|r| r.allowed).count() as i64;
                let cutoff = rows.iter().find(|r| Some(r.cutoff_id) == pf.i("cutoff")).map(|r| r.name.clone());
                let up = match cutoff {
                    Some(c) if pf.b("upgradeAllowed") == Some(true) => f("upgrades until {a0}", &[("a0", &c)]),
                    _ => t("no upgrades").into(),
                };
                let sub = format!("{} · {up}", p("{n} quality allowed", "{n} qualities allowed", allowed, &[]));
                let (win, server, h) = (win2.clone(), server2.clone(), h2.clone());
                g.add(&w::nav_row(&pf.s("name").unwrap_or_default(), Some(&sub), None, move || {
                    let h = h.clone();
                    open_profile(&win, &server, pf.clone(), Rc::new(move || if let Some(f) = h.borrow().clone() { f() }));
                }));
            }
            col.append(&g.root);
            col.append(&hint(t("Tap a profile to change it. New profiles are made on the server's own web page.")));
            w::scroll(&col).upcast()
        },
    );
    let l = loader.clone();
    holder.replace(Some(Rc::new(move || l.reload())));
    refresh.replace(holder.borrow().clone());
    // The loader holds itself through this: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&loader.stack, { let c = holder.clone(); move || drop(c.take()) });
    loader.stack.clone().upcast()
}

// ---------------------------------------------------------------- custom formats

/// One setting of a condition, by the kind of field the server says it is. Unknown kinds are shown, not edited.
fn spec_field(win: &Window, field: &Value, on: Rc<dyn Fn(Value)>, check: Hook) -> Vec<gtk::Widget> {
    let label = field.s("label").or_else(|| field.s("name")).unwrap_or_default();
    let value = field.get("value").cloned().unwrap_or(Value::Null);
    let text = match &value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    };
    let mut out: Vec<gtk::Widget> = vec![];
    match field.s("type").as_deref() {
        Some("textbox") => {
            let e = w::entry_row(&label, &text);
            e.connect_changed(move |e| on(json!(e.text().to_string())));
            out.push(e.upcast());
        }
        Some("number") => {
            let is_float = field.b("isFloat") == Some(true);
            let title = match field.s("unit") {
                Some(u) => format!("{label} ({u})"),
                None => label,
            };
            let e = w::entry_row(&title, &text);
            e.set_input_purpose(gtk::InputPurpose::Number);
            e.connect_changed(move |e| match pr::number(&e.text(), is_float) {
                Some(v) => {
                    e.remove_css_class("error");
                    on(v)
                }
                None => {
                    e.add_css_class("error");
                    check();
                }
            });
            out.push(e.upcast());
        }
        Some("checkbox") => out.push(w::switch_row(&label, None, None, value.as_bool() == Some(true), move |b| on(json!(b))).upcast()),
        Some("select") => {
            let options: Vec<(String, String, Value)> = field.a("selectOptions").iter().map(|o| (o.get("value").map(|v| v.to_string()).unwrap_or_default(), o.s("name").unwrap_or_default(), o.get("value").cloned().unwrap_or(Value::Null))).collect();
            let cur = value.to_string();
            let current = options.iter().find(|o| o.0 == cur).map(|o| o.1.clone()).unwrap_or_else(|| if text.is_empty() { t("Choose").into() } else { text.clone() });
            let r = w::row(&label, Some(&current), None);
            r.add_suffix(&gtk::Image::from_icon_name("pan-down-symbolic"));
            r.set_activatable(!options.is_empty());
            let w2 = win.clone();
            r.connect_activated(move |row| {
                let (row, on, opts) = (row.clone(), on.clone(), options.clone());
                let list = opts.iter().map(|o| (o.0.clone(), o.1.clone())).collect();
                let cur = opts.iter().find(|o| o.1 == row.subtitle().map(|s| s.to_string()).unwrap_or_default()).map(|o| o.0.clone());
                w::choose(&w2, &row.title(), None, list, cur, move |k: String| {
                    if let Some(o) = opts.iter().find(|o| o.0 == k) {
                        row.set_subtitle(&gtk::glib::markup_escape_text(&o.1));
                        on(o.2.clone());
                    }
                });
            });
            out.push(r.upcast());
        }
        _ => out.push(w::value_row(&label, if text.is_empty() { "–" } else { &text }).upcast()),
    }
    if let Some(h) = field.s("helpText") {
        let l = w::text(&h, &["dim-label", "caption"]);
        l.set_margin_start(14);
        l.set_margin_end(14);
        l.set_margin_top(4);
        l.set_margin_bottom(6);
        out.push(l.upcast());
    }
    out
}

fn conditions(win: &Window, area: &gtk::Box, draft: &Draft, check: &Hook) {
    clear(area);
    let specs = draft.borrow().a("specifications").to_vec();
    area.append(&hint(if specs.is_empty() { t("Add at least one condition.") } else { t("A release matches when every required condition matches and, of the rest, at least one of each kind.") }));
    for (i, spec) in specs.iter().enumerate() {
        let kind = spec.s("implementationName").or_else(|| spec.s("implementation")).unwrap_or_default();
        let g = Group::new(Some(&kind));
        let (d2, c2) = (draft.clone(), check.clone());
        let name = w::entry_row(t("Condition name"), &spec.s("name").unwrap_or_default());
        if spec.s("name").is_none() {
            name.add_css_class("error");
        }
        name.connect_changed(move |e| {
            if let Some(s) = d2.borrow_mut().get_mut("specifications").and_then(|l| l.get_mut(i)) {
                pr::set(s, "name", json!(e.text().to_string()));
            }
            if e.text().trim().is_empty() { e.add_css_class("error") } else { e.remove_css_class("error") }
            c2();
        });
        g.add(&name);
        for field in spec.a("fields") {
            let fname = field.s("name").unwrap_or_default();
            let (d2, c2) = (draft.clone(), check.clone());
            let on: Rc<dyn Fn(Value)> = Rc::new(move |v| {
                if let Some(s) = d2.borrow_mut().get_mut("specifications").and_then(|l| l.get_mut(i)) {
                    pr::set_field(s, &fname, v);
                }
                c2();
            });
            for wdg in spec_field(win, field, on, check.clone()) {
                g.add(&wdg);
            }
        }
        for (key, label) in [("required", t("Required")), ("negate", t("Negate"))] {
            let (d2, c2) = (draft.clone(), check.clone());
            g.add(&w::switch_row(label, None, None, spec.b(key) == Some(true), move |b| {
                if let Some(s) = d2.borrow_mut().get_mut("specifications").and_then(|l| l.get_mut(i)) {
                    pr::set(s, key, json!(b));
                }
                c2();
            }));
        }
        let (w2, a2, d2, c2) = (win.clone(), area.clone(), draft.clone(), check.clone());
        let rm = w::button_row(t("Remove this condition"), None, Some("user-trash-symbolic"), move || {
            pr::remove_spec(&mut d2.borrow_mut(), i);
            conditions(&w2, &a2, &d2, &c2);
            c2();
        });
        rm.add_css_class("error-text");
        g.add(&rm);
        area.append(&g.root);
    }
}

fn open_format(win: &Window, server: &Server, original: Value, schema: Rc<Vec<Value>>, reload: Hook) {
    let id = original.i("id").filter(|i| *i > 0);
    let draft: Draft = Rc::new(RefCell::new(original.clone()));
    let body = w::column();
    let title = if id.is_none() { t("New custom format").to_string() } else { original.s("name").unwrap_or_default() };
    let (page, save) = editor(&title, &body);
    let check: Hook = {
        let (draft, save, original, body) = (draft.clone(), save.clone(), original.clone(), body.downgrade());
        Rc::new(move || {
            let d = draft.borrow();
            let specs = d.a("specifications");
            let ok = d.s("name").is_some_and(|n| !n.trim().is_empty()) && !specs.is_empty() && specs.iter().all(|s| s.s("name").is_some_and(|n| !n.trim().is_empty()));
            save.set_sensitive(ok && *d != original && body.upgrade().is_some_and(|b| right(&b)));
        })
    };
    let g = Group::new(None);
    let (d2, c2) = (draft.clone(), check.clone());
    let name = w::entry_row(t("Name"), &original.s("name").unwrap_or_default());
    name.connect_changed(move |e| {
        pr::set(&mut d2.borrow_mut(), "name", json!(e.text().to_string()));
        if e.text().trim().is_empty() { e.add_css_class("error") } else { e.remove_css_class("error") }
        c2();
    });
    g.add(&name);
    let (d2, c2) = (draft.clone(), check.clone());
    g.add(&w::switch_row(t("Include when renaming"), Some(t("Use this format's name in the {Custom Formats} part of file names")), None, original.b("includeCustomFormatWhenRenaming") == Some(true), move |on| {
        pr::set(&mut d2.borrow_mut(), "includeCustomFormatWhenRenaming", json!(on));
        c2();
    }));
    body.append(&g.root);
    body.append(&{
        let l = w::label(t("Conditions"));
        l.add_css_class("group-title");
        l
    });
    let area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&area);
    conditions(win, &area, &draft, &check);
    let actions = Group::new(None);
    if !schema.is_empty() {
        let (w2, a2, d2, c2, sc) = (win.clone(), area.clone(), draft.clone(), check.clone(), schema.clone());
        actions.add(&w::button_row(t("Add a condition"), None, Some("list-add-symbolic"), move || {
            let opts = sc.iter().enumerate().map(|(i, s)| (i, s.s("implementationName").or_else(|| s.s("implementation")).unwrap_or_default())).collect();
            let (w3, a3, d3, c3, sc) = (w2.clone(), a2.clone(), d2.clone(), c2.clone(), sc.clone());
            w::choose(&w2, t("Add a condition"), None, opts, None, move |i: usize| {
                pr::add_spec(&mut d3.borrow_mut(), &sc[i]);
                conditions(&w3, &a3, &d3, &c3);
                c3();
            });
        }));
    }
    if let Some(id) = id {
        let (w2, server2, reload2, nm) = (win.clone(), server.clone(), reload.clone(), original.s("name").unwrap_or_default());
        let r = w::button_row(t("Delete custom format"), None, Some("user-trash-symbolic"), move || {
            let (w3, server3, reload3) = (w2.clone(), server2.clone(), reload2.clone());
            let body = f("{a0} is deleted from the server for good, and its score disappears from every quality profile. This can't be undone.", &[("a0", &nm)]);
            w::confirm(&w2, t("Delete this custom format?"), Some(&body), t("Delete custom format"), true, move || {
                let api = Api::new(&server3);
                let (w4, reload4) = (w3.clone(), reload3.clone());
                w::spawn(&w3, async move { pr::delete_custom_format(&api, id).await }, move |_| {
                    w4.toast(t("Deleted from the server"));
                    w4.pop();
                    reload4();
                });
            });
        });
        r.add_css_class("error-text");
        actions.add(&r);
    }
    if !actions.is_empty() {
        body.append(&actions.root);
    }
    check();
    let (win2, server2, d2) = (win.clone(), server.clone(), draft.clone());
    save.connect_clicked(move |b| {
        let api = Api::new(&server2);
        let v = d2.borrow().clone();
        run_save(&win2, b, async move { pr::save_custom_format(&api, &v).await.map(|_| ()) }, "Saved on the server", reload.clone());
    });
    win.push(&page);
}

fn formats_tab(win: &Window, server: &Server, refresh: &RefCell<Option<Hook>>) -> gtk::Widget {
    let a = Api::new(server);
    let holder: Rc<RefCell<Option<Hook>>> = Rc::new(RefCell::new(None));
    let schema: Rc<RefCell<Rc<Vec<Value>>>> = Rc::new(RefCell::new(Rc::new(vec![])));
    let (win2, server2, h2, sc2) = (win.clone(), server.clone(), holder.clone(), schema.clone());
    let loader = Loader::new(
        move || {
            let a = a.clone();
            async move {
                let list = pr::custom_formats(&a).await?;
                // The kinds of condition that can be added; without them existing ones can still be edited.
                let schema = pr::custom_format_schema(&a).await.ok();
                Ok((list, schema))
            }
        },
        move |(list, schema): (Vec<Value>, Option<Vec<Value>>)| {
            if let Some(s) = schema {
                sc2.replace(Rc::new(s));
            }
            let col = w::column();
            let reload: Hook = {
                let h = h2.clone();
                Rc::new(move || if let Some(f) = h.borrow().clone() { f() })
            };
            let (win, server, sc, rl) = (win2.clone(), server2.clone(), sc2.clone(), reload.clone());
            let b = w::cta(t("New custom format"), Some("list-add-symbolic"), move |_| open_format(&win, &server, pr::new_format(), sc.borrow().clone(), rl.clone()));
            b.set_margin_start(12);
            b.set_margin_end(12);
            b.set_margin_top(8);
            col.append(&b);
            if list.is_empty() {
                col.append(&hint(t("No custom formats yet.")));
            }
            let g = Group::new(None);
            for fm in list {
                let specs = fm.a("specifications");
                let names = specs.iter().filter_map(|s| s.s("name")).take(4).collect::<Vec<_>>().join(", ");
                let mut sub = p("{n} condition", "{n} conditions", specs.len() as i64, &[]);
                if !names.is_empty() {
                    sub = format!("{sub} · {names}");
                }
                let (win, server, sc, rl) = (win2.clone(), server2.clone(), sc2.clone(), reload.clone());
                g.add(&w::nav_row(&fm.s("name").unwrap_or_default(), Some(&sub), None, move || open_format(&win, &server, fm.clone(), sc.borrow().clone(), rl.clone())));
            }
            if !g.is_empty() {
                col.append(&g.root);
            }
            w::scroll(&col).upcast()
        },
    );
    let l = loader.clone();
    holder.replace(Some(Rc::new(move || l.reload())));
    refresh.replace(holder.borrow().clone());
    // The loader holds itself through this: let go of it when the screen closes (release.rs).
    crate::ui::release::on_close(&loader.stack, { let c = holder.clone(); move || drop(c.take()) });
    loader.stack.clone().upcast()
}

pub fn open(win: &Window) {
    let list: Vec<Server> = servers::all().into_iter().filter(|s| pr::TYPES.contains(&s.kind)).collect();
    if list.is_empty() {
        let e = w::empty("network-offline-symbolic", t("No server for this yet"), Some(t("Quality profiles and custom formats belong to Radarr, Sonarr and Lidarr. Add one under your profile picture.")));
        let (pg, _) = w::page(t("Profiles and custom formats"), &e);
        win.push(&pg);
        return;
    }
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    area.set_vexpand(true);
    let chosen = Rc::new(RefCell::new(list[0].clone()));
    let formats = Rc::new(Cell::new(false));
    let refresh: Rc<RefCell<Option<Hook>>> = Rc::new(RefCell::new(None));
    let show = {
        let (win, area, chosen, formats, refresh) = (win.clone(), area.clone(), chosen.clone(), formats.clone(), refresh.clone());
        Rc::new(move || {
            clear(&area);
            let s = chosen.borrow().clone();
            let wdg = if formats.get() { formats_tab(&win, &s, &refresh) } else { quality_tab(&win, &s, &refresh) };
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
    let (f2, s3) = (formats.clone(), show.clone());
    root.append(&w::chips(vec![(false, t("Quality profiles").to_string()), (true, t("Custom formats").into())], Some(false), move |v| {
        f2.set(v);
        s3();
    }));
    root.append(&area);
    show();
    let (page, header) = w::page(t("Profiles and custom formats"), &root);
    header.pack_end(&w::icon_button("view-refresh-symbolic", t("Retry"), move |_| if let Some(f) = refresh.borrow().clone() { f() }));
    win.push(&page);
}
