// SPDX-License-Identifier: GPL-3.0-only
//! Posters, backdrops and covers, always through your own server (never straight from TMDB,
//! TheTVDB, MusicBrainz or fanart.tv), with its API key and pinned certificate. Kept in memory
//! and in ~/.cache/arrctrl/images.

use std::cell::RefCell;
use std::collections::HashMap;

use adw::prelude::*;
use gtk::{gdk, glib};
use sha2::Digest;

use crate::api::Api;
use crate::data::servers::Server;
use crate::rt;

thread_local! {
    static MEMORY: RefCell<HashMap<String, gdk::Texture>> = RefCell::new(HashMap::new());
    static ORDER: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Decoded posters kept in memory (about 0.4 MB each at 250 px): enough for a screenful and back.
const MEMORY_MAX: usize = 100;

fn cache_dir() -> std::path::PathBuf {
    glib::user_cache_dir().join("arrctrl").join("images")
}

fn cache_file(url: &str) -> std::path::PathBuf {
    cache_dir().join(hex::encode(sha2::Sha256::digest(url.as_bytes())))
}

/// Whole or not at all: a picture that was cut off (a full phone, or the app ended) would be shown like that for days.
fn keep(file: &std::path::Path, bytes: &[u8]) {
    static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let beside = file.with_extension(format!("part{}", NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    if std::fs::write(&beside, bytes).and_then(|()| std::fs::rename(&beside, file)).is_err() {
        let _ = std::fs::remove_file(&beside);
    }
}

fn remember(url: &str, tex: &gdk::Texture) {
    let known = MEMORY.with(|m| m.borrow_mut().insert(url.to_string(), tex.clone()).is_some());
    ORDER.with(|o| {
        let mut o = o.borrow_mut();
        if known {
            // Loaded twice at once: once in the order is enough.
            o.retain(|u| u != url);
        }
        o.push(url.to_string());
        if o.len() > MEMORY_MAX {
            let old = o.remove(0);
            MEMORY.with(|m| m.borrow_mut().remove(&old));
        }
    });
}

/// Loads `path` (an API path like "/mediacover/12/poster-250.jpg", or a full URL on the server) into `pic`.
pub fn load(pic: &gtk::Picture, server: &Server, path: &str) {
    let api = Api::new(server);
    let url = api.url(path);
    // The picture may be reused for another item before this one arrives (recycled list rows).
    unsafe { pic.set_data("arrctrl-url", url.clone()) };
    if let Some(t) = MEMORY.with(|m| m.borrow().get(&url).cloned()) {
        pic.set_paintable(Some(&t));
        return;
    }
    let weak = pic.downgrade();
    // (Only when it comes near the screen, and still wanted then.)
    let (w2, u2) = (pic.downgrade(), url.clone());
    let wanted = move || w2.upgrade().is_some_and(|p| unsafe { p.data::<String>("arrctrl-url").is_some_and(|u| *u.as_ref() == u2) });
    crate::ui::near::when_near(pic, wanted, move || {
        rt::spawn_local(async move {
            let file = cache_file(&url);
            let u2 = url.clone();
            let bytes = rt::run(async move {
                // A cached copy younger than a week is used as is.
                if let Ok(meta) = std::fs::metadata(&file) {
                    if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age.as_secs() < 7 * 86_400) {
                        if let Ok(b) = std::fs::read(&file) {
                            return Some(b);
                        }
                    }
                }
                // At most 6 downloads at a time, however fast a long grid scrolls.
                static GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(6);
                let _turn = GATE.acquire().await.ok()?;
                let b = api.get_bytes(&u2).await.ok()?;
                let _ = std::fs::create_dir_all(cache_dir());
                keep(&file, &b);
                Some(b)
            })
            .await;
            let Some(bytes) = bytes.filter(|b| crate::picsize::opens(b, crate::picsize::SENT)) else { return };
            let Ok(tex) = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)) else { return };
            remember(&url, &tex);
            if let Some(p) = weak.upgrade() {
                let current = unsafe { p.data::<String>("arrctrl-url").map(|u| u.as_ref().clone()) };
                if current.as_deref() == Some(url.as_str()) {
                    p.set_paintable(Some(&tex));
                }
            }
        });
    });
}

/// A poster-sized picture (2:3) that fills in when loaded. `css`: "poster" or "poster-small".
pub fn poster(server: &Server, path: &str, width: i32, css: &str) -> gtk::Picture {
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).css_classes([css]).overflow(gtk::Overflow::Hidden).build();
    pic.set_size_request(width, width * 3 / 2);
    load(&pic, server, path);
    pic
}

/// The room of a poster in a grid: the picture lies over it and can't make a tile higher than the ones beside it, whose
/// titles have more lines.
pub fn poster_room(width: i32) -> gtk::Box {
    let space = gtk::Box::new(gtk::Orientation::Vertical, 0);
    space.set_size_request(width, width * 3 / 2);
    space
}

/// A poster exactly `width` wide (2:3), whatever the picture's own size: a header box hands a plain
/// picture its natural width (the image's), which made the series page's poster larger than 110 px.
pub fn poster_fixed(server: &Server, path: &str, width: i32) -> gtk::Overlay {
    let frame = gtk::Overlay::new();
    let space = gtk::Box::new(gtk::Orientation::Vertical, 0);
    space.set_size_request(width, width * 3 / 2);
    frame.set_child(Some(&space));
    frame.add_overlay(&poster(server, path, width, "poster"));
    frame.set_halign(gtk::Align::Start);
    frame
}

/// A wide backdrop picture.
pub fn backdrop(server: &Server, path: &str, height: i32) -> gtk::Picture {
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).css_classes(["backdrop"]).overflow(gtk::Overflow::Hidden).hexpand(true).build();
    pic.set_size_request(-1, height);
    load(&pic, server, path);
    pic
}

/// A backdrop that fades into the page at the bottom, as on Android's detail pages.
pub fn backdrop_faded(server: &Server, path: &str, height: i32) -> gtk::Overlay {
    let o = gtk::Overlay::new();
    o.set_child(Some(&backdrop(server, path, height)));
    let fade = gtk::Box::builder().css_classes(["backdrop-fade"]).can_target(false).build();
    o.add_overlay(&fade);
    o
}

/// The header under a detail page's backdrop: poster and facts side by side, bottom-aligned, with the
/// page gutter, as on Android.
pub fn detail_head() -> gtk::Box {
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    head.set_margin_start(20);
    head.set_margin_end(20);
    head
}

/// Clears the disk cache (Forgot PIN, removed servers).
pub fn clear_cache() {
    let _ = std::fs::remove_dir_all(cache_dir());
    MEMORY.with(|m| m.borrow_mut().clear());
}
