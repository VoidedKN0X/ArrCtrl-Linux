// SPDX-License-Identifier: GPL-3.0-only
//! Movies, Series, Calendar, Activity and More on the floating tab bar; the profile picture at the
//! top right opens You (AppRoot.kt, CtrlTopBar).

use adw::prelude::*;

use crate::i18n::t;
use crate::ui::window::Window;

/// The profile picture, top right on every main screen; a small accent square once a server answered.
fn avatar(win: &Window) -> gtk::Widget {
    let b = gtk::Button::builder().icon_name("avatar-default-symbolic").tooltip_text(t("You")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    b.connect_clicked(move |_| crate::ui::you::open(&w));
    let o = gtk::Overlay::new();
    o.set_child(Some(&b));
    let badge = gtk::Box::builder().css_classes(["avatar-badge"]).halign(gtk::Align::End).valign(gtk::Align::End).can_target(false).build();
    badge.set_visible(crate::ui::status::any_connected());
    o.add_overlay(&badge);
    let b2 = badge.clone();
    crate::ui::status::watch(&badge, move || b2.set_visible(crate::ui::status::any_connected()));
    o.upcast()
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let stack = adw::ViewStack::new();
    let tabs: [(&str, &str, &str); 5] = [
        ("movies", t("Movies"), "video-x-generic-symbolic"),
        ("series", t("Series"), "tv-symbolic"),
        ("calendar", t("Calendar"), "x-office-calendar-symbolic"),
        ("activity", t("Activity"), "folder-download-symbolic"),
        ("more", t("More"), "view-app-grid-symbolic"),
    ];
    let mut headers = vec![];
    for (name, title, icon) in tabs {
        let h = adw::HeaderBar::new();
        h.set_show_title(false);
        let mark = gtk::Label::builder().label("ArrCtrl").css_classes(["ctrl-wordmark"]).build();
        h.pack_start(&mark);
        h.pack_end(&avatar(win));
        let content = match name {
            "movies" => crate::ui::movies::tab(win, &h),
            "series" => crate::ui::series::tab(win, &h),
            "calendar" => crate::ui::calendar::tab(win, &h),
            "activity" => crate::ui::activity::tab(win, &h),
            _ => crate::ui::more::tab(win, &h),
        };
        let tv = adw::ToolbarView::new();
        tv.add_top_bar(&h);
        tv.set_content(Some(&content));
        stack.add_titled_with_icon(&tv, Some(name), title, icon);
        headers.push(h);
    }
    let switcher = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Narrow).build();
    // Long tab names (Dutch "Activiteit", German "Aktivität") must not make the bar wider than
    // the phone: let the labels shorten with "…" when there's no room.
    fn ellipsize_labels(w: &gtk::Widget) {
        if let Some(l) = w.downcast_ref::<gtk::Label>() {
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            ellipsize_labels(&ch);
            c = ch.next_sibling();
        }
    }
    ellipsize_labels(switcher.upcast_ref());
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    bar.append(&switcher);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    overlay.add_overlay(&bar);
    // Tablets and foldables: the tabs move to the header, the floating bar goes.
    let wide = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MinWidth, 700.0, adw::LengthUnit::Sp));
    wide.add_setter(&bar, "visible", Some(&false.to_value()));
    for h in &headers {
        let top = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).visible(false).build();
        h.set_title_widget(Some(&top));
        h.set_show_title(true);
        wide.add_setter(&top, "visible", Some(&true.to_value()));
    }
    win.widget().add_breakpoint(wide);
    win.set_tabs(Some(stack.clone()));
    // For checking screens on a device: ARRCTRL_TAB=series, ARRCTRL_PAGE=you|settings|…
    if let Ok(t) = std::env::var("ARRCTRL_TAB") {
        stack.set_visible_child_name(&t);
    }
    if let Ok(p) = std::env::var("ARRCTRL_PAGE") {
        let w = win.clone();
        gtk::glib::idle_add_local_once(move || crate::ui::open_target(&w, &p));
    }
    adw::NavigationPage::builder().title("ArrCtrl").tag("home").child(&overlay).build()
}
