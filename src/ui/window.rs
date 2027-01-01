// SPDX-License-Identifier: GPL-3.0-only
//! The one window: a navigation stack (tabs at the bottom, pushed screens on top), toasts, and the
//! app lock watching when you leave and come back.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::i18n::t;

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    overlay: gtk::Overlay,
    tabs: RefCell<Option<adw::ViewStack>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
}

impl Window {
    pub fn new(app: &adw::Application) -> Self {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&toasts));
        let win = adw::ApplicationWindow::builder()
            .application(app)
            .title("ArrCtrl")
            .default_width(400)
            .default_height(800)
            .width_request(360)
            .height_request(120)
            .build();
        crate::ui::cover::install(&win, &overlay);
        crate::rt::watch_touch(&win);
        // Typing in a question goes on when the window gets lower or is turned (calm.rs).
        crate::ui::calm::dialogs(&win);
        // A page scrolls by finger from a text that can be marked (touchtext.rs).
        crate::ui::touchtext::install(&win);
        crate::ui::inview::pages(&win);
        crate::ui::release::watch(&win, &nav);
        // With notifications on, closing the window keeps the checks running in the background.
        win.connect_close_request(|w| {
            if crate::notify::keeps_running() {
                w.set_visible(false);
                crate::ui::lock::on_background();
                gtk::glib::Propagation::Stop
            } else {
                gtk::glib::Propagation::Proceed
            }
        });
        win.connect_is_active_notify(|w| {
            if w.is_active() {
                crate::ui::lock::on_foreground();
            } else {
                crate::ui::lock::on_background();
            }
        });
        let this = Self(Rc::new(Inner { win, nav, toasts, overlay, tabs: RefCell::new(None) }));
        CURRENT.with(|c| c.replace(Some(this.clone())));
        this
    }

    pub fn current() -> Option<Window> {
        CURRENT.with(|c| c.borrow().clone())
    }
    pub fn present(&self) {
        // Locked before it's on the screen again, not once it is.
        crate::ui::lock::before_showing();
        self.0.win.present();
    }
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.win
    }
    /// The layer over everything (the easter egg plays there).
    pub fn overlay(&self) -> &gtk::Overlay {
        &self.0.overlay
    }
    pub fn push(&self, p: &adw::NavigationPage) {
        // A selectable label never selects itself (and shows the keyboard's selection handles) on focus.
        if let Some(st) = gtk::Settings::default() {
            st.set_gtk_label_select_on_focus(false);
        }
        self.0.nav.push(p);
        // AdwNavigationView focuses the new page's first text field: that would pop up the keyboard,
        // which Android doesn't do. Tapping the field still does.
        let page = p.downgrade();
        gtk::glib::idle_add_local_once(move || {
            if let Some(r) = page.upgrade().and_then(|p| p.root())
                && r.downcast_ref::<adw::ApplicationWindow>().is_none_or(|w| w.visible_dialog().is_none())
                && r.focus().is_some_and(|f| f.is::<gtk::Text>() || f.is::<gtk::Label>() || f.is::<gtk::TextView>())
            {
                r.set_focus(None::<&gtk::Widget>);
            }
        });
    }
    pub fn nav(&self) -> &adw::NavigationView {
        &self.0.nav
    }
    pub fn pop(&self) {
        self.0.nav.pop();
    }
    /// Messages sit above the floating tab bar while the tabs show, not on it.
    fn lift_toasts(&self) {
        if self.0.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == "home") {
            self.0.toasts.add_css_class("above-bar");
        } else {
            self.0.toasts.remove_css_class("above-bar");
        }
    }
    pub fn toast(&self, t: &str) {
        let text = t.to_string();
        let win = self.0.win.clone();
        self.lift_toasts();
        crate::ui::says::say(&self.0.win, &self.0.toasts, move || {
            // A long text wraps instead of being cut off at the edge of the message.
            let toast = adw::Toast::new("");
            // No more characters a line than there is room for beside the close button, in a narrow window or with
            // large text, or the message is measured too low for its lines and the first and last line are cut off.
            let label = gtk::Label::builder().label(&text).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).build();
            let m = label.pango_context().metrics(None, None);
            let letter = m.approximate_char_width().max(m.approximate_digit_width()).max(1) as f64 / gtk::pango::SCALE as f64;
            let room = match win.width() {
                0 => 360,
                w => w,
            } - 136;
            let chars = ((room as f64 / letter) as i32).clamp(8, 30);
            label.set_wrap(text.chars().count() as i32 > chars);
            label.set_max_width_chars(chars);
            toast.set_custom_title(Some(&label));
            toast.set_timeout(if text.chars().count() > 90 { 8 } else { 4 });
            toast
        });
    }
    pub fn set_tabs(&self, s: Option<adw::ViewStack>) {
        self.0.tabs.replace(s);
    }
    /// Shows a main tab ("movies", "series", "calendar", "activity", "more"), closing pushed screens.
    pub fn select_tab(&self, name: &str) {
        self.0.nav.pop_to_tag("home");
        let s = self.0.tabs.borrow().clone();
        if let Some(s) = &s {
            s.set_visible_child_name(name);
        }
    }

    /// Builds the main screen (and the lock screen over it when the app lock is on).
    pub fn start(&self) {
        let me = self.clone();
        crate::saved::on_failure(move || {
            let now = me.0.win.is_visible() && !crate::ui::cover::shown(&me.0.win) && (!crate::data::lock::enabled() || crate::data::lock::is_open());
            if now {
                me.toast(crate::i18n::t("This couldn't be saved. Is this phone's storage full?"));
            }
            now
        });
        // For testing on a device: ARRCTRL_IMPORT=servers.json adds the servers in it (the import format).
        if let Some(text) = crate::hook!("ARRCTRL_IMPORT").ok().and_then(|f| std::fs::read_to_string(f).ok()) {
            let list: Vec<_> = crate::data::import_format::parse(&text).unwrap_or_default().into_iter().filter_map(|e| match e {
                crate::data::import_format::Entry::Ok(s) => Some(s),
                _ => None,
            }).collect();
            if let Err(e) = crate::data::servers::import(list) {
                tracing::warn!("import failed: {e}");
            }
        }
        self.0.nav.replace(&[crate::ui::home::page(self)]);
        crate::ui::status::refresh();
        if crate::data::lock::enabled() && !crate::data::lock::is_open() {
            crate::ui::lock::lock_screen(self);
        }
        tell_unreadable(self.widget());
        crate::saved::later();
    }
}

/// Says once what of the app's own files couldn't be read.
pub fn tell_unreadable(win: &impl IsA<gtk::Widget>) {
    // Behind the app lock the note stays where it is: unlocking calls this again.
    if win.as_ref().downcast_ref::<adw::ApplicationWindow>().is_some_and(crate::ui::cover::shown) {
        return;
    }
    crate::ui::unreadable::tell(win, &[
        (crate::data::servers::path(), t("Servers: some may be missing. Add them again.")),
        (crate::data::prefs::path(), t("Settings: some are back to what they were at the start. Check them.")),
        (crate::data::recent_paths::path(), t("Recent folders for torrents: some may be missing.")),
        (crate::notify::seen_path(), t("Notifications: something that happened may not have been shown.")),
        (crate::data::lock::lost_file(), t("App lock: what it saved was damaged, so the lock is off now. Set a PIN again, and sign in again where the app asks for it.")),
    ]);
}
