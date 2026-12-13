// SPDX-License-Identifier: GPL-3.0-only
//! Activity tab: queue, torrents, history; torrent page, manual import, add torrent. To be written.

use crate::ui::window::Window;

pub fn tab(_win: &Window, _header: &adw::HeaderBar) -> gtk::Widget {
    crate::ui::widgets::loading()
}

pub fn open_add_torrent(win: &Window, _link: Option<String>, _file: Option<std::path::PathBuf>) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}

pub fn open_torrent(win: &Window, _server_id: &str, _hash: &str) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}

pub fn open_manual_import(win: &Window, _server_id: &str, _download_id: &str, _title: &str) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}
