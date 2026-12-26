// SPDX-License-Identifier: GPL-3.0-only
//! The Pulse hero (Pulse.kt PulseRingHero, CtrlHeroRing): one ring showing a fraction in the accent,
//! a sweep from the accent to a lighter tint and back over a soft glow, with a big number (and a
//! smaller unit) and a label inside, then a line and a quieter line under it. 236 by 236 with an 18
//! wide stroke; the lit part moves over 0.9 s.

use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;

use gtk::prelude::*;

use crate::theme::{self, Rgb};

const SIZE: i32 = 236;
const STROKE: f64 = 18.0;

#[derive(Clone)]
pub struct RingHero {
    pub root: gtk::Box,
    area: gtk::DrawingArea,
    shown: Rc<Cell<f64>>,
    target: Rc<Cell<f64>>,
    value: gtk::Label,
    unit: gtk::Label,
    label: gtk::Label,
    line: gtk::Label,
    sub: gtk::Label,
}

impl RingHero {
    pub fn new() -> RingHero {
        let area = gtk::DrawingArea::builder().content_width(SIZE).content_height(SIZE).halign(gtk::Align::Center).build();
        let shown = Rc::new(Cell::new(0.0f64));
        let sh = shown.clone();
        let sg = shown.clone();
        area.set_draw_func(move |_, cr, w, h| draw(cr, w, h, sh.get()));
        // The ring is drawn in the palette's colours: draw it again when they change.
        let weak = area.downgrade();
        theme::on_change(move || {
            if let Some(a) = weak.upgrade() {
                a.queue_draw();
            }
        });
        let value = gtk::Label::builder().css_classes(["ring-number"]).build();
        let unit = gtk::Label::builder().css_classes(["ring-unit"]).valign(gtk::Align::End).build();
        let num = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        num.set_halign(gtk::Align::Center);
        num.append(&value);
        num.append(&unit);
        let label = gtk::Label::builder().css_classes(["ring-label"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).lines(2).max_width_chars(14).build();
        let inner = gtk::Box::new(gtk::Orientation::Vertical, 0);
        inner.set_halign(gtk::Align::Center);
        inner.set_valign(gtk::Align::Center);
        inner.append(&num);
        inner.append(&label);
        let o = gtk::Overlay::new();
        o.set_halign(gtk::Align::Center);
        // The glow (CtrlHeroRing): the lit arc at 55% (35% in light mode) under the ring, blurred 14 like
        // Compose's blur(14.dp) (glow.rs).
        let glow = crate::ui::glow::Glow::new(&crate::ui::flat::Flat::new(&area), 14.0, move |cr, w, h| {
            let sweep = sg.get() * std::f64::consts::TAU;
            if sweep <= 0.0 {
                return;
            }
            let pal = crate::theme::palette();
            let c = pal.accent;
            let stroke = STROKE as f64;
            let r = w.min(h) as f64 / 2.0 - (stroke / 2.0 + 8.0);
            let start = -std::f64::consts::FRAC_PI_2;
            cr.set_source_rgba(c.0 as f64, c.1 as f64, c.2 as f64, if pal.dark { 0.55 } else { 0.35 });
            cr.set_line_width(stroke);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.arc(w as f64 / 2.0, h as f64 / 2.0, r, start, start + sweep);
            let _ = cr.stroke();
        });
        o.set_child(Some(&glow));
        o.add_overlay(&inner);
        let line = gtk::Label::builder().css_classes(["ring-line"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).margin_top(14).build();
        let sub = gtk::Label::builder().css_classes(["ring-sub"]).wrap(true).justify(gtk::Justification::Center).build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("ring-hero");
        root.append(&o);
        root.append(&line);
        root.append(&sub);
        RingHero { root, area, shown, target: Rc::new(Cell::new(0.0)), value, unit, label, line, sub }
    }

    /// Shows `value` (with an optional `unit`) and `label` inside the ring, `line` and `sub` under it,
    /// and moves the lit part of the ring to `fraction` (0..1).
    pub fn set(&self, value: &str, unit: Option<&str>, label: &str, fraction: f64, line: Option<&str>, sub: Option<&str>) {
        self.value.set_label(value);
        // The number shrinks to fit inside the ring when it is long (autoSize 26..56).
        let n = value.chars().count();
        for (c, on) in [("long", n > 5 && n <= 7), ("longer", n > 7)] {
            if on {
                self.value.add_css_class(c);
            } else {
                self.value.remove_css_class(c);
            }
        }
        self.unit.set_label(unit.unwrap_or(""));
        self.unit.set_visible(unit.is_some());
        self.label.set_label(label);
        self.line.set_label(line.unwrap_or(""));
        self.line.set_visible(line.is_some());
        self.sub.set_label(sub.unwrap_or(""));
        self.sub.set_visible(sub.is_some());
        let to = fraction.clamp(0.0, 1.0);
        if (to - self.target.get()).abs() < 1e-6 {
            return;
        }
        self.target.set(to);
        // tween(900): from where it is now to the new fraction.
        let (from, shown, area) = (self.shown.get(), self.shown.clone(), self.area.clone());
        let begin = std::time::Instant::now();
        self.area.add_tick_callback(move |_, _| {
            let p = (begin.elapsed().as_secs_f64() / 0.9).min(1.0);
            let eased = 1.0 - (1.0 - p).powi(3);
            shown.set(from + (to - from) * eased);
            area.queue_draw();
            if p >= 1.0 { gtk::glib::ControlFlow::Break } else { gtk::glib::ControlFlow::Continue }
        });
    }
}

fn draw(cr: &gtk::cairo::Context, w: i32, h: i32, frac: f64) {
    let pal = theme::palette();
    let size = w.min(h) as f64;
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let r = size / 2.0 - (STROKE / 2.0 + 8.0);
    let set = |c: Rgb, a: f64| cr.set_source_rgba(c.0 as f64, c.1 as f64, c.2 as f64, a);
    set(pal.ring_track, 1.0);
    cr.set_line_width(STROKE);
    cr.arc(cx, cy, r, 0.0, TAU);
    let _ = cr.stroke();
    let sweep = frac * TAU;
    if sweep <= 0.0 {
        return;
    }
    let start = -FRAC_PI_2;
    // Drawn in short pieces so the colour runs along the ring: accent, lighter halfway round, accent.
    let light = pal.accent.lerp(Rgb(1.0, 1.0, 1.0), 0.45);
    cr.set_line_width(STROKE);
    let n = (frac * 120.0).ceil().max(1.0) as usize;
    for i in 0..n {
        let a0 = start + sweep * i as f64 / n as f64;
        let a1 = start + sweep * (i + 1) as f64 / n as f64;
        let pos = ((a0 + a1) / 2.0 - start) / TAU;
        let f = 1.0 - (pos * 2.0 - 1.0).abs();
        set(pal.accent.lerp(light, f as f32), 1.0);
        cr.set_line_cap(if i > 0 && i + 1 < n { gtk::cairo::LineCap::Butt } else { gtk::cairo::LineCap::Round });
        cr.arc(cx, cy, r, a0, a1 + 0.002);
        let _ = cr.stroke();
    }
}
