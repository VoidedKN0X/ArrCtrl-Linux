// SPDX-License-Identifier: GPL-3.0-only
//! ArrCtrl for Linux phones: Radarr, Sonarr, Lidarr, Prowlarr, Bazarr, qBittorrent, autobrr and
//! Cleanuparr in one app, on GTK4/libadwaita.

/// A test or debug hook from the environment (`<APP>_TAB`, …): only in builds with the
/// `testhooks` feature; release builds don't read (or contain) them.
#[macro_export]
macro_rules! hook {
    ($name:literal) => {{
        #[cfg(feature = "testhooks")]
        let v = std::env::var($name);
        #[cfg(not(feature = "testhooks"))]
        let v: ::std::result::Result<String, ::std::env::VarError> = Err(std::env::VarError::NotPresent);
        v
    }};
}

/// [hook] for `var_os`.
#[macro_export]
macro_rules! hook_os {
    ($name:literal) => {{
        #[cfg(feature = "testhooks")]
        let v = std::env::var_os($name);
        #[cfg(not(feature = "testhooks"))]
        let v: Option<std::ffi::OsString> = None;
        v
    }};
}

/// Forgets a test hook once it has been used (testhooks builds only).
#[macro_export]
macro_rules! unhook {
    ($name:literal) => {{
        #[cfg(feature = "testhooks")]
        {
            let name: &str = $name;
            unsafe { std::env::remove_var(name) };
        }
    }};
}

mod api;
mod data;
mod fmt;
mod haptic;
mod i18n;
// (Shared by the Ctrl apps: not every app uses all of it.)
#[allow(dead_code)]
mod intact;
mod notify;
mod ntfyctrl;
mod picsize;
mod refused;
mod rt;
mod saved;
mod theme;
mod ui;

use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::gio;

/// Started at login with --background: check and notify without opening the window.
static BACKGROUND: AtomicBool = AtomicBool::new(false);

pub const APP_ID: &str = "com.vknxworks.ArrCtrl";

/// ARRCTRL_TEST=1: a separate instance for testing (its own app ID and keyring items; point
/// XDG_CONFIG_HOME, XDG_DATA_HOME and XDG_CACHE_HOME at a temporary folder too). It never
/// touches the ArrCtrl you use or its servers.
pub fn test_mode() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| crate::hook_os!("ARRCTRL_TEST").is_some())
}

/// The application ID (also the keyring items' "application" attribute).
pub fn app_id() -> &'static str {
    if test_mode() { "com.vknxworks.ArrCtrl.Test" } else { APP_ID }
}

fn main() -> gtk::glib::ExitCode {
    // The main thread owns the main context from here on: a thread that is ready before run() starts would take it otherwise, and the app wouldn't open.
    let context = gtk::glib::MainContext::default();
    let _main = context.acquire();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();
    data::guard::harden_process();
    let _ = rt::rt();
    // How the lock's file is, before anything is written.
    data::lock::init();
    // "Forgot PIN?": what it started is finished before anything shows.
    data::reset::finish();
    // The app lock's state in the keyring and in the app's files are brought in line, off the start
    // path (it asks the keyring). A lock that was taken off by deleting a file comes back on.
    std::thread::spawn(|| {
        let turned_on = data::lock::reconcile();
        gtk::glib::MainContext::default().invoke(move || ui::lock::settled(turned_on));
    });
    gio::resources_register_include!("arrctrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(|app| {
        // The phone locks its screen or goes to sleep: ArrCtrl locks with it.
        data::guard::on_screen_lock(|| {
            if data::lock::enabled() && data::lock::is_open() {
                ui::lock::lock_now();
            }
        });
        let p = data::prefs::load();
        // For checking screens on a device: ARRCTRL_THEME=light|dark|black overrides the setting.
        let theme = crate::hook!("ARRCTRL_THEME").unwrap_or(p.theme.clone());
        // Test hooks: ARRCTRL_TEST_FONT=1.25 (or CTRL_FONT_SCALE) scales every text like the phone's text size setting.
        #[cfg(feature = "testhooks")]
        ui::soak::font("ARRCTRL_TEST_FONT");
        theme::init("/com/vknxworks/ArrCtrl", &theme, p.wallpaper_colour, p.reduce_transparency);
        let quit = gio::SimpleAction::new("quit", None);
        let a = app.clone();
        quit.connect_activate(move |_, _| a.quit());
        app.add_action(&quit);
        // A tapped notification: "activity", "health", "movie/<server>/<id>", …
        let open = gio::SimpleAction::new("open", Some(gtk::glib::VariantTy::STRING));
        let a = app.clone();
        open.connect_activate(move |_, v| {
            if let Some(target) = v.and_then(|v| v.str().map(str::to_owned)) {
                activate(&a, true);
                if let Some(w) = ui::window::Window::current() {
                    ui::open_target(&w, &target);
                }
            }
        });
        app.add_action(&open);
        // NtfyCtrl wakes ArrCtrl for a push or a due check (see ntfyctrl.rs).
        ntfyctrl::install_action(app, notify::on_wake);
        refused::keep_in(data::prefs::dir().join("refused"));
        notify::start(app);
    });
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().map(|a| a.to_string_lossy().to_string()).collect();
        let background = args.iter().any(|a| a == "--background");
        activate(app, !background && !BACKGROUND.swap(false, Ordering::SeqCst));
        let mut files = vec![];
        let mut i = 1;
        while i < args.len() {
            let a = &args[i];
            if a == "--open" {
                if let (Some(t), Some(w)) = (args.get(i + 1), ui::window::Window::current()) {
                    ui::open_target(&w, t);
                }
                i += 2;
                continue;
            }
            if !a.starts_with("--") {
                files.push(cl.create_file_for_arg(a));
            }
            i += 1;
        }
        if !files.is_empty() {
            app.open(&files, "");
        }
        0.into()
    });
    app.connect_activate(|app| activate(app, !BACKGROUND.swap(false, Ordering::SeqCst)));
    // magnet: links, .torrent files and arrctrl:// links.
    app.connect_open(|app, files, _| {
        activate(app, true);
        let Some(w) = ui::window::Window::current() else { return };
        for f in files {
            let uri = f.uri().to_string();
            let scheme = uri.split(':').next().unwrap_or("").to_lowercase();
            match scheme.as_str() {
                "arrctrl" => {
                    if let Some(target) = ui::links::parse(&uri) {
                        ui::open_target(&w, &target);
                    }
                }
                // (GIO makes "magnet:///?…" of "magnet:?…".)
                "magnet" => ui::open_target(&w, &format!("magnet:?{}", uri.split_once('?').map_or("", |(_, q)| q))),
                _ => {
                    if let Some(p) = f.path() {
                        ui::open_target(&w, &format!("torrent-file:{}", p.display()));
                    }
                }
            }
        }
    });
    let mut args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--background") {
        args.remove(i);
        BACKGROUND.store(true, Ordering::SeqCst);
    }
    app.run_with_args(&args)
}

fn activate(app: &adw::Application, show: bool) {
    // Started at login while NtfyCtrl does the background work: start-up already handed over
    // (registration up to date, own autostart entry gone). Only the "downloading" notification
    // still needs ArrCtrl running (NtfyCtrl then starts it at login).
    // "Run in the background" off (or nothing to do in the background): started with --background, it
    // ends right away.
    if !show && ui::window::Window::current().is_none() && !notify::keeps_running() {
        return;
    }
    if show {
        data::servers::all().iter().for_each(|s| notify::withdraw_refused(&s.id));
    }
    if let Some(w) = ui::window::Window::current() {
        if show {
            // Somebody is here: a sign-in that was refused goes out once more.
            if !w.widget().is_visible() {
                refused::start_anew();
            }
            w.present();
        }
        return;
    }
    // Running on with the window closed is notify::apply()'s hold (only while it's wanted).
    if show {
        refused::start_anew();
    }
    let win = ui::window::Window::new(app);
    win.start();
    if show {
        win.present();
    }
}
