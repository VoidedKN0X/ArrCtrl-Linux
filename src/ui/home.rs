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
        // Long names (Dutch "Activiteit", German "Aktivität") get smaller letters before the bar gets wider than the phone.
        let label = gtk::Label::builder().label(*title).css_classes(["ctrl-tab-label"]).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        inner.set_halign(gtk::Align::Center);
        inner.append(&img);
        inner.append(&label);
        let b = gtk::Button::builder().child(&inner).css_classes(["ctrl-tab"]).tooltip_text(*title).build();
        b.update_property(&[gtk::accessible::Property::Label(title)]);
        let (st, n) = (stack.clone(), *name);
        b.connect_clicked(move |_| {
            if st.visible_child_name().as_deref() != Some(n) {
                crate::ui::util::haptic(crate::haptic::TOUCH);
            } else if let Some(page) = st.visible_child() {
                // The tab you are on: back to the top of its list.
                to_top(&page);
            }
            st.set_visible_child_name(n);
        });
        bar.append(&b);
        crate::ui::widgets::tab_fits(&bar, &label);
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
    stack.set_vhomogeneous(false);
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
    let bar_blur = crate::ui::blurbar::BlurBar::new(&bar, &stack, 999.0, false);
    bar_blur.set_halign(gtk::Align::Center);
    bar_blur.set_valign(gtk::Align::End);
    // The open tab's list scrolls under the bar: the bar follows it with the blur it has and blurs
    // again when it stops (blurbar v5 tracker), instead of a GPU round trip every frame.
    {
        let st = stack.clone();
        let cache: std::cell::RefCell<Option<(String, gtk::glib::WeakRef<gtk::ScrolledWindow>)>> = Default::default();
        bar_blur.set_tracker(move || {
            let name = st.visible_child_name()?.to_string();
            let known = cache.borrow().as_ref().filter(|(n, _)| *n == name).and_then(|(_, w)| w.upgrade()).filter(|sw| sw.is_mapped());
            let sw = match known {
                Some(sw) => sw,
                None => {
                    let sw = vertical_scroller(&st.visible_child()?)?;
                    cache.replace(Some((name.clone(), sw.downgrade())));
                    sw
                }
            };
            let key = name.bytes().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64));
            Some((0.0, -sw.vadjustment().value(), key))
        });
    }
    overlay.add_overlay(&bar_blur);
    crate::ui::room::bar(win.widget(), &bar_blur);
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
    if let Ok(t) = crate::hook!("ARRCTRL_TAB") {
        stack.set_visible_child_name(&t);
    }
    if let Ok(p) = crate::hook!("ARRCTRL_PAGE") {
        // (Several, with commas: one every 5 s.)
        for (i, p) in p.split(',').enumerate() {
            let (w, p) = (win.clone(), p.to_string());
            // "movie/3", "series/1", "artist/1": on the first server of that kind (test builds).
            #[cfg(feature = "testhooks")]
            let p = soak_target(&p);
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(600 + 5000 * i as u64), move || crate::ui::open_target(&w, &p));
        }
    }
    // ARRCTRL_TEST_SOAK=<secs> (testhooks builds): every few seconds the next tab or screen, for long runs.
    #[cfg(feature = "testhooks")]
    {
        use crate::ui::soak::Step;
        let mut steps: Vec<Step> = vec![];
        for tab in ["movies", "series", "calendar", "activity", "more"] {
            let s = stack.clone();
            steps.push((tab, std::rc::Rc::new(move || s.set_visible_child_name(tab))));
        }
        for p in ["you", "settings", "notifications", "health", "wanted", "stats", "profiles", "maintenance", "music", "prowlarr", "import", "movie/3", "series/1", "artist/1"] {
            let w = win.clone();
            steps.push((p, std::rc::Rc::new(move || crate::ui::open_target(&w, &soak_target(p)))));
        }
        crate::ui::soak::start(win.widget(), "ARRCTRL_TEST_SOAK", "ARRCTRL_TEST_FONT", steps);
    }
    // ARRCTRL_TEST_FRAMES=12 (testhooks builds): after 12 s, scrolls the open tab's list for 4 s and prints
    // the frame times.
    #[cfg(feature = "testhooks")]
    crate::ui::frametest::schedule(&stack, "ARRCTRL_TEST_FRAMES");
    no_text_focus(&stack);
    adw::NavigationPage::builder().title("ArrCtrl").tag("home").child(&overlay).build()
}

/// Opening a tab, or the window, never puts the cursor in a search field (that would pop up the
/// keyboard), as on Android; tapping the field does.
fn no_text_focus(stack: &adw::ViewStack) {
    fn clear(w: &impl IsA<gtk::Widget>) {
        if let Some(r) = w.root()
            && r.focus().is_some_and(|f| f.is::<gtk::Text>())
        {
            r.set_focus(None::<&gtk::Widget>);
        }
    }
    stack.connect_visible_child_name_notify(clear);
    stack.connect_map(|s| {
        let w = s.downgrade();
        gtk::glib::idle_add_local_once(move || {
            if let Some(s) = w.upgrade() {
                clear(&s);
            }
        });
    });
}

/// Test builds: "movie/3" and "series/1" on the first Radarr or Sonarr server.
#[cfg(feature = "testhooks")]
fn soak_target(p: &str) -> String {
    use crate::data::servers::ServiceType;
    let kind = match p.split('/').next() {
        Some("movie") => ServiceType::Radarr,
        Some("series") => ServiceType::Sonarr,
        Some("artist") => ServiceType::Lidarr,
        Some("torrent") => ServiceType::Qbittorrent,
        _ => return p.to_string(),
    };
    let id = crate::data::servers::all().into_iter().find(|s| s.kind == kind).map(|s| s.id).unwrap_or_default();
    let (what, n) = p.split_once('/').unwrap_or((p, ""));
    format!("{what}/{id}/{n}")
}

/// The first list on screen that scrolls up and down in `w`.
fn vertical_scroller(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
    if let Some(sw) = w.downcast_ref::<gtk::ScrolledWindow>() {
        if sw.is_mapped() && sw.vscrollbar_policy() != gtk::PolicyType::Never {
            return Some(sw.clone());
        }
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        if ch.is_mapped() {
            if let Some(sw) = vertical_scroller(&ch) {
                return Some(sw);
            }
        }
        c = ch.next_sibling();
    }
    None
}

/// Scrolls the tab's main list back to its top (a tap on the tab that is already open): the first
/// scrolled list on screen under `page` that isn't at its top. Animated over a quarter of a second;
/// at once when animations are off or the way is long. At the top already: nothing happens.
fn to_top(page: &gtk::Widget) {
    use adw::prelude::*;
    let mut queue = std::collections::VecDeque::from([page.clone()]);
    while let Some(w) = queue.pop_front() {
        if !w.is_mapped() {
            continue;
        }
        if let Some(sc) = w.downcast_ref::<gtk::ScrolledWindow>() {
            let adj = sc.vadjustment();
            let from = adj.value();
            if from > adj.lower() {
                let animate = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations()) && from - adj.lower() < 20.0 * adj.page_size().max(1.0);
                if animate {
                    let (a2, to) = (adj.clone(), adj.lower());
                    let target = adw::CallbackAnimationTarget::new(move |v| a2.set_value(v));
                    adw::TimedAnimation::builder().widget(sc).value_from(from).value_to(to).duration(250).easing(adw::Easing::EaseOutCubic).target(&target).build().play();
                } else {
                    adj.set_value(adj.lower());
                }
                return;
            }
        }
        let mut c = w.first_child();
        while let Some(x) = c {
            c = x.next_sibling();
            queue.push_back(x);
        }
    }
}
