// SPDX-License-Identifier: GPL-3.0-only
//! Add or edit a server. To be written.

use crate::data::servers::ServiceType;
use crate::ui::window::Window;

/// Pre-filled values for a new server (from a restored backup): never a key or password.
#[derive(Default, Clone)]
pub struct Prefill {
    pub name: String,
    pub url: String,
    pub username: String,
}

pub fn open_new(win: &Window, _kind: ServiceType, _prefill: Prefill) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}

pub fn open_edit(win: &Window, _id: &str) {
    let (p, _) = crate::ui::widgets::page("…", &crate::ui::widgets::loading());
    win.push(&p);
}
