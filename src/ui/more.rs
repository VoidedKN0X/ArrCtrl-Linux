// SPDX-License-Identifier: GPL-3.0-only
//! More tab. To be written.

use crate::ui::window::Window;

pub fn tab(_win: &Window, _header: &adw::HeaderBar) -> gtk::Widget {
    crate::ui::widgets::loading()
}
