// SPDX-License-Identifier: GPL-3.0-only
//! Errors in plain words, the same everywhere (Api.kt toTestResult + ConnectionTest results).

use crate::api::test::{TestResult, classify, result_text};
use crate::api::ApiError;
use crate::data::servers::{Locked, ServiceType};
use crate::i18n::t;

/// The failure `err` in plain words. Never shows a raw error that could contain a server address.
pub fn humanize(err: &anyhow::Error) -> String {
    if err.downcast_ref::<Locked>().is_some() {
        return t("ArrCtrl is locked. Unlock it and try again.").into();
    }
    if let Some(a) = err.downcast_ref::<ApiError>() {
        if a.status == 401 || a.status == 403 {
            return t("The API key was refused").into();
        }
        return result_text(&TestResult::HttpError(a.status), ServiceType::Radarr);
    }
    if let Some(m) = err.downcast_ref::<Message>() {
        return m.0.clone();
    }
    if err.downcast_ref::<crate::api::UnexpectedAnswer>().is_some() {
        // Not knowing which service it was meant to be: no "isn't Radarr" here.
        return t("The server answered with something ArrCtrl can't read. Check the address and port.").into();
    }
    match classify(err) {
        TestResult::Unreachable(_) if !is_network(err) => format!("{err}"),
        r => result_text(&r, ServiceType::Radarr),
    }
}

fn is_network(err: &anyhow::Error) -> bool {
    err.chain().any(|c| c.downcast_ref::<reqwest::Error>().is_some() || c.downcast_ref::<std::io::Error>().is_some())
}

/// An error whose text is already meant for people (shown as is).
#[derive(Debug)]
pub struct Message(pub String);
impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Message {}

/// `Err(Message(text))`.
pub fn fail<T>(text: impl Into<String>) -> anyhow::Result<T> {
    Err(Message(text.into()).into())
}

thread_local! {
    static FEEDBACK: std::cell::RefCell<Option<gtk::gio::DBusProxy>> = const { std::cell::RefCell::new(None) };
}

/// A short vibration through feedbackd, as Android's haptic feedback ("button-pressed" for a tick
/// or a switch turned on, "button-released" for one turned off). Does nothing without feedbackd.
pub fn haptic(event: &'static str) {
    use gtk::prelude::*;
    use gtk::{gio, glib};
    let send = move |p: &gio::DBusProxy| {
        let hints = glib::VariantDict::new(None).end();
        p.call("TriggerFeedback", Some(&(crate::app_id(), event, hints, -1i32).to_variant()), gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE, |_| {});
    };
    match FEEDBACK.with(|f| f.borrow().clone()) {
        Some(p) => send(&p),
        None => {
            gio::DBusProxy::for_bus(gio::BusType::Session, gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES | gio::DBusProxyFlags::DO_NOT_CONNECT_SIGNALS, None, "org.sigxcpu.Feedback", "/org/sigxcpu/Feedback", "org.sigxcpu.Feedback", gio::Cancellable::NONE, move |r| {
                if let Ok(p) = r {
                    send(&p);
                    FEEDBACK.with(|f| f.replace(Some(p)));
                }
            });
        }
    }
}
