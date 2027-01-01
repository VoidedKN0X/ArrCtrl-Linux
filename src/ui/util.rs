// SPDX-License-Identifier: GPL-3.0-only
//! Errors in plain words, the same everywhere (Api.kt toTestResult + ConnectionTest results).

use crate::api::test::{TestResult, classify, result_text};
use crate::api::ApiError;
use crate::data::servers::{Locked, ServiceType};
use crate::i18n::{f, t};

/// The failure `err` in plain words. Never shows a raw error that could contain a server address.
pub fn humanize(err: &anyhow::Error) -> String {
    if err.downcast_ref::<Locked>().is_some() {
        return t("ArrCtrl is locked. Unlock it and try again.").into();
    }
    // (Of the app's own files; one of the network comes inside another error.)
    if err.downcast_ref::<std::io::Error>().is_some() {
        return t("This couldn't be saved. Is this phone's storage full?").into();
    }
    if crate::api::not_asked(err) {
        return err.to_string();
    }
    if let Some(a) = err.downcast_ref::<ApiError>() {
        if a.status == 401 || a.status == 403 {
            return t("The API key was refused").into();
        }
        let why = a.reasons().join("\n");
        if !why.is_empty() {
            return f("The server didn't accept this:\n{a0}", &[("a0", &clipped(&why, 160))]);
        }
        return result_text(&TestResult::HttpError(a.status), ServiceType::Radarr);
    }
    if let Some(said) = err.chain().find_map(crate::api::sent_on::message) {
        return said;
    }
    if let Some(m) = err.downcast_ref::<Message>() {
        return m.0.clone();
    }
    if err.downcast_ref::<crate::api::NoAnswer>().is_some() {
        return t("Not known if this was done: no answer. Check on the server first.").into();
    }
    if err.downcast_ref::<crate::api::WebPage>().is_some() {
        return t("This probably wasn't done: a web page came back instead of the server's answer. Is a proxy asking you to sign in?").into();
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

/// At most `max` characters, ending at a word: a message on the page shows for seconds only.
fn clipped(text: &str, max: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(max) else { return text.into() };
    let part = &text[..end];
    format!("{}…", part.rfind(char::is_whitespace).map_or(part, |i| &part[..i]).trim_end())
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

/// A short vibration through feedbackd, as Android's haptic feedback ("button-pressed" for a tick
/// or a switch turned on, "button-released" for one turned off). Does nothing without feedbackd.
pub fn haptic(event: &'static str) {
    crate::haptic::haptic(crate::app_id(), event);
}
