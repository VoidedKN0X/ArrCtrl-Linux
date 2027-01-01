// SPDX-License-Identifier: GPL-3.0-only
//! Add or edit a server (ServerEditScreen.kt): address, API key or qBittorrent login, connection
//! test, self-signed certificate review, save (anyway) and remove.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::api::test::{self, TestResult};
use crate::api::tls;
use crate::data::servers::{self, AuthKind, Server, ServiceType, urls};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

/// Pre-filled values for a new server (from a restored backup): never a key or password.
#[derive(Default, Clone)]
pub struct Prefill {
    pub name: String,
    pub url: String,
    pub username: String,
}

pub fn open_new(win: &Window, kind: ServiceType, prefill: Prefill) {
    let mut s = Server::new(kind);
    s.name = prefill.name;
    s.url = prefill.url;
    s.username = prefill.username;
    form(win, s, false);
}

pub fn open_edit(win: &Window, id: &str) {
    match servers::by_id(id) {
        Some(s) => form(win, s, true),
        None => {
            let (p, _) = widgets::page(t("Add a server"), &widgets::empty("dialog-error-symbolic", t("This server no longer exists."), None));
            win.push(&p);
        }
    }
}

/// "https://host:port" of an address, for tying a trusted certificate to exactly one server.
fn origin_key(u: &str) -> String {
    url::Url::parse(u).ok().map(|u| format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or("").to_lowercase(), u.port_or_known_default().unwrap_or(0))).unwrap_or_default()
}

struct State {
    cert: String,
    cert_for: String,
    uses_key: bool,
    result: Option<TestResult>,
    testing: bool,
}

fn form(win: &Window, existing: Server, editing: bool) {
    let kind = existing.kind;
    let label = kind.label();
    let body = widgets::column();
    let st = Rc::new(RefCell::new(State {
        cert: existing.cert_sha256.clone(),
        cert_for: if editing { origin_key(&existing.url) } else { String::new() },
        uses_key: kind.auth() == AuthKind::ApiKey || (editing && !existing.api_key.trim().is_empty()),
        result: None,
        testing: false,
    }));

    let role = widgets::text(kind.role(), &["dim-label"]);
    role.set_margin_start(22);
    role.set_margin_end(22);
    role.set_margin_top(4);
    body.append(&role);

    let fields = Group::new(None);
    let name = widgets::entry_row(t("Name"), &existing.name);
    let address = widgets::entry_row(t("Address"), &existing.url);
    address.set_input_purpose(gtk::InputPurpose::Url);
    fields.add(&name);
    fields.add(&address);
    fields.set_footer(Some(&format!("{} · {}", t("IP address, local name or domain, with a path if it runs behind a reverse proxy"), f("http://192.168.0.10:{a0}", &[("a0", &kind.default_port())]))));
    let http_warn = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["group-footer"]).visible(false).build();
    fields.root.append(&http_warn);
    body.append(&fields.root);

    // qBittorrent: username and password, or an API key (5.2+).
    let seg = gtk::Box::builder().css_classes(["linked"]).homogeneous(true).margin_start(12).margin_end(12).margin_top(12).build();
    let login_b = gtk::ToggleButton::with_label(t("Username and password"));
    let key_b = gtk::ToggleButton::with_label(t("API key"));
    key_b.set_group(Some(&login_b));
    seg.append(&login_b);
    seg.append(&key_b);
    seg.set_visible(kind.auth() == AuthKind::Qbittorrent);
    for b in [&login_b, &key_b] {
        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
            l.set_wrap(true);
            l.set_wrap_mode(gtk::pango::WrapMode::Word);
            l.set_justify(gtk::Justification::Center);
        }
    }
    widgets::stack_when_tight(&seg, 24);
    body.append(&seg);

    let secrets = Group::new(None);
    let api_key = adw::PasswordEntryRow::builder().title(t("API key")).text(&existing.api_key).build();
    crate::ui::hint::fits(&api_key);
    let username = widgets::entry_row(t("Username"), &existing.username);
    let password = adw::PasswordEntryRow::builder().title(t("Password")).text(&existing.password).build();
    crate::ui::hint::fits(&password);
    secrets.add(&api_key);
    secrets.add(&username);
    secrets.add(&password);
    body.append(&secrets.root);

    let cert_group = Group::new(Some(t("Certificate")));
    body.append(&cert_group.root);

    // The test result.
    let result_card = gtk::Box::new(gtk::Orientation::Vertical, 8);
    result_card.add_css_class("ctrl-card");
    result_card.set_margin_start(12);
    result_card.set_margin_end(12);
    result_card.set_margin_top(12);
    result_card.set_visible(false);
    let result_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let result_icon = gtk::Image::new();
    let result_spin = adw::Spinner::new();
    let result_text = widgets::text("", &[]);
    result_text.set_hexpand(true);
    result_row.append(&result_spin);
    result_row.append(&result_icon);
    result_row.append(&result_text);
    result_card.append(&result_row);
    let review = gtk::Button::builder().label(t("Review certificate")).halign(gtk::Align::Start).css_classes(["flat"]).visible(false).build();
    result_card.append(&review);
    let cert_err = widgets::text(t("Couldn't read the server's certificate."), &["error-text", "caption"]);
    cert_err.set_visible(false);
    result_card.append(&cert_err);
    body.append(&result_card);

    let buttons = gtk::Box::builder().spacing(12).homogeneous(true).margin_start(12).margin_end(12).margin_top(16).build();
    let test_b = gtk::Button::with_label(t("Test"));
    let save_b = gtk::Button::builder().label(t("Save")).css_classes(["suggested-action"]).build();
    buttons.append(&test_b);
    buttons.append(&save_b);
    body.append(&buttons);

    let title = if editing { existing.display_name() } else { f("Add {a0}", &[("a0", &label)]) };
    let (page, header) = widgets::page(&title, &widgets::scroll(&body));
    win.push(&page);

    // ---- behaviour

    let refresh: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let do_refresh = {
        let refresh = refresh.clone();
        move || {
            let f = refresh.borrow().clone();
            if let Some(f) = f {
                f();
            }
        }
    };
    {
        let (st, address, http_warn, api_key, username, password, cert_group, secrets) =
            (st.clone(), address.clone(), http_warn.clone(), api_key.clone(), username.clone(), password.clone(), cert_group.clone(), secrets.clone());
        let (result_card, result_spin, result_icon, result_text, review) = (result_card.clone(), result_spin.clone(), result_icon.clone(), result_text.clone(), review.clone());
        let (test_b, save_b, again) = (test_b.clone(), save_b.clone(), do_refresh.clone());
        let f: Rc<dyn Fn()> = Rc::new(move || {
            let s = st.borrow();
            let norm = urls::normalise(&address.text());
            if let Some(n) = norm.as_ref().filter(|n| n.starts_with("http://")) {
                // Plain HTTP to an address that isn't on your own network or tailnet: a stronger, red warning.
                let public = !urls::is_local_host(&urls::host(n));
                http_warn.set_label(if public {
                    t("Not encrypted (HTTP), and this isn't an address on your home network or tailnet: your API key or password would cross the internet where anyone on the way can read it. Use https for this server.")
                } else {
                    t("Not encrypted (HTTP). Fine on your home network, but use https if you connect over the internet.")
                });
                if public { http_warn.add_css_class("error-text") } else { http_warn.remove_css_class("error-text") }
                http_warn.set_visible(true);
            } else {
                http_warn.set_visible(false);
            }
            api_key.set_visible(s.uses_key);
            username.set_visible(!s.uses_key);
            password.set_visible(!s.uses_key);
            secrets.set_footer(Some(if s.uses_key { kind.key_help() } else { t("Your qBittorrent Web UI login") }));
            // The trusted certificate, only for exactly the address it was trusted for.
            cert_group.clear();
            let show_cert = !s.cert.is_empty() && norm.as_ref().is_some_and(|n| n.to_lowercase().starts_with("https://") && origin_key(n) == s.cert_for);
            cert_group.set_visible(show_cert);
            if show_cert {
                let fp: String = tls::pretty(&s.cert).chars().take(47).collect();
                let r = widgets::row(t("Trusted self-signed certificate"), Some(&format!("{fp}…")), Some("security-high-symbolic"));
                let forget = gtk::Button::builder().label(t("Forget")).css_classes(["flat"]).valign(gtk::Align::Center).build();
                let (st2, again) = (st.clone(), again.clone());
                forget.connect_clicked(move |_| {
                    st2.borrow_mut().cert.clear();
                    st2.borrow_mut().result = None;
                    let a = again.clone();
                    gtk::glib::idle_add_local_once(move || a());
                });
                r.add_suffix(&forget);
                cert_group.add(&r);
            }
            result_card.set_visible(s.testing || s.result.is_some());
            result_spin.set_visible(s.testing);
            match &s.result {
                Some(r) => {
                    result_icon.set_visible(true);
                    result_icon.set_icon_name(Some(if r.is_ok() { "object-select-symbolic" } else { "dialog-error-symbolic" }));
                    result_text.set_label(&test::result_text(r, kind));
                    if r.is_ok() { result_text.remove_css_class("error-text") } else { result_text.add_css_class("error-text") }
                    review.set_visible(matches!(r, TestResult::Untrusted { .. }));
                }
                None => {
                    result_icon.set_visible(false);
                    result_text.set_label(t("Checking…"));
                    result_text.remove_css_class("error-text");
                    review.set_visible(false);
                }
            }
            test_b.set_sensitive(!s.testing);
            save_b.set_sensitive(!s.testing);
        });
        refresh.replace(Some(f));
    }

    login_b.set_active(!st.borrow().uses_key);
    key_b.set_active(st.borrow().uses_key);
    {
        let (st, r) = (st.clone(), do_refresh.clone());
        key_b.connect_toggled(move |b| {
            st.borrow_mut().uses_key = b.is_active();
            st.borrow_mut().result = None;
            r();
        });
    }
    let editables: [gtk::Editable; 4] = [address.clone().upcast(), api_key.clone().upcast(), username.clone().upcast(), password.clone().upcast()];
    for e in editables {
        let (st, r) = (st.clone(), do_refresh.clone());
        e.connect_changed(move |_| {
            if st.borrow().result.is_some() {
                st.borrow_mut().result = None;
            }
            r();
        });
    }
    do_refresh();

    // The saved password still can't be read, and none was typed: nothing is asked or saved without it.
    let waiting = Rc::new(std::cell::Cell::new(false));
    // The server as typed, or None (with the reason shown) when something required is missing.
    let draft: Rc<dyn Fn(bool) -> Option<Server>> = {
        let (st, name, address, api_key, username, password, win) = (st.clone(), name.clone(), address.clone(), api_key.clone(), username.clone(), password.clone(), win.clone());
        let id = existing.id.clone();
        // The page was opened while the keyring didn't answer: its empty password isn't the saved one.
        let (unread, waiting) = (editing && servers::unread(&id), waiting.clone());
        Rc::new(move |show_errors: bool| {
            waiting.set(false);
            let s = st.borrow();
            let Some(u) = urls::normalise(&address.text()) else {
                if show_errors {
                    address.add_css_class("error");
                    win.toast(t("That isn't a valid web address"));
                }
                return None;
            };
            address.remove_css_class("error");
            let key = api_key.text().trim().to_string();
            let user = username.text().trim().to_string();
            if (s.uses_key && key.is_empty()) || (!s.uses_key && user.is_empty()) {
                if show_errors {
                    win.toast(t("Required"));
                    if s.uses_key { api_key.add_css_class("error") } else { username.add_css_class("error") }
                }
                return None;
            }
            api_key.remove_css_class("error");
            username.remove_css_class("error");
            let n = name.text().trim().to_string();
            Some(Server {
                id: id.clone(),
                kind,
                name: if n.is_empty() { label.to_string() } else { n },
                url: u.clone(),
                api_key: if s.uses_key { key } else { String::new() },
                username: if s.uses_key { String::new() } else { user },
                password: match password.text().to_string() {
                    _ if s.uses_key => String::new(),
                    p if p.is_empty() && unread => match servers::login_of(&id) {
                        servers::Login::Is(o) => o.password,
                        l => {
                            waiting.set(matches!(l, servers::Login::Unread | servers::Login::Locked));
                            p
                        }
                    },
                    p => p,
                },
                cert_sha256: if u.to_lowercase().starts_with("https://") && origin_key(&u) == s.cert_for { s.cert.clone() } else { String::new() },
            })
        })
    };

    type Then = Option<Box<dyn FnOnce(TestResult)>>;
    let run_test: Rc<dyn Fn(Then)> = {
        let (st, r, draft, cert_err, waiting) = (st.clone(), do_refresh.clone(), draft.clone(), cert_err.clone(), waiting.clone());
        Rc::new(move |then: Then| {
            let Some(d) = draft(true) else { return };
            if waiting.get() {
                st.borrow_mut().result = Some(TestResult::NotAsked(crate::api::NoKey.to_string()));
                return r();
            }
            cert_err.set_visible(false);
            st.borrow_mut().testing = true;
            st.borrow_mut().result = None;
            r();
            let (st, r) = (st.clone(), r.clone());
            rt::spawn_local(async move {
                let res = rt::run(test::run(d, true)).await;
                st.borrow_mut().testing = false;
                st.borrow_mut().result = Some(res.clone());
                r();
                if let Some(f) = then {
                    f(res);
                }
            });
        })
    };

    let save: Rc<dyn Fn()> = {
        let (draft, win) = (draft.clone(), win.clone());
        Rc::new(move || {
            let Some(d) = draft(true) else { return };
            if waiting.get() {
                return win.toast(&crate::api::NoKey.to_string());
            }
            match servers::save(d.clone()) {
                Ok(()) => {
                    crate::notify::withdraw_refused(&d.id);
                    crate::ui::status::check(&d);
                    win.pop();
                }
                Err(e) => win.toast(&crate::ui::util::humanize(&e)),
            }
        })
    };

    {
        let run_test = run_test.clone();
        test_b.connect_clicked(move |_| run_test(None));
    }
    {
        let (st, run_test, save, win) = (st.clone(), run_test.clone(), save.clone(), win.clone());
        save_b.connect_clicked(move |_| {
            if st.borrow().result.as_ref().is_some_and(|r| r.is_ok()) {
                save();
                return;
            }
            let (save, win) = (save.clone(), win.clone());
            run_test(Some(Box::new(move |r| {
                if r.is_ok() {
                    save();
                } else {
                    widgets::confirm(&win, t("Save without a working connection?"), Some(t("The test didn't succeed. You can save the server anyway and fix it later.")), t("Save anyway"), false, move || save());
                }
            })));
        });
    }
    {
        let (st, address, win, run_test, cert_err) = (st.clone(), address.clone(), win.clone(), run_test.clone(), cert_err.clone());
        review.connect_clicked(move |_| {
            let Some(u) = urls::normalise(&address.text()) else { return };
            let changed = matches!(st.borrow().result, Some(TestResult::Untrusted { changed: true }));
            let (st, win, run_test, cert_err) = (st.clone(), win.clone(), run_test.clone(), cert_err.clone());
            let host = urls::host(&u);
            let u2 = u.clone();
            rt::spawn_local(async move {
                let fp = rt::run(async move { tokio::task::spawn_blocking(move || tls::fetch_leaf(&u2)).await.map_err(anyhow::Error::from).and_then(|r| r) }).await;
                match fp {
                    Ok(fp) => {
                        let title = if changed { t("Certificate changed") } else { t("Trust this certificate?") };
                        let body = if changed {
                            f("{a0} now shows a different certificate than the one you trusted. If you didn't renew it yourself, someone may be intercepting the connection. Only trust it if the fingerprint matches your server's.", &[("a0", &host)])
                        } else {
                            f("{a0} uses a certificate your phone doesn't recognise. Check that this SHA-256 fingerprint matches your server's certificate. ArrCtrl will only accept this exact certificate from this server.", &[("a0", &host)])
                        };
                        let d = adw::AlertDialog::new(Some(title), Some(&body));
                        let fpl = gtk::Label::builder().label(tls::pretty(&fp)).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["mono"]).build();
                        d.set_extra_child(Some(&fpl));
                        d.add_responses(&[("cancel", t("Cancel")), ("ok", t("Trust"))]);
                        d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
                        d.set_response_appearance("ok", if changed { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
                        d.set_close_response("cancel");
                        let origin = origin_key(&u);
                        d.connect_response(None, move |_, r| {
                            if r == "ok" {
                                st.borrow_mut().cert = fp.clone();
                                st.borrow_mut().cert_for = origin.clone();
                                run_test(None);
                            }
                        });
                        d.present(Some(win.widget()));
                    }
                    Err(_) => cert_err.set_visible(true),
                }
            });
        });
    }
    if editing {
        let (win, existing) = (win.clone(), existing.clone());
        header.pack_end(&widgets::icon_button("user-trash-symbolic", t("Remove server"), move |_| {
            let (win2, id) = (win.clone(), existing.id.clone());
            widgets::confirm(&win, &f("Remove {a0}?", &[("a0", &existing.display_name())]), Some(t("Its address and key are deleted from this phone. Nothing changes on the server.")), t("Remove"), true, move || {
                match servers::remove(&id) {
                    Ok(()) => {
                        crate::notify::withdraw_refused(&id);
                        // Posters and fanart from that server shouldn't stay on the phone.
                        crate::ui::images::clear_cache();
                        win2.pop();
                    }
                    Err(e) => win2.toast(&crate::ui::util::humanize(&e)),
                }
            });
        }));
    }
}
