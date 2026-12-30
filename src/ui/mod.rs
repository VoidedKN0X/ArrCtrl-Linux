// SPDX-License-Identifier: GPL-3.0-only
pub mod backup_whole;
pub mod calm;
#[allow(dead_code)]
pub mod fit;
pub mod inview;
pub mod room;
pub mod fold;
pub mod unreadable;
#[cfg(feature = "testhooks")]
pub mod frametest;
pub mod flat;
pub mod glow;
pub mod blurbar;
pub mod activity;
pub mod autobrr;
pub mod backup;
pub mod bazarr;
pub mod calendar;
pub mod cleanuparr;
pub mod egg;
pub mod health;
pub mod home;
pub mod images;
pub mod near;
pub mod import;
pub mod links;
pub mod cover;
pub mod covered;
pub mod lock;
pub mod maintenance;
pub mod more;
pub mod movies;
pub mod music;
pub mod notifications;
pub mod profiles;
pub mod prowlarr;
pub mod releases;
pub mod ring;
pub mod series;
pub mod server_edit;
pub mod settings;
pub mod sheet;
pub mod stats;
pub mod status;
pub mod subtitles;
pub mod util;
pub mod wanted;
pub mod hint;
pub mod widgets;
pub mod title_slot;
pub mod touchtext;
pub mod stays;
pub mod window;
pub mod you;

use window::Window;

/// Opens what a notification, a link or ARRCTRL_PAGE points at: "activity", "calendar", "health",
/// "server/<server>" (its settings), "movie/<server>/<id>", "series/<server>/<id>", "artist/<server>/<id>", "link/movie/<tmdb>",
/// "link/series/<tvdb>/<tmdb>", "add-torrent", or a screen name for testing.
pub fn open_target(win: &Window, target: &str) {
    if crate::data::lock::enabled() && !crate::data::lock::is_open() {
        lock::open_after_unlock(target);
        return;
    }
    // A magnet link or a torrent file: put ready on the "Add torrent" page.
    if target.starts_with("magnet:") {
        return activity::open_add_torrent(win, Some(target.to_string()), None);
    }
    if let Some(p) = target.strip_prefix("torrent-file:") {
        return activity::open_add_torrent(win, None, Some(p.into()));
    }
    let parts: Vec<&str> = target.split('/').collect();
    let id = |i: usize| parts.get(i).and_then(|x| x.parse::<i64>().ok()).filter(|x| *x > 0);
    match parts[0] {
        "activity" | "calendar" | "movies" | "series" | "more" if parts.len() == 1 => win.select_tab(parts[0]),
        "health" => health::open(win),
        "server" => {
            if let Some(s) = parts.get(1) {
                server_edit::open_edit(win, s);
            }
        }
        "movie" => {
            if let (Some(s), Some(m)) = (parts.get(1), id(2)) {
                movies::open_movie(win, s, m);
            }
        }
        "series" => {
            if let (Some(s), Some(m)) = (parts.get(1), id(2)) {
                series::open_series(win, s, m);
            }
        }
        "artist" => {
            if let (Some(s), Some(m)) = (parts.get(1), id(2)) {
                music::open_artist(win, s, m);
            }
        }
        "link" => match parts.get(1).copied() {
            Some("movie") => {
                if let Some(tmdb) = id(2) {
                    links::open(win, "movie", tmdb, 0);
                }
            }
            Some("series") => {
                let tvdb = id(2).unwrap_or(0);
                let tmdb = id(3).unwrap_or(0);
                if tvdb > 0 || tmdb > 0 {
                    links::open(win, "series", tmdb, tvdb);
                }
            }
            _ => {}
        },
        "torrent" => {
            if let (Some(s), Some(h)) = (parts.get(1), parts.get(2)) {
                activity::open_torrent(win, s, h);
            }
        }
        "add-torrent" => activity::open_add_torrent(win, None, None),
        "app-lock" => lock::pin_request(win, lock::Request::Enable, || {}),
        "you" => you::open(win),
        #[cfg(feature = "testhooks")]
        "toast" => win.toast("A message that is long enough to wrap over two lines"),
        "settings" => settings::open(win),
        "notifications" => notifications::open(win),
        "import" => import::open(win),
        "prowlarr" => prowlarr::open(win),
        "bazarr" => bazarr::open(win),
        "autobrr" => autobrr::open(win),
        "cleanuparr" => cleanuparr::open(win),
        "maintenance" => maintenance::open(win),
        "profiles" => profiles::open(win),
        "stats" => stats::open(win),
        "wanted" => wanted::open(win, None),
        "music" => music::open_music(win),
        // For checking the easter egg on a device (it never changes anything).
        "egg" => egg::pirate(),
        _ => {}
    }
}
pub mod release;
pub mod says;
#[cfg(feature = "testhooks")]
pub mod soak;
