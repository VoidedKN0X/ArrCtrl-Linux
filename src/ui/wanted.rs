// SPDX-License-Identifier: GPL-3.0-only
//! Wanted: missing and cutoff unmet. To be written.

use crate::ui::window::Window;

pub fn open(win: &Window, _server_id: Option<String>) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}
