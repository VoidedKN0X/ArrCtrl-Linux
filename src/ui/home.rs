// SPDX-License-Identifier: GPL-3.0-only
//! Movies, Series, Calendar, Activity and More on the floating tab bar; the profile picture at the
//! top right opens You (AppRoot.kt, CtrlTopBar, CtrlBottomBar).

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

/// The floating tab bar (CtrlBottomBar): a pill only as wide as its tabs, centred, in the see-through
/// bar tone with a thin edge and a soft shadow. The selected tab is a soft pill of a deeper accent tone
/// with its icon and name; the others show just their icon.
fn tab_bar(stack: &adw::ViewStack, tabs: &[(&'static str, &'static str, &'static str)]) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    let mut parts: Vec<(&'static str, gtk::Button, gtk::Label)> = vec![];
    for (name, title, icon_name) in tabs {
        let img = gtk::Image::from_icon_name(icon_name);
        // Long names (Dutch "Activiteit", German "Aktivität") shorten with "…" before the bar gets
        // wider than the phone.
        let label = gtk::Label::builder().label(*title).css_classes(["ctrl-tab-label"]).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(10).build();
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inner.set_halign(gtk::Align::Center);
        inner.append(&img);
        inner.append(&label);
        let b = gtk::Button::builder().child(&inner).css_classes(["ctrl-tab"]).tooltip_text(*title).build();
        b.update_property(&[gtk::accessible::Property::Label(title)]);
        let (st, n) = (stack.clone(), *name);
        b.connect_clicked(move |_| {
            if st.visible_child_name().as_deref() != Some(n) {
                crate::ui::util::haptic("button-pressed");
            }
            st.set_visible_child_name(n);
        });
        bar.append(&b);
        parts.push((name, b, label));
    }
    let update = move |st: &adw::ViewStack| {
        let cur = st.visible_child_name();
        for (name, b, label) in &parts {
            let sel = cur.as_deref() == Some(*name);
            if sel {
                b.add_css_class("selected");
            } else {
                b.remove_css_class("selected");
            }
            label.set_visible(sel);
            b.set_has_tooltip(!sel);
        }
    };
    update(stack);
    stack.connect_visible_child_name_notify(update);
    bar
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let stack = adw::ViewStack::new();
    let tabs: [(&'static str, &'static str, &'static str); 5] = [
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
        h.add_css_class("ctrl-topbar");
        // CtrlWordmark: the app's name, titleSmall in the muted tone.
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
    let bar = tab_bar(&stack, &tabs);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    // The bar floats over the page with the page blurred behind it (blurbar.rs), like Android's Haze.
    stack.add_css_class("blur-source");
    let bar_blur = crate::ui::blurbar::BlurBar::new(&bar, &stack, 999.0, false);
    bar_blur.set_halign(gtk::Align::Center);
    bar_blur.set_valign(gtk::Align::End);
    overlay.add_overlay(&bar_blur);
    // Tablets and foldables: the tabs move to the header, the floating bar goes.
    let wide = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MinWidth, 700.0, adw::LengthUnit::Sp));
    wide.add_setter(&bar_blur, "visible", Some(&false.to_value()));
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
    if let Some(secs) = std::env::var("ARRCTRL_TEST_FRAMES").ok().and_then(|v| v.parse::<u32>().ok()) {
        let st = stack.clone();
        gtk::glib::timeout_add_seconds_local_once(secs, move || frame_test(st.upcast_ref()));
    }
    adw::NavigationPage::builder().title("ArrCtrl").tag("home").child(&overlay).build()
}

/// Scrolls the first long list under `root` for 4 s, one step a frame (as a fling does), and prints
/// the frame times, with or without blur (CTRL_BLUR=0). Test hook: ARRCTRL_TEST_FRAMES=<seconds>.
fn frame_test(root: &gtk::Widget) {
    fn find(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
        if let Some(sw) = w.downcast_ref::<gtk::ScrolledWindow>() {
            let a = sw.vadjustment();
            if sw.is_mapped() && a.upper() > a.page_size() + 10.0 {
                return Some(sw.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(s) = find(&ch) {
                return Some(s);
            }
            c = ch.next_sibling();
        }
        None
    }
    let Some(sw) = find(root) else {
        eprintln!("TEST frames: no list to scroll");
        return;
    };
    let Some(clock) = sw.frame_clock() else { return };
    let times = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i64>::new()));
    let start = clock.frame_time();
    let t2 = times.clone();
    let handler = clock.connect_after_paint(move |c| t2.borrow_mut().push(c.frame_time()));
    let handler = std::rc::Rc::new(std::cell::RefCell::new(Some(handler)));
    let c2 = clock.clone();
    sw.add_tick_callback(move |sw, c| {
        let a = sw.vadjustment();
        let elapsed = (c.frame_time() - start) as f64 / 1_000_000.0;
        // Down and back up at about 1500 px/s (a brisk fling).
        let span = (a.upper() - a.page_size()).max(1.0);
        let pos = (elapsed * 1500.0) % (2.0 * span);
        a.set_value(if pos > span { 2.0 * span - pos } else { pos });
        if elapsed < 4.0 {
            return gtk::glib::ControlFlow::Continue;
        }
        if let Some(h) = handler.borrow_mut().take() {
            c2.disconnect(h);
        }
        let t = times.borrow();
        let mut d: Vec<f64> = t.windows(2).map(|w| (w[1] - w[0]) as f64 / 1000.0).collect();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if d.is_empty() {
            eprintln!("TEST frames: none");
        } else {
            let n = d.len();
            let mean = d.iter().sum::<f64>() / n as f64;
            eprintln!(
                "TEST frames: blur={} radius={} frames={} mean={:.1}ms median={:.1}ms p95={:.1}ms max={:.1}ms fps={:.1} over16.7ms={} over33ms={}",
                crate::ui::blurbar::enabled(),
                std::env::var("CTRL_BLUR_RADIUS").unwrap_or_else(|_| crate::ui::blurbar::RADIUS.to_string()),
                n + 1,
                mean,
                d[n / 2],
                d[(n * 95 / 100).min(n - 1)],
                d[n - 1],
                1000.0 / mean,
                d.iter().filter(|x| **x > 17.5).count(),
                d.iter().filter(|x| **x > 34.0).count()
            );
        }
        gtk::glib::ControlFlow::Break
    });
}
