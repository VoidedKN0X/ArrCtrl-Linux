// SPDX-License-Identifier: GPL-3.0-only
//! Notifications: background checks and instant wake-ups through ntfy. To be written.

/// Whether ArrCtrl keeps running with the window closed (notifications on).
pub fn keeps_running() -> bool {
    let p = crate::data::prefs::load();
    p.notify_enabled
}

pub fn start(_app: &adw::Application) {}

/// Forgets what the checks saw, so every server starts fresh.
pub fn reset_seen() {}
