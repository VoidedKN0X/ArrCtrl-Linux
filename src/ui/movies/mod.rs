// SPDX-License-Identifier: GPL-3.0-only
//! Movies tab (Radarr): library, movie page, add movie. To be written.

use crate::ui::window::Window;

pub fn tab(_win: &Window, _header: &adw::HeaderBar) -> gtk::Widget {
    crate::ui::widgets::loading()
}

pub fn open_movie(win: &Window, _server_id: &str, _movie_id: i64) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}

pub fn open_add(win: &Window, _server_id: &str, _term: Option<String>) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}
