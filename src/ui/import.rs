// SPDX-License-Identifier: GPL-3.0-only
//! Import servers (ImportScreen.kt, QrScanDialog.kt): several servers at once from the ArrCtrl JSON
//! format, pasted or scanned from a QR code with the camera (read on the phone).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gst::prelude::*;
use gtk::{gdk, glib};

use crate::data::import_format::{self, Entry, Problem};
use crate::data::servers::{self, Server, ServiceType};
use crate::i18n::{f, p, t};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

pub fn open(win: &Window) {
    let body = widgets::column();
    let intro = widgets::text(t("Add several servers at once from a JSON block, pasted or scanned from a QR code. The format is in the README on GitHub."), &["dim-label"]);
    intro.set_margin_start(18);
    intro.set_margin_end(18);
    intro.set_margin_top(6);
    body.append(&intro);
    let buttons = gtk::Box::builder().spacing(12).margin_start(12).margin_end(12).margin_top(12).build();
    let scan = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name("camera-photo-symbolic").label(t("Scan QR")).build()).build();
    let paste = gtk::Button::builder().child(&adw::ButtonContent::builder().icon_name("edit-paste-symbolic").label(t("Paste")).build()).build();
    // (Each as wide as its words need: equal widths cut "QR scannen" short in large text.)
    for b in [&scan, &paste] {
        b.set_hexpand(true);
        buttons.append(b);
    }
    // (Upright at large text there is no room for both beside each other.)
    crate::ui::fit::when_sized(&buttons, |b, width| b.set_orientation(if widgets::large_text() && width < 600 { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }));
    body.append(&buttons);
    body.append(&widgets::label(t("Server settings (JSON)")).tap(|l| {
        l.add_css_class("group-title");
    }));
    let view = gtk::TextView::builder().monospace(true).wrap_mode(gtk::WrapMode::Char).top_margin(10).bottom_margin(10).left_margin(10).right_margin(10).input_hints(gtk::InputHints::NO_SPELLCHECK).build();
    view.add_css_class("card");
    let frame = gtk::ScrolledWindow::builder().child(&view).min_content_height(140).margin_start(12).margin_end(12).build();
    body.append(&frame);
    let error = widgets::text(t("Not valid ArrCtrl server settings"), &["error-text", "group-footer"]);
    error.set_visible(false);
    body.append(&error);
    let preview = Group::new(Some(t("Found")));
    preview.set_visible(false);
    body.append(&preview.root);
    let add = gtk::Button::builder().label(t("Nothing to add")).css_classes(["suggested-action"]).sensitive(false).margin_start(12).margin_end(12).margin_top(12).build();
    body.append(&add);
    let help = widgets::text(t("A server already saved with the same service and address is updated instead of added twice. Servers aren't tested during import; the Servers list checks them right after."), &["group-footer"]);
    body.append(&help);

    let ready: Rc<RefCell<Vec<Server>>> = Rc::new(RefCell::new(vec![]));
    let reparse = {
        let (view, error, preview, add, ready) = (view.clone(), error.clone(), preview.clone(), add.clone(), ready.clone());
        move || {
            let b = view.buffer();
            let text = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
            preview.clear();
            ready.borrow_mut().clear();
            let parsed = if text.trim().is_empty() { Some(vec![]) } else { import_format::parse(&text) };
            error.set_visible(parsed.is_none());
            let entries = parsed.unwrap_or_default();
            preview.set_visible(!entries.is_empty());
            let saved = servers::all();
            // Names left out get the service name, numbered when there's more than one.
            let mut counts: std::collections::HashMap<ServiceType, usize> = Default::default();
            for e in entries {
                match e {
                    Entry::Ok(mut s) => {
                        if s.name.trim().is_empty() {
                            let n = counts.get(&s.kind).copied().unwrap_or_else(|| saved.iter().filter(|x| x.kind == s.kind).count()) + 1;
                            counts.insert(s.kind, n);
                            s.name = if n == 1 { s.kind.label().into() } else { format!("{} {n}", s.kind.label()) };
                        }
                        let updates = saved.iter().any(|x| x.same_endpoint(&s));
                        let mut parts = vec![s.kind.label().to_string(), s.url.clone(), (if updates { t("updates the saved server") } else { t("new") }).to_string()];
                        if !s.is_encrypted() {
                            parts.push(t("Not encrypted (HTTP)").into());
                        }
                        if !s.cert_sha256.is_empty() {
                            parts.push(f("trusts certificate {a0}", &[("a0", &crate::api::tls::pretty(&s.cert_sha256))]));
                        }
                        preview.add(&widgets::row(&s.name, Some(&parts.join(" · ")), Some(s.kind.icon())));
                        ready.borrow_mut().push(s);
                    }
                    Entry::Bad(i, problem) => {
                        let why = match problem {
                            Problem::UnknownType(x) => f("Unknown service \"{a0}\"", &[("a0", &x)]),
                            Problem::BadUrl(x) => f("Not a valid address: {a0}", &[("a0", &x)]),
                            Problem::MissingKey => t("No API key").into(),
                            Problem::MissingLogin => t("No API key, or username and password").into(),
                        };
                        let r = widgets::row(&f("Server {a0}", &[("a0", &i)]), Some(&why), Some("dialog-error-symbolic"));
                        r.add_css_class("error-text");
                        preview.add(&r);
                    }
                }
            }
            let n = ready.borrow().len();
            add.set_sensitive(n > 0);
            add.set_label(&if n == 0 { t("Nothing to add").to_string() } else { p("Add {n} server", "Add {n} servers", n as i64, &[]) });
        }
    };
    {
        let r = reparse.clone();
        // The buffer isn't a widget (release.rs doesn't drop its handlers): drop them with the view.
        crate::ui::release::on_close(&view, { let b: gtk::glib::Object = view.buffer().upcast(); move || unsafe { gtk::glib::gobject_ffi::g_signal_handlers_destroy(b.as_ptr()) } });
        view.buffer().connect_changed(move |_| r());
    }
    {
        let (view, win) = (view.clone(), win.clone());
        paste.connect_clicked(move |_| {
            let view = view.clone();
            win.widget().clipboard().read_text_async(gtk::gio::Cancellable::NONE, move |r| {
                if let Ok(Some(text)) = r {
                    view.buffer().set_text(&text);
                }
            });
        });
    }
    {
        let (view, win) = (view.clone(), win.clone());
        scan.connect_clicked(move |_| {
            let view = view.clone();
            scan_qr(&win, move |code| view.buffer().set_text(&code));
        });
    }
    {
        let (ready, win) = (ready.clone(), win.clone());
        add.connect_clicked(move |_| match servers::import(ready.borrow().clone()) {
            Ok(()) => {
                crate::ui::status::refresh();
                win.pop();
            }
            Err(e) => win.toast(&crate::ui::util::humanize(&e)),
        });
    }
    let (page, _) = widgets::page(t("Import servers"), &widgets::scroll(&body));
    // The pasted settings hold API keys and passwords: forget them when the screen closes.
    let v2 = view.clone();
    page.connect_hidden(move |_| v2.buffer().set_text(""));
    win.push(&page);
    view.grab_focus();
}

trait Tap: Sized {
    fn tap(self, f: impl FnOnce(&Self)) -> Self {
        f(&self);
        self
    }
}
impl Tap for gtk::Label {}

/// Reads QR codes from 8-bit grey pixels.
fn decode(width: usize, height: usize, luma: &[u8]) -> Option<String> {
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| luma[y * width + x]);
    img.detect_grids().into_iter().find_map(|g| g.decode().ok().map(|(_, s)| s))
}

/// The camera, through GStreamer: libcamera first (phone cameras), then a plain V4L2 device.
fn camera_pipeline() -> Option<(gst::Pipeline, gst_app::AppSink)> {
    gst::init().ok()?;
    // In a test (ARRCTRL_TEST_CAMERA) only a made-up picture, never the camera.
    let sources: &[&str] = if crate::hook!("ARRCTRL_TEST_CAMERA").is_ok() { &["videotestsrc pattern=ball is-live=true"] } else { &["libcamerasrc", "v4l2src", "autovideosrc"] };
    for src in sources {
        let desc = format!("{src} ! videoconvert ! videoscale ! video/x-raw,format=RGBx,width=640,height=480 ! appsink name=sink max-buffers=1 drop=true sync=false");
        let Ok(p) = gst::parse::launch(&desc) else { continue };
        let Ok(p) = p.downcast::<gst::Pipeline>() else { continue };
        let Some(sink) = p.by_name("sink").and_then(|s| s.downcast::<gst_app::AppSink>().ok()) else { continue };
        if p.set_state(gst::State::Playing).is_ok() {
            let (r, _, _) = p.state(gst::ClockTime::from_seconds(4));
            if r.is_ok() {
                return Some((p, sink));
            }
        }
        let _ = p.set_state(gst::State::Null);
    }
    None
}

/// Shows the camera and hands the first QR code found to `done`. Also offers picking a picture of one.
pub fn scan_qr(win: &Window, done: impl Fn(String) + 'static) {
    let done = Rc::new(done);
    let d = adw::Dialog::builder().title(t("Scan QR")).content_width(420).content_height(560).build();
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).vexpand(true).css_classes(["poster"]).build();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 12);
    col.set_margin_start(12);
    col.set_margin_end(12);
    col.set_margin_bottom(12);
    let msg = widgets::text(t("Point the camera at your ArrCtrl QR code"), &["dim-label"]);
    col.append(&pic);
    col.append(&msg);
    let pick = gtk::Button::with_label(t("Choose a picture of the QR code"));
    col.append(&pick);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&col));
    d.set_child(Some(&tv));
    crate::ui::says::says(&d);
    d.present(Some(win.widget()));

    let pipeline: Rc<RefCell<Option<gst::Pipeline>>> = Rc::new(RefCell::new(None));
    match camera_pipeline() {
        Some((p, sink)) => {
            let (tx, rx) = async_channel::bounded::<(Vec<u8>, usize, usize, Option<String>)>(1);
            let frame = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
            sink.set_callbacks(
                gst_app::AppSinkCallbacks::builder()
                    .new_sample(move |s| {
                        let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                        let caps = sample.caps().ok_or(gst::FlowError::Error)?;
                        let info = gst_video_info(caps).ok_or(gst::FlowError::Error)?;
                        let buf = sample.buffer().ok_or(gst::FlowError::Error)?;
                        let map = buf.map_readable().map_err(|_| gst::FlowError::Error)?;
                        let (w, h, stride) = info;
                        let rgb = map.as_slice().to_vec();
                        let n = frame.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let code = if n % 3 == 0 {
                            let luma: Vec<u8> = (0..w * h).map(|i| {
                                let (x, y) = (i % w, i / w);
                                let o = y * stride + x * 4;
                                ((rgb[o] as u32 * 3 + rgb[o + 1] as u32 * 6 + rgb[o + 2] as u32) / 10) as u8
                            }).collect();
                            decode(w, h, &luma)
                        } else {
                            None
                        };
                        let _ = tx.try_send((rgb, w, h, code));
                        let _ = stride;
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
            pipeline.replace(Some(p));
            let (pic, d2, done) = (pic.clone(), d.clone(), done.clone());
            glib::spawn_future_local(async move {
                while let Ok((rgb, w, h, code)) = rx.recv().await {
                    if let Some(c) = code {
                        d2.close();
                        done(c);
                        break;
                    }
                    let stride = rgb.len() / h.max(1);
                    let tex = gdk::MemoryTexture::new(w as i32, h as i32, gdk::MemoryFormat::R8g8b8x8, &glib::Bytes::from_owned(rgb), stride);
                    pic.set_paintable(Some(&tex));
                }
            });
        }
        None => {
            pic.set_visible(false);
            msg.set_label(t("Couldn't open the camera. Choose a picture of the QR code instead, or paste the settings."));
        }
    }
    // Out of sight (the lock, another app on top): the camera stops, and films again after that.
    let (p2, p3) = (pipeline.clone(), pipeline.clone());
    crate::ui::covered::watch(
        &col,
        move || {
            if let Some(p) = p2.borrow().as_ref() {
                let _ = p.set_state(gst::State::Null);
            }
        },
        move || {
            if let Some(p) = p3.borrow().as_ref() {
                let _ = p.set_state(gst::State::Playing);
            }
        },
    );
    let p2 = pipeline.clone();
    d.connect_closed(move |_| {
        if let Some(p) = p2.borrow_mut().take() {
            let _ = p.set_state(gst::State::Null);
        }
    });
    let (win2, d3) = (win.clone(), d.clone());
    pick.connect_clicked(move |_| {
        let filter = gtk::FileFilter::new();
        filter.add_mime_type("image/*");
        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let fd = gtk::FileDialog::builder().title(t("Choose a picture of the QR code")).filters(&filters).build();
        crate::ui::lock::expect_return();
        let (done, d3, win3) = (done.clone(), d3.clone(), win2.clone());
        fd.open(Some(win2.widget()), gtk::gio::Cancellable::NONE, move |r| {
            let Ok(file) = r else { return };
            glib::spawn_future_local(async move {
                let read = gtk::gio::spawn_blocking(move || code_in(&file)).await.ok().flatten();
                // (Closed in the meantime, or the camera saw a code.)
                if d3.has_css_class("gone") {
                    return;
                }
                match read {
                    Some(Some(c)) => {
                        d3.close();
                        done(c);
                    }
                    Some(None) => win3.toast(t("No QR code found in that picture")),
                    None => win3.toast(t("Can't read that picture")),
                }
            });
        });
    });
}

/// The QR code in a picture, if it has one; None when the picture can't be read, or is too large to open. Not on the main thread.
fn code_in(file: &gtk::gio::File) -> Option<Option<String>> {
    use crate::picsize::{OWN, file_opens, opens};
    let fits = match file.path() {
        Some(p) => file_opens(&p, OWN),
        None => file.load_bytes(gtk::gio::Cancellable::NONE).is_ok_and(|(b, _)| opens(&b, OWN)),
    };
    let tex = fits.then(|| gdk::Texture::from_file(file).ok()).flatten()?;
    let (w, h) = (tex.width() as usize, tex.height() as usize);
    let mut px = vec![0u8; w * h * 4];
    tex.download(&mut px, w * 4);
    // gdk downloads in B8g8r8a8 premultiplied.
    let luma: Vec<u8> = px.chunks(4).map(|c| ((c[2] as u32 * 3 + c[1] as u32 * 6 + c[0] as u32) / 10) as u8).collect();
    Some(decode(w, h, &luma))
}

/// Width, height and row stride of a raw video frame.
fn gst_video_info(caps: &gst::CapsRef) -> Option<(usize, usize, usize)> {
    let s = caps.structure(0)?;
    let w = s.get::<i32>("width").ok()? as usize;
    let h = s.get::<i32>("height").ok()? as usize;
    Some((w, h, w * 4))
}

#[cfg(test)]
mod tests {
    /// A real code (version 3, level M) as a module grid, drawn 4 px per module: the decoder still
    /// reads what the encoder wrote after a library update.
    #[test]
    fn decodes_a_code() {
        const ROWS: [&str; 33] = [
            "000000000000000000000000000000000",
            "000000000000000000000000000000000",
            "001111111011010000101110111111100",
            "001000001011001110111010100000100",
            "001011101001111100101110101110100",
            "001011101010000111011100101110100",
            "001011101000011011100100101110100",
            "001000001000110000011100100000100",
            "001111111010101010101010111111100",
            "000000000010000000110010000000000",
            "001011011100110001011110100101100",
            "000100010011011010011110111000100",
            "001001111010100010001001011011000",
            "000111100111001111001110111000100",
            "000010101110111100010100000110000",
            "000010000100101001111100100011100",
            "001011101010000000010111110011100",
            "000011010101111001101000000001000",
            "000100011110100110001011011101000",
            "000110000001111111000011010111000",
            "001000111010011101110001000010000",
            "000011010011000001011010110010000",
            "000101111000011101110011111110000",
            "000000000010000100111110001111100",
            "001111111011100100101110101101000",
            "001000001010100001001010001101100",
            "001011101000001010011011111011100",
            "001011101011100111110110001100100",
            "001011101010001000110000010010100",
            "001000001000011001100010101101000",
            "001111111011111000101110110101000",
            "000000000000000000000000000000000",
            "000000000000000000000000000000000",
        ];
        let (n, scale) = (ROWS[0].len(), 4);
        let w = n * scale;
        let mut px = vec![255u8; w * ROWS.len() * scale];
        for (y, row) in ROWS.iter().enumerate() {
            for (x, c) in row.bytes().enumerate() {
                if c == b'1' {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            px[(y * scale + dy) * w + x * scale + dx] = 0;
                        }
                    }
                }
            }
        }
        assert_eq!(super::decode(w, ROWS.len() * scale, &px).as_deref(), Some("https://printer.example.org/#token=abc123"));
        // Nothing to read in a blank picture.
        assert_eq!(super::decode(w, ROWS.len() * scale, &vec![255u8; px.len()]), None);
    }
}
