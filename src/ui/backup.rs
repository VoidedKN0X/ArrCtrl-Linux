// SPDX-License-Identifier: GPL-3.0-only
//! Encrypted backup of ArrCtrl's own configuration (BackupSection.kt, BackupCrypto.kt, ConfigBackup.kt),
//! in the same file format as ArrCtrl for Android, so a backup opens on either. It holds the look, the
//! layout and sort order of Movies and Series, the calendar view, the disk space warning, and the server
//! list (service, name, address, user name). Never API keys, passwords, trusted certificates, the app
//! lock or notification settings. A restore never adds a server by itself: missing servers are offered
//! one by one through the normal Add server screen.

use std::cell::RefCell;

use adw::prelude::*;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::ui::backup_whole;
use crate::data::{prefs, servers::{self, ServiceType, urls}};
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

const MAGIC: &str = "ARRCTRL-BACKUP1";
const MIN_PASSWORD: usize = 8;
const ITERATIONS: u32 = 310_000;
const MAX_BYTES: u64 = 1 << 20;

#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    theme: Option<String>,
    dynamic_color: Option<bool>,
    movies_grid: Option<bool>,
    movies_sort: Option<String>,
    movies_sort_descending: Option<bool>,
    series_grid: Option<bool>,
    series_sort: Option<String>,
    series_sort_descending: Option<bool>,
    calendar_month: Option<bool>,
    calendar_kind: Option<String>,
    calendar_monitored_only: Option<bool>,
    disk_warn_percent: Option<u32>,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupServer {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    url: String,
    username: String,
    had_key: bool,
    had_password: bool,
    had_certificate: bool,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    format: String,
    version: u32,
    app_version: Option<String>,
    created_at: Option<String>,
    settings: Settings,
    servers: Vec<BackupServer>,
}

thread_local! {
    /// Servers from the restored backup still to offer; forgotten when ArrCtrl closes.
    static OFFERS: RefCell<Vec<BackupServer>> = const { RefCell::new(Vec::new()) };
}

fn key(password: &str, salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut k = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(password.as_bytes(), salt, iterations, &mut k);
    k
}

fn seal(plain: &[u8], password: &str) -> String {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut salt);
    rand::thread_rng().fill_bytes(&mut nonce);
    let c = aes_gcm::Aes256Gcm::new_from_slice(&key(password, &salt, ITERATIONS)).expect("key");
    let sealed = c.encrypt(aes_gcm::Nonce::from_slice(&nonce), Payload { msg: plain, aad: MAGIC.as_bytes() }).expect("seal");
    let b = base64::engine::general_purpose::STANDARD;
    format!("{MAGIC}\n{ITERATIONS}\n{}\n{}\n{}\n", b.encode(salt), b.encode(nonce), b.encode(sealed))
}

enum OpenError {
    NotABackup,
    WrongPassword,
}

fn open(text: &str, password: &str) -> Result<Vec<u8>, OpenError> {
    let lines: Vec<&str> = text.trim().lines().map(str::trim).collect();
    if lines.len() != 5 || lines[0] != MAGIC {
        return Err(OpenError::NotABackup);
    }
    let it: u32 = lines[1].parse().ok().filter(|i| (100_000..=5_000_000).contains(i)).ok_or(OpenError::NotABackup)?;
    let b = base64::engine::general_purpose::STANDARD;
    let salt = b.decode(lines[2]).ok().filter(|s| s.len() == 16).ok_or(OpenError::NotABackup)?;
    let nonce = b.decode(lines[3]).ok().filter(|s| s.len() == 12).ok_or(OpenError::NotABackup)?;
    let sealed = b.decode(lines[4]).ok().filter(|s| s.len() >= 16).ok_or(OpenError::NotABackup)?;
    let c = aes_gcm::Aes256Gcm::new_from_slice(&key(password, &salt, it)).map_err(|_| OpenError::NotABackup)?;
    c.decrypt(aes_gcm::Nonce::from_slice(&nonce), Payload { msg: &sealed, aad: MAGIC.as_bytes() }).map_err(|_| OpenError::WrongPassword)
}

fn theme_to_android(t: &str) -> &'static str {
    match t {
        "light" => "LIGHT",
        "dark" => "DARK",
        "black" => "BLACK",
        _ => "SYSTEM",
    }
}

fn export() -> String {
    let p = prefs::load();
    let c = Config {
        format: "arrctrl-config".into(),
        version: 1,
        app_version: Some(env!("CARGO_PKG_VERSION").into()),
        created_at: gtk::glib::DateTime::now_local().ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()),
        settings: Settings {
            theme: Some(theme_to_android(&p.theme).into()),
            dynamic_color: Some(p.wallpaper_colour),
            movies_grid: Some(p.movies_grid),
            movies_sort: Some(p.movies_sort.clone()),
            movies_sort_descending: Some(p.movies_sort_desc),
            series_grid: Some(p.series_grid),
            series_sort: Some(p.series_sort.clone()),
            series_sort_descending: Some(p.series_sort_desc),
            calendar_month: Some(p.calendar_month),
            calendar_kind: Some(p.calendar_kind.clone()),
            calendar_monitored_only: Some(p.calendar_monitored_only),
            disk_warn_percent: Some(p.disk_warn_percent),
        },
        servers: servers::all()
            .iter()
            .map(|s| BackupServer {
                kind: s.kind.id().into(),
                name: s.name.clone(),
                url: s.url.clone(),
                username: s.username.clone(),
                // (There, but the keyring doesn't give it now: it still counts.)
                had_key: !s.api_key.is_empty() || (!s.uses_login() && servers::unread(&s.id)),
                had_password: !s.password.is_empty() || (s.uses_login() && servers::unread(&s.id)),
                had_certificate: !s.cert_sha256.is_empty(),
            })
            .collect(),
    };
    serde_json::to_string(&c).unwrap_or_default()
}

/// The decrypted content, checked; Err(true) when it's from a newer version.
fn parse(text: &str) -> Result<Config, bool> {
    let mut c: Config = serde_json::from_str(text).map_err(|_| false)?;
    if c.format != "arrctrl-config" {
        return Err(false);
    }
    if c.version > 1 {
        return Err(true);
    }
    c.servers = c
        .servers
        .into_iter()
        .take(100)
        .filter_map(|mut s| {
            let k = ServiceType::of(&s.kind)?;
            s.url = urls::normalise(&s.url)?;
            s.kind = k.id().into();
            s.name = s.name.chars().take(80).collect();
            s.username = s.username.chars().take(200).collect();
            Some(s)
        })
        .collect();
    Ok(c)
}

fn apply(s: &Settings) {
    prefs::update(|p| {
        if let Some(t) = &s.theme {
            if let Some(v) = match t.as_str() {
                "SYSTEM" => Some("system"),
                "LIGHT" => Some("light"),
                "DARK" => Some("dark"),
                "BLACK" => Some("black"),
                _ => None,
            } {
                p.theme = v.into();
            }
        }
        // dynamic_color is the old wallpaper switch, which no longer changes the look on Android
        // ("Colour from wallpaper" isn't part of the backup there), so it's not restored.
        if let Some(v) = s.movies_grid {
            p.movies_grid = v;
        }
        if let Some(v) = s.movies_sort.as_ref().filter(|v| ["TITLE", "YEAR", "ADDED", "RELEASE", "SIZE", "RATING"].contains(&v.as_str())) {
            p.movies_sort = v.clone();
        }
        if let Some(v) = s.movies_sort_descending {
            p.movies_sort_desc = v;
        }
        if let Some(v) = s.series_grid {
            p.series_grid = v;
        }
        if let Some(v) = s.series_sort.as_ref().filter(|v| ["TITLE", "YEAR", "ADDED", "NEXT_AIRING", "PREVIOUS_AIRING", "SIZE", "PROGRESS"].contains(&v.as_str())) {
            p.series_sort = v.clone();
        }
        if let Some(v) = s.series_sort_descending {
            p.series_sort_desc = v;
        }
        if let Some(v) = s.calendar_month {
            p.calendar_month = v;
        }
        if let Some(v) = s.calendar_kind.as_ref().filter(|v| ["ALL", "MOVIES", "SERIES", "MUSIC"].contains(&v.as_str())) {
            p.calendar_kind = v.clone();
        }
        if let Some(v) = s.calendar_monitored_only {
            p.calendar_monitored_only = v;
        }
        if let Some(v) = s.disk_warn_percent.filter(|v| [5, 10, 15, 20, 25].contains(v)) {
            p.disk_warn_percent = v;
        }
    });
    let p = prefs::load();
    crate::theme::apply(&p.theme);
    crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
}

fn is_here(s: &BackupServer) -> bool {
    servers::all().iter().any(|h| h.kind.id() == s.kind && h.url.eq_ignore_ascii_case(&s.url))
}

/// Asks for a password (twice for a new backup).
fn password_dialog(win: &Window, title: &str, body: &str, confirm: &str, repeat: bool, on: impl Fn(String, &adw::AlertDialog) + 'static) {
    let d = adw::AlertDialog::new(Some(title), Some(body));
    let b = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let p1 = gtk::PasswordEntry::builder().show_peek_icon(true).placeholder_text(t("Password")).activates_default(true).build();
    crate::ui::hint::fits(&p1);
    let p2 = gtk::PasswordEntry::builder().show_peek_icon(true).placeholder_text(t("Password again")).activates_default(true).visible(repeat).build();
    crate::ui::hint::fits(&p2);
    let err = widgets::text("", &["error-text", "caption"]);
    err.set_visible(false);
    b.append(&p1);
    b.append(&p2);
    b.append(&err);
    d.set_extra_child(Some(&b));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm)]);
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    d.set_response_enabled("ok", false);
    let check = {
        let (d, p1, p2, err) = (d.clone(), p1.clone(), p2.clone(), err.clone());
        move || {
            let a = p1.text().to_string();
            let problem = if repeat && a.chars().count() < MIN_PASSWORD {
                Some(f("At least {a0} characters", &[("a0", &MIN_PASSWORD)]))
            } else if repeat && !p2.text().is_empty() && p2.text() != a {
                Some(t("The passwords aren't the same").to_string())
            } else {
                None
            };
            err.set_visible(problem.is_some() && !a.is_empty());
            err.set_label(problem.as_deref().unwrap_or(""));
            d.set_response_enabled("ok", problem.is_none() && !a.is_empty() && (!repeat || p2.text() == a));
        }
    };
    for e in [&p1, &p2] {
        let c = check.clone();
        e.connect_changed(move |_| c());
    }
    d.connect_response(None, move |d, r| {
        if r == "ok" {
            on(p1.text().to_string(), d);
        }
    });
    d.present(Some(win.widget()));
}

/// What the file is made of, each with what is said when some of it couldn't be read.
fn made_of() -> [(std::path::PathBuf, &'static str); 2] {
    [(crate::data::prefs::path(), t("Settings: some are back to what they were at the start. Check them.")), (crate::data::servers::path(), t("Servers: some may be missing. Add them again."))]
}

/// False, with the reason shown, while something of it can't be opened.
fn can(win: &Window, title: &str) -> bool {
    backup_whole::can(win.widget(), title, &made_of(), false)
}

/// The Backup group in Settings, and the list of servers from a restored backup.
pub fn group(win: &Window) -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let g = Group::new(Some(t("Backup"))).with_footer(t("An encrypted file with ArrCtrl's own configuration: its look, the layout and sort order of Movies and Series, the calendar view, the disk space warning, and your list of servers (service, name, address, user name). Only the password you choose opens it. API keys, passwords, trusted certificates, the app lock and the notification settings are never in the file."));
    let offers = Group::new(Some(t("Servers from your backup"))).with_footer(t("These servers were in the backup but aren't set up on this phone. Tap one to add it: the address is filled in, you enter its API key or password. This list is forgotten when ArrCtrl closes; restore the backup again to get it back."));
    let fill_offers = {
        let (win, offers) = (win.clone(), offers.clone());
        move || {
            offers.clear();
            let waiting: Vec<BackupServer> = OFFERS.with(|o| o.borrow().iter().filter(|s| !is_here(s)).cloned().collect());
            offers.set_visible(!waiting.is_empty());
            for s in waiting {
                let kind = ServiceType::of(&s.kind);
                let label = kind.map(|k| k.label().to_string()).unwrap_or(s.kind.clone());
                let w = win.clone();
                let s2 = s.clone();
                offers.add(&widgets::nav_row(if s.name.is_empty() { &label } else { &s.name }, Some(&format!("{label} · {}", s.url)), Some("list-add-symbolic"), move || {
                    if let Some(k) = kind {
                        crate::ui::server_edit::open_new(&w, k, crate::ui::server_edit::Prefill { name: s2.name.clone(), url: s2.url.clone(), username: s2.username.clone() });
                    }
                }));
            }
            let o2 = offers.clone();
            offers.add(&widgets::button_row(t("Hide this list"), None, None, move || {
                OFFERS.with(|o| o.borrow_mut().clear());
                o2.set_visible(false);
            }));
        }
    };
    fill_offers();
    {
        let f2 = fill_offers.clone();
        servers::watch(&offers.root, move || f2());
    }
    let w = win.clone();
    g.add(&widgets::nav_row(t("Back up configuration"), Some(t("Save an encrypted file, for example in Downloads or a cloud folder")), Some("document-save-symbolic"), move || {
        if !can(&w, t("No file was written")) {
            return;
        }
        let w2 = w.clone();
        password_dialog(&w, t("Choose a backup password"), &f("The backup is encrypted with this password. At least {a0} characters. It isn't stored anywhere: without it the backup can't be opened, not by you either.", &[("a0", &MIN_PASSWORD)]), t("Choose where to save"), true, move |password, _| {
            let date = gtk::glib::DateTime::now_local().ok().and_then(|d| d.format("%Y-%m-%d").ok()).map(|s| s.to_string()).unwrap_or_default();
            let fd = gtk::FileDialog::builder().title(t("Back up configuration")).initial_name(format!("arrctrl-backup-{date}.arrctrl")).build();
            crate::ui::lock::expect_return();
            let w3 = w2.clone();
            fd.save(Some(w2.widget()), gtk::gio::Cancellable::NONE, move |r| {
                let Ok(file) = r else { return };
                let Some(path) = file.path() else { return };
                let plain = export();
                if !can(&w3, t("No file was written")) {
                    return;
                }
                let (w4, password) = (w3.clone(), password.clone());
                rt::spawn_local(async move {
                    // Stretching the password takes a moment: off the main thread.
                    let ok = rt::run(async move { tokio::task::spawn_blocking(move || crate::data::save_as::write(&path, seal(plain.as_bytes(), &password).as_bytes()).is_ok()).await.unwrap_or(false) }).await;
                    if ok && backup_whole::said_missing(w4.widget(), &made_of()) {
                        return;
                    }
                    w4.toast(if ok { t("Backup saved") } else { t("Couldn't save the backup") });
                });
            });
        });
    }));
    let (w, fo) = (win.clone(), fill_offers.clone());
    g.add(&widgets::nav_row(t("Restore from a backup"), Some(t("Open a backup file made before, on this or another phone")), Some("document-open-symbolic"), move || {
        if !can(&w, t("Nothing was restored")) {
            return;
        }
        let fd = gtk::FileDialog::builder().title(t("Restore from a backup")).build();
        crate::ui::lock::expect_return();
        let (w2, fo) = (w.clone(), fo.clone());
        fd.open(Some(w.widget()), gtk::gio::Cancellable::NONE, move |r| {
            let Ok(file) = r else { return };
            let Some(path) = file.path() else { return };
            // A backup is a few kilobytes; anything far bigger isn't one.
            let text = match std::fs::metadata(&path) {
                Ok(m) if m.len() <= MAX_BYTES => std::fs::read_to_string(&path).ok(),
                _ => None,
            };
            let Some(text) = text else {
                w2.toast(t("Couldn't read the file"));
                return;
            };
            if !text.trim_start().starts_with(MAGIC) {
                w2.toast(t("That isn't an ArrCtrl backup"));
                return;
            }
            let (w3, fo) = (w2.clone(), fo.clone());
            password_dialog(&w2, t("Backup password"), t("Enter the password this backup was made with."), t("Open"), false, move |password, _| {
                let (w4, text, fo) = (w3.clone(), text.clone(), fo.clone());
                rt::spawn_local(async move {
                    let r = rt::run(async move { tokio::task::spawn_blocking(move || open(&text, &password)).await.unwrap_or(Err(OpenError::NotABackup)) }).await;
                    let plain = match r {
                        Ok(p) => p,
                        Err(OpenError::WrongPassword) => return w4.toast(t("Wrong password, or the file is damaged")),
                        Err(OpenError::NotABackup) => return w4.toast(t("That isn't an ArrCtrl backup")),
                    };
                    let c = match parse(&String::from_utf8_lossy(&plain)) {
                        Ok(c) => c,
                        Err(true) => return w4.toast(t("This backup is from a newer ArrCtrl. Update the app first.")),
                        Err(false) => return w4.toast(t("That isn't an ArrCtrl backup")),
                    };
                    preview(&w4, c, fo);
                });
            });
        });
    }));
    root.append(&g.root);
    root.append(&offers.root);
    root
}

fn preview(win: &Window, c: Config, fill_offers: impl Fn() + 'static) {
    let when = c.created_at.as_deref().and_then(|s| crate::fmt::instant(Some(s))).map(crate::fmt::date_time).unwrap_or_else(|| "–".into());
    let here = c.servers.iter().filter(|s| is_here(s)).count();
    let missing: Vec<&BackupServer> = c.servers.iter().filter(|s| !is_here(s)).collect();
    let mut body = f("Made on {a0} with ArrCtrl {a1}. Its settings replace the ones here: theme and colours, the layout and sort order of Movies and Series, the calendar view and the disk space warning.", &[("a0", &when), ("a1", &c.app_version.clone().unwrap_or_else(|| "?".into()))]);
    if here > 0 {
        body.push_str("\n\n");
        body.push_str(&p("{n} server in the backup is already set up here.", "{n} servers in the backup are already set up here.", here as i64, &[]));
    }
    if !missing.is_empty() {
        body.push_str("\n\n");
        body.push_str(&p("{n} server isn't on this phone yet and will be offered to add:", "{n} servers aren't on this phone yet and will be offered to add:", missing.len() as i64, &[]));
        for s in &missing {
            body.push_str(&format!("\n• {} ({})", if s.name.is_empty() { &s.kind } else { &s.name }, s.url));
        }
    }
    body.push_str("\n\n");
    body.push_str(t("Servers already here, API keys, passwords, trusted certificates, the app lock and notifications stay exactly as they are. No server is added without you: each one opens in Add server, where you enter its key."));
    let w = win.clone();
    widgets::confirm(win, t("Restore this backup?"), Some(&body), t("Restore"), false, move || {
        apply(&c.settings);
        OFFERS.with(|o| *o.borrow_mut() = c.servers.iter().filter(|s| !is_here(s)).cloned().collect());
        fill_offers();
        // The page behind still shows the choices from before.
        w.nav().visible_page().map(|p| p.emit_by_name::<()>("showing", &[]));
        w.toast(t("Settings restored"));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made outside this app, with another library, after the format of ArrCtrl for Android
    /// (BackupCrypto.kt). Password "päss wörd 1".
    const SAMPLE: &str = "ARRCTRL-BACKUP1\n310000\nAQIDBAUGBwgJCgsMDQ4PEA==\noKGio6Slpqeoqaqr\nU8w5cSYATENxHFMkx+g5cJSDLCA40PXRGiU5PpH18BYbIR3Bg8p8VqyEeF7dIr80NBbCJFdtnqWyny7FZ95VVJBNIr+apa+tqxXW6MN521xskjPG+uFD5nlxcfqot5Q+pNxxX2FrAzBAdTDXJ1tWm/HlUCljOp858Qss53R/L5ESt3nhgj41rDAsHyKcs0autN3FnloC9dW8S8yPV/OFiH7lxk1s9Nf3ZRk5TQ+leS5gNMBXI0cKw5d32FOVT4/TeqQ73Q==\n";

    #[test]
    fn opens_the_shared_format() {
        let plain = open(SAMPLE, "päss wörd 1").ok().expect("opens");
        let c = parse(std::str::from_utf8(&plain).unwrap()).ok().expect("a config");
        assert_eq!(c.settings.theme.as_deref(), Some("DARK"));
        assert_eq!(c.settings.disk_warn_percent, Some(10));
        assert_eq!(c.settings.movies_grid, None);
        assert_eq!(c.servers.len(), 1);
        assert_eq!((c.servers[0].kind.as_str(), c.servers[0].url.as_str(), c.servers[0].had_key), ("radarr", "http://192.168.0.10:7878", true));
        // Windows line endings and blank lines around it, as a mail program may leave them.
        assert!(open(&format!("\n{}\n", SAMPLE.replace('\n', "\r\n")), "päss wörd 1").is_ok());
    }

    #[test]
    fn refuses_what_isnt_right() {
        assert!(matches!(open(SAMPLE, "pass word 1"), Err(OpenError::WrongPassword)));
        assert!(matches!(open("hello", "x"), Err(OpenError::NotABackup)));
        // A made-up number of rounds would keep the phone busy for minutes, or make the key weak.
        for n in ["4000000000", "5000001", "1000", "-1", "x"] {
            assert!(matches!(open(&SAMPLE.replacen("310000", n, 1), "päss wörd 1"), Err(OpenError::NotABackup)));
        }
        // A changed file is noticed.
        let changed = SAMPLE.replacen("oKGio6Sl", "BKGio6Sl", 1);
        assert_ne!(changed, SAMPLE);
        assert!(matches!(open(&changed, "päss wörd 1"), Err(OpenError::WrongPassword)));
    }

    #[test]
    fn seals_and_opens() {
        let a = seal(b"text", "long enough");
        assert_eq!(a.lines().count(), 5);
        assert_eq!(open(&a, "long enough").ok().unwrap(), b"text");
        assert_ne!(a, seal(b"text", "long enough"));
    }

    #[test]
    fn config_checks() {
        assert!(matches!(parse("{}"), Err(false)));
        assert!(matches!(parse(r#"{"format":"arrctrl-config","version":2}"#), Err(true)));
        let long = "x".repeat(300);
        let c = parse(&format!(r#"{{"format":"arrctrl-config","version":1,"new":1,"servers":[{{"type":"nope","url":"http://a.lan"}},{{"type":"sonarr","url":"ftp://a.lan"}},{{"type":"sonarr","url":"nas.lan:8989/","name":"{long}","username":"{long}"}}]}}"#)).ok().unwrap();
        assert_eq!(c.servers.len(), 1);
        assert_eq!(c.servers[0].url, "http://nas.lan:8989");
        assert_eq!((c.servers[0].name.len(), c.servers[0].username.len()), (80, 200));
    }
}
