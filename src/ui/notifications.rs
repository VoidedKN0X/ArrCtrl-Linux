// SPDX-License-Identifier: GPL-3.0-only
//! To be written.

use crate::ui::window::Window;

pub fn open(win: &Window) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}
