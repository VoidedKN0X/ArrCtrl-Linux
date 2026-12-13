// SPDX-License-Identifier: GPL-3.0-only
//! Music (Lidarr): artists, artist page, add artist. To be written.

use crate::ui::window::Window;

pub fn open_music(win: &Window) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}

pub fn open_artist(win: &Window, _server_id: &str, _artist_id: i64) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}

pub fn open_add(win: &Window, _server_id: &str) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}
