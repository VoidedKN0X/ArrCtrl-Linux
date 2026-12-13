// SPDX-License-Identifier: GPL-3.0-only
//! arrctrl:// links. To be written.

use crate::ui::window::Window;

pub fn open(win: &Window, _kind: &str, _tmdb: i64, _tvdb: i64) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}

/// Checks an arrctrl:// link: "link/movie/<tmdb>" or "link/series/<tvdb>/<tmdb>", or None.
pub fn parse(_uri: &str) -> Option<String> {
    None
}
