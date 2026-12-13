// SPDX-License-Identifier: GPL-3.0-only
//! Series tab (Sonarr): library, series and season pages, add series. To be written.

use crate::ui::window::Window;

pub fn tab(_win: &Window, _header: &adw::HeaderBar) -> gtk::Widget {
    crate::ui::widgets::loading()
}

pub fn open_series(win: &Window, _server_id: &str, _series_id: i64) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}

pub fn open_add(win: &Window, _server_id: &str, _term: Option<String>) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}
