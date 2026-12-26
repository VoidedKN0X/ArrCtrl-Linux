// SPDX-License-Identifier: GPL-3.0-only
//! The Ctrl easter egg (EasterEgg.kt): hold a tab's title for a moment and ArrCtrl says "Arr, matey!"
//! with a burst of confetti. It plays over the whole screen and goes away by itself (2.8 s, fading out
//! from 2.2 s). It never changes anything.

use std::f64::consts::PI;

use adw::prelude::*;
use gtk::glib;

use crate::i18n::t;
use crate::theme::Rgb;
use crate::ui::window::Window;

/// One piece of confetti: speed, colour, angle, turning speed and size (EasterEgg.kt Bit).
struct Bit {
    vx: f64,
    vy: f64,
    color: Rgb,
    spin: f64,
    turn: f64,
    size: f64,
}

/// A small seeded random generator (no extra crate for a few numbers).
struct Rand(u64);

impl Rand {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub fn pirate() {
    let Some(win) = Window::current() else { return };
    crate::ui::util::haptic(crate::haptic::FIRM);
    let pal = crate::theme::palette();
    // The accent, the second hue, a warm yellow, white and a soft red, as on Android.
    let colors = [pal.primary, pal.tertiary, Rgb(1.0, 0.835, 0.31), Rgb(1.0, 1.0, 1.0), Rgb(1.0, 0.54, 0.5)];
    let mut r = Rand(glib::monotonic_time() as u64 | 1);
    // Android's numbers are in screen pixels (about 2.75 per dp on a phone); these are logical pixels.
    let k = 1.0 / 2.75;
    let bits: Vec<Bit> = (0..90)
        .map(|_| {
            let a = -PI / 2.0 + (r.next() - 0.5) * 2.2;
            let v = (900.0 + r.next() * 900.0) * k;
            let color = colors[(r.next() * colors.len() as f64) as usize % colors.len()];
            Bit { vx: a.cos() * v, vy: a.sin() * v, color, spin: r.next() * 360.0, turn: (r.next() - 0.5) * 720.0, size: (6.0 + r.next() * 8.0) * k * 1.4 }
        })
        .collect();
    let area = gtk::DrawingArea::builder().hexpand(true).vexpand(true).can_target(false).build();
    let start = glib::monotonic_time();
    area.set_draw_func(move |_, cr, w, h| {
        let t = (glib::monotonic_time() - start) as f64 / 1_000_000.0;
        // A burst from a little above the middle, falling back down.
        let (ox, oy) = (w as f64 / 2.0, h as f64 * 0.38);
        for b in &bits {
            let x = ox + b.vx * t;
            let y = oy + b.vy * t + 1500.0 * k * t * t;
            cr.save().ok();
            cr.translate(x, y);
            cr.rotate((b.spin + b.turn * t).to_radians());
            cr.set_source_rgb(b.color.0 as f64, b.color.1 as f64, b.color.2 as f64);
            cr.rectangle(-b.size / 2.0, -b.size / 4.0, b.size, b.size / 2.0);
            let _ = cr.fill();
            cr.restore().ok();
        }
    });
    // The line in a bubble (the accent container tone) at the top, dropping in with a little bounce.
    let bubble = gtk::Label::builder().label(t("Arr, matey! 🏴‍☠️")).css_classes(["egg"]).halign(gtk::Align::Center).valign(gtk::Align::Start).margin_top(18).can_target(false).build();
    let layer = gtk::Overlay::new();
    layer.set_can_target(false);
    layer.set_child(Some(&area));
    layer.add_overlay(&bubble);
    win.overlay().add_overlay(&layer);
    let (a2, l2, b2) = (area.clone(), layer.clone(), bubble.clone());
    area.add_tick_callback(move |_, _| {
        let s = (glib::monotonic_time() - start) as f64 / 1_000_000.0;
        a2.queue_draw();
        // A damped spring (dampingRatio 0.45): a quick overshoot that settles.
        let off = -24.0 * (-s * 9.0).exp() * (s * 22.0).cos();
        b2.set_margin_top((18.0 + off).max(0.0) as i32);
        l2.set_opacity(if s > 2.2 { (1.0 - (s - 2.2) / 0.5).max(0.0) } else { 1.0 });
        if s > 2.8 {
            if let Some(o) = l2.parent().and_downcast::<gtk::Overlay>() {
                o.remove_overlay(&l2);
            }
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}
