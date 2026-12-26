// SPDX-License-Identifier: GPL-3.0-only
//! The app's settings (AppSettings.kt): a JSON file in ~/.config/arrctrl. Not secret: the
//! server list's secrets live in servers.rs, the lock's keys in lock.rs.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

/// Events notified out of the box (NotifyEvent names).
pub const DEFAULT_NOTIFY_EVENTS: [&str; 5] = ["IMPORTED", "FAILED", "ATTENTION", "HEALTH", "DISK"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// "system", "light", "dark" or "black".
    pub theme: String,
    /// "Colour from wallpaper" (on by default since Ctrl Island): the tones come from the phone's
    /// accent colour instead of ArrCtrl's indigo. A new key, so the old switch (off by default
    /// before) doesn't carry over, as on Android.
    pub wallpaper_colour: bool,
    /// Solid panels instead of glass.
    pub reduce_transparency: bool,
    /// Movies tab: posters in a grid (true) or a list.
    pub movies_grid: bool,
    /// Movies tab sort: TITLE, YEAR, ADDED, RELEASE, SIZE, RATING.
    pub movies_sort: String,
    pub movies_sort_desc: bool,
    pub series_grid: bool,
    /// Series tab sort: TITLE, YEAR, ADDED, NEXT_AIRING, PREVIOUS_AIRING, PROGRESS, SIZE, RATING.
    pub series_sort: String,
    pub series_sort_desc: bool,
    /// Calendar: month grid (true) or agenda list (the default).
    pub calendar_month: bool,
    /// Calendar: ALL, MOVIES, SERIES (and MUSIC).
    pub calendar_kind: String,
    pub calendar_monitored_only: bool,
    /// Calendar: ids of the Radarr, Sonarr and Lidarr servers it leaves out.
    pub calendar_hidden_servers: Vec<String>,
    /// System health warns when a disk has less than this percentage free.
    pub disk_warn_percent: u32,
    /// Master switch for notifications. Off until you turn it on.
    pub notify_enabled: bool,
    /// "Run in the background": ArrCtrl keeps running after its window closes and starts at login
    /// while notifications are on. Off: nothing runs while it's closed.
    pub run_in_background: bool,
    /// Minutes between background checks; 0 = only when a push wakes the app.
    pub notify_interval: u32,
    /// NotifyEvent names that are switched on.
    pub notify_events: Vec<String>,
    /// Server ids you don't want notifications from.
    pub notify_muted: Vec<String>,
    /// Ongoing notification with active downloads (off by default).
    pub notify_ongoing: bool,
    /// Instant checks through ntfy.
    pub push_enabled: bool,
    /// Your ntfy server, e.g. https://ntfy.example.com.
    pub push_server: String,
    /// The topic ArrCtrl listens on (made once, "up" + random letters, as ntfy's UnifiedPush topics).
    pub push_topic: String,
    /// App lock: "IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1" or "RESTART".
    pub lock_timeout: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            wallpaper_colour: true,
            reduce_transparency: false,
            movies_grid: true,
            movies_sort: "TITLE".into(),
            movies_sort_desc: false,
            series_grid: true,
            series_sort: "TITLE".into(),
            series_sort_desc: false,
            calendar_month: false,
            calendar_kind: "ALL".into(),
            calendar_monitored_only: true,
            calendar_hidden_servers: vec![],
            disk_warn_percent: 10,
            notify_enabled: false,
            run_in_background: true,
            notify_interval: 30,
            notify_events: DEFAULT_NOTIFY_EVENTS.iter().map(|s| s.to_string()).collect(),
            notify_muted: vec![],
            notify_ongoing: false,
            push_enabled: false,
            push_server: String::new(),
            push_topic: String::new(),
            lock_timeout: "IMMEDIATELY".into(),
        }
    }
}

impl Prefs {
    /// Milliseconds away before the app lock asks again; None = only after a restart.
    pub fn lock_timeout_secs(&self) -> Option<i64> {
        match self.lock_timeout.as_str() {
            "MINUTE_1" => Some(60),
            "MINUTES_5" => Some(300),
            "MINUTES_15" => Some(900),
            "HOUR_1" => Some(3600),
            "RESTART" => None,
            _ => Some(0),
        }
    }
    /// The push address servers post to: <server>/<topic>?up=1 (as ntfy hands out for UnifiedPush).
    pub fn push_endpoint(&self) -> Option<String> {
        if self.push_server.is_empty() || self.push_topic.is_empty() {
            return None;
        }
        Some(format!("{}/{}?up=1", self.push_server.trim_end_matches('/'), self.push_topic))
    }
}

pub fn dir() -> PathBuf {
    // The unit tests have a folder of their own, on any machine.
    #[cfg(test)]
    let base = std::env::temp_dir().join(format!("arrctrl-tests-{}", std::process::id()));
    #[cfg(not(test))]
    let base = gtk::glib::user_config_dir();
    base.join("arrctrl")
}

pub fn path() -> PathBuf {
    dir().join("settings.json")
}

/// The settings as they are now, one copy for all threads: a thread with an old copy of its own would write that whole
/// over what was changed since (a protection that was turned on, for example).
static CACHE: Mutex<Option<Prefs>> = Mutex::new(None);
/// One change at a time.
static CHANGING: Mutex<()> = Mutex::new(());

fn cache() -> MutexGuard<'static, Option<Prefs>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn(&Prefs)>)>> = const { RefCell::new(Vec::new()) };
}

pub fn load() -> Prefs {
    if let Some(p) = cache().clone() {
        return p;
    }
    let p: Prefs = crate::intact::load(&path());
    // (Changed while it was read: that counts.)
    cache().get_or_insert(p).clone()
}

/// Reads the file again (the background process and the window share it).
pub fn reload() -> Prefs {
    let _one = CHANGING.lock();
    *cache() = None;
    load()
}

/// False: it couldn't be written (which is said, saved.rs); the change then lasts until the app stops.
fn write(p: &Prefs) -> bool {
    let ok = crate::saved::json(p, |b| crate::intact::write(&path(), b));
    *cache() = Some(p.clone());
    ok
}

fn tell_watchers(p: &Prefs) {
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in list {
        f(p);
    }
}

/// Changes the settings with `f` and saves them.
pub fn update(f: impl FnOnce(&mut Prefs)) -> Prefs {
    let one = CHANGING.lock();
    let mut p = load();
    f(&mut p);
    write(&p);
    // (Before the watchers: they may change something themselves.)
    drop(one);
    tell_watchers(&p);
    p
}

/// Calls `f` after every change while `owner` is alive.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn(&Prefs) + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, std::rc::Rc::new(f)))));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread that has read the settings before a change doesn't bring the old ones back with a change of its own.
    #[test]
    fn a_change_on_another_thread_keeps_what_was_changed_since() {
        assert!(path().starts_with(std::env::temp_dir()), "only in a test folder");
        // (Open to the tests that aren't root.)
        std::fs::create_dir_all(dir()).unwrap();
        update(|p| p.reduce_transparency = false);
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (ready, is_ready) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            assert!(!load().reduce_transparency);
            ready.send(()).unwrap();
            wait.recv().unwrap();
            assert!(load().reduce_transparency);
            update(|p| p.theme = "BLACK".into());
        });
        is_ready.recv().unwrap();
        update(|p| p.reduce_transparency = true);
        go.send(()).unwrap();
        other.join().unwrap();
        for p in [load(), crate::intact::load::<Prefs>(&path())] {
            assert!(p.reduce_transparency && p.theme == "BLACK");
        }
    }
}
