// SPDX-License-Identifier: GPL-3.0-only
//! Interactive search results (ReleasesScreen.kt), shared by Radarr and Sonarr. To be written.

use crate::data::servers::Server;
use crate::ui::window::Window;

/// Opens the releases for `query` (e.g. "/release?movieId=5") on `server`; `title` names what they're for.
pub fn open(win: &Window, _server: Server, _title: String, _query: String) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}
