// SPDX-License-Identifier: GPL-3.0-only
//! Notifications (NotifyChecker.kt, Notifications.kt, NotifyWork.kt, UnifiedPush.kt): ArrCtrl checks
//! your servers itself, compares with what it saw last time and tells you what's new. Checks run every
//! 15 minutes to 3 hours while ArrCtrl runs (with notifications on it keeps running with the window
//! closed and starts at login), and at once when your ntfy server delivers a wake-up on ArrCtrl's
//! topic. A wake-up's content is ignored: ArrCtrl asks your servers directly.
//!
//! What the checks remember (torrent hashes, download ids, health warnings) is kept encrypted with the
//! data key from the keyring (SeenStore.kt).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Mutex;

use adw::prelude::*;
use futures_util::StreamExt;
use gtk::{gio, glib};
use serde::{Deserialize, Serialize};

use crate::api::arr::{self, HistoryKind};
use crate::api::{Api, health, qbit};
use crate::data::servers::{self, Server, ServiceType};
use crate::data::{keys, lock, prefs};
use crate::i18n::{f, p, t};
use crate::{fmt, intact, ntfyctrl, rt};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Event {
    Grabbed,
    Imported,
    Failed,
    Attention,
    TorrentDone,
    Health,
    Disk,
    Offline,
}

impl Event {
    pub const ALL: [Event; 8] = [Event::Grabbed, Event::Imported, Event::Failed, Event::Attention, Event::TorrentDone, Event::Health, Event::Disk, Event::Offline];
    pub fn name(self) -> &'static str {
        match self {
            Event::Grabbed => "GRABBED",
            Event::Imported => "IMPORTED",
            Event::Failed => "FAILED",
            Event::Attention => "ATTENTION",
            Event::TorrentDone => "TORRENT_DONE",
            Event::Health => "HEALTH",
            Event::Disk => "DISK",
            Event::Offline => "OFFLINE",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Event::Grabbed => t("Grabbed"),
            Event::Imported => t("Downloaded"),
            Event::Failed => t("Download failed"),
            Event::Attention => t("Needs attention"),
            Event::TorrentDone => t("Torrent finished"),
            Event::Health => t("Health warnings"),
            Event::Disk => t("Low disk space"),
            Event::Offline => t("Server unreachable"),
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Event::Grabbed => t("Radarr, Sonarr or Lidarr sent a release to the download client"),
            Event::Imported => t("A movie, episode or album finished and was imported into your library"),
            Event::Failed => t("A download failed; Radarr, Sonarr or Lidarr may look for another release"),
            Event::Attention => t("A download is stuck, for example it can't be imported automatically"),
            Event::TorrentDone => t("qBittorrent finished downloading a torrent"),
            Event::Health => t("A new warning from a server's health checks"),
            Event::Disk => t("A drive drops below the threshold set in System health"),
            Event::Offline => t("A server stops answering"),
        }
    }
    fn priority(self) -> gio::NotificationPriority {
        match self {
            Event::Grabbed | Event::TorrentDone => gio::NotificationPriority::Low,
            _ => gio::NotificationPriority::Normal,
        }
    }
}

/// One notification. `key` identifies what it's about, so the same thing replaces its earlier one.
/// `open` is where a tap goes: "activity", "health", "movie/<server>/<id>", …
#[derive(Clone, Debug)]
pub struct Alert {
    pub event: Event,
    pub key: String,
    pub title: String,
    pub text: String,
    pub open: String,
}

// ---------------------------------------------------------------- what was seen

/// What was seen on one server at the last check.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default, rename_all = "camelCase")]
struct Seen {
    last_history_id: i64,
    attention: BTreeSet<String>,
    health: BTreeSet<String>,
    low_disks: BTreeSet<String>,
    incomplete: BTreeSet<String>,
    offline: bool,
}

const SEALED: &[u8] = b"ARRCTRL-REST1\n";
static SEEN_LOCK: Mutex<()> = Mutex::new(());

pub fn seen_path() -> std::path::PathBuf {
    glib::user_data_dir().join("arrctrl").join("notify_seen.json")
}

/// Everything remembered. What can't be read is kept aside, and those servers start fresh. None: it can't be
/// opened now (the keyring doesn't answer), so there is nothing to compare with.
fn load_seen() -> Option<HashMap<String, Seen>> {
    let p = seen_path();
    let Some(bytes) = intact::bytes(&p).ok()? else { return Some(HashMap::new()) };
    let Some(rest) = bytes.strip_prefix(SEALED) else { return Some(intact::parse(&p, &bytes).0) };
    match keys::find(keys::DATA, false).ok()?.and_then(|k| keys::open(&k, rest)) {
        Some(plain) => Some(intact::parse(&p, &plain).0),
        None => {
            intact::damaged(&p);
            Some(HashMap::new())
        }
    }
}

fn sealed(key: Option<[u8; 32]>, plain: &[u8]) -> Option<Vec<u8>> {
    key.map(|k| [SEALED, &keys::seal(&k, plain)].concat())
}

fn save_seen(key: Option<[u8; 32]>, m: &HashMap<String, Seen>) {
    let Ok(plain) = serde_json::to_vec(m) else { return };
    // (Without a key nothing is written, and never unencrypted.)
    if let Some(bytes) = sealed(key, &plain) {
        crate::saved::tell(intact::write(&seen_path(), &bytes));
    }
}

/// Forgets everything, so every server starts from a fresh starting point.
pub fn reset_seen() {
    let _g = SEEN_LOCK.lock();
    let _ = std::fs::remove_file(seen_path());
}

// ---------------------------------------------------------------- timestamps

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct State {
    pub last_check: i64,
    pub last_push: i64,
}

fn state_path() -> std::path::PathBuf {
    prefs::dir().join("notify_state.json")
}

pub fn state() -> State {
    intact::load(&state_path())
}

fn set_state(f: impl FnOnce(&mut State)) {
    let mut s = state();
    f(&mut s);
    if let Ok(j) = serde_json::to_vec(&s) {
        let _ = intact::write(&state_path(), &j);
    }
}

// ---------------------------------------------------------------- the check

fn join(parts: &[Option<String>]) -> String {
    parts.iter().flatten().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
}

async fn check_server(s: Server, h: Option<health::ServerHealth>, before: Option<Seen>, disk_warn: u32) -> (Vec<Alert>, Seen) {
    let first = before.is_none();
    let mut seen = before.unwrap_or_default();
    let mut alerts = vec![];
    let name = s.display_name();
    // Health, disks and reachability (qBittorrent's comes from its own sync below).
    if let Some(h) = &h {
        let offline = h.failure.is_some();
        if let (Some(fail), false) = (&h.failure, seen.offline) {
            alerts.push(Alert { event: Event::Offline, key: s.id.clone(), title: f("Can't reach {a0}", &[("a0", &name)]), text: crate::api::test::result_text(fail, s.kind), open: "health".into() });
        }
        seen.offline = offline;
        if !offline {
            let problems: Vec<_> = h.problems.iter().filter(|p| p.severity != health::Severity::Notice).collect();
            let key = |p: &health::HealthProblem| format!("{}|{}", p.source.clone().unwrap_or_default(), p.message);
            for p in &problems {
                if !seen.health.contains(&key(p)) {
                    alerts.push(Alert { event: Event::Health, key: format!("{}|{}", s.id, p.message), title: f("{a0} has a warning", &[("a0", &name)]), text: p.message.clone(), open: "health".into() });
                }
            }
            let low = h.low_disks(disk_warn);
            for d in &low {
                if !seen.low_disks.contains(&d.path) {
                    alerts.push(Alert {
                        event: Event::Disk,
                        key: format!("{}|{}", s.id, d.path),
                        title: f("Low disk space on {a0}", &[("a0", &d.label.clone().unwrap_or(d.path.clone()))]),
                        text: f("{a0} free of {a1} · {a2}", &[("a0", &fmt::bytes(d.free)), ("a1", &fmt::bytes(d.total)), ("a2", &name)]),
                        open: "health".into(),
                    });
                }
            }
            seen.health = problems.iter().map(|p| key(p)).collect();
            seen.low_disks = low.iter().map(|d| d.path.clone()).collect();
        }
    }
    let api = Api::new(&s);
    match s.kind {
        ServiceType::Radarr | ServiceType::Sonarr | ServiceType::Lidarr => {
            if let Ok((items, _)) = arr::history(&api, 1, 50).await {
                let newest = items.iter().map(|i| i.id).max().unwrap_or(seen.last_history_id);
                let mut new: Vec<_> = items.iter().filter(|i| i.id > seen.last_history_id).collect();
                new.sort_by_key(|i| i.id);
                let kind = match s.kind {
                    ServiceType::Sonarr => "series",
                    ServiceType::Lidarr => "artist",
                    _ => "movie",
                };
                for hi in new {
                    let event = match hi.kind {
                        HistoryKind::Grabbed => Event::Grabbed,
                        HistoryKind::Imported => Event::Imported,
                        HistoryKind::Failed => Event::Failed,
                        _ => continue,
                    };
                    let what = join(&[Some(hi.title.clone()), hi.detail.clone()]);
                    let title = match event {
                        Event::Grabbed => f("Grabbed: {a0}", &[("a0", &what)]),
                        Event::Imported => f("Downloaded: {a0}", &[("a0", &what)]),
                        _ => f("Download failed: {a0}", &[("a0", &what)]),
                    };
                    let text = join(&[if event == Event::Failed { hi.reason.clone() } else { None }, hi.quality.clone(), if event != Event::Imported { hi.release.clone() } else { None }, Some(name.clone())]);
                    let open = hi.media_id.map(|m| format!("{kind}/{}/{m}", s.id)).unwrap_or_else(|| "activity".into());
                    alerts.push(Alert { event, key: format!("{}:{}", s.id, hi.id), title, text, open });
                }
                seen.last_history_id = seen.last_history_id.max(newest);
            }
            if let Ok(queue) = arr::queue(&api).await {
                let warnings: Vec<_> = queue.iter().filter(|q| q.has_warning()).collect();
                let k = |q: &arr::QueueItem| q.download_id.clone().unwrap_or(q.id.to_string());
                for q in &warnings {
                    if !seen.attention.contains(&k(q)) {
                        alerts.push(Alert {
                            event: Event::Attention,
                            key: format!("{}:{}", s.id, k(q)),
                            title: f("Needs attention: {a0}", &[("a0", &join(&[Some(q.title.clone()), q.detail.clone()]))]),
                            text: join(&[q.error_message.clone().or(q.messages.first().cloned()), Some(name.clone())]),
                            open: "activity".into(),
                        });
                    }
                }
                seen.attention = warnings.iter().map(|q| k(q)).collect();
            }
        }
        ServiceType::Qbittorrent => {
            let mut st = qbit::SyncState::default();
            match qbit::sync(&api, &mut st).await {
                Ok(()) => {
                    let torrents = qbit::torrents(&s, &st);
                    for tr in torrents.iter().filter(|x| x.progress >= 1.0 && seen.incomplete.contains(&x.hash)) {
                        alerts.push(Alert { event: Event::TorrentDone, key: format!("{}:{}", s.id, tr.hash), title: f("Finished: {a0}", &[("a0", &tr.name)]), text: join(&[Some(fmt::bytes(tr.size)), Some(name.clone())]), open: "activity".into() });
                    }
                    seen.incomplete = torrents.iter().filter(|x| x.progress < 1.0).map(|x| x.hash.clone()).collect();
                    seen.offline = false;
                }
                // (The saved login can't be read: that says nothing about the server.)
                Err(e) if crate::api::not_asked(&e) => {}
                Err(e) => {
                    if !seen.offline {
                        // A plain reason, never the raw error (it can contain the server's address).
                        alerts.push(Alert { event: Event::Offline, key: s.id.clone(), title: f("Can't reach {a0}", &[("a0", &name)]), text: crate::api::test::result_text(&crate::api::test::classify(&e), s.kind), open: "activity".into() });
                    }
                    seen.offline = true;
                }
            }
        }
        _ => {}
    }
    (if first { vec![] } else { alerts }, seen)
}

/// Sealed with the app lock and ArrCtrl is locked: nothing can sign in until it's unlocked.
fn blocked() -> bool {
    lock::enabled() && !lock::is_open() && servers::any_sealed()
}

/// The key of a notification about a refused sign-in: this and the server.
const REFUSED: &str = "refused:";

/// That server's sign-in was saved anew, the server is gone, or the window is open and says it itself.
pub fn withdraw_refused(id: &str) {
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        ntfyctrl::withdraw(&app, &format!("{}:{REFUSED}{id}", Event::Offline.name()));
    }
}

/// One check of every server; returns the alerts the settings ask for. Runs on Tokio.
async fn check(p: prefs::Prefs) -> Vec<Alert> {
    set_state(|s| s.last_check = fmt::now());
    if !p.notify_enabled || blocked() {
        return vec![];
    }
    let all = servers::current();
    let ids: Vec<String> = all.iter().map(|s| s.id.clone()).collect();
    let list: Vec<Server> = all.into_iter().filter(|s| !p.notify_muted.contains(&s.id)).collect();
    let refused_before: Vec<bool> = list.iter().map(|s| Api::new(s).known_refused().is_err()).collect();
    let healths = health::check_health(list.iter().filter(|s| s.kind != ServiceType::Qbittorrent).cloned().collect(), p.disk_warn_percent).await;
    // (The key is asked for before the turn is taken: the window's "forget everything" doesn't wait behind the keyring's
    // question.)
    if crate::rt::aside(|| keys::find(keys::DATA, true)).is_err() {
        return vec![];
    }
    let mut seen = {
        let _g = SEEN_LOCK.lock();
        let Some(mut m) = load_seen() else { return vec![] };
        m.retain(|k, _| ids.contains(k));
        m
    };
    let refused = |s: &Server| Api::new(s).known_refused().is_err();
    let jobs = list.iter().map(|s| {
        let h = healths.iter().find(|h| h.server.id == s.id).cloned();
        check_server(s.clone(), h, seen.get(&s.id).cloned(), p.disk_warn_percent)
    });
    let results = futures_util::future::join_all(jobs).await;
    let mut out = vec![];
    for (s, (alerts, st)) in list.iter().zip(results) {
        seen.insert(s.id.clone(), st);
        out.extend(alerts);
    }
    let key = crate::rt::aside(|| keys::get(keys::DATA, true));
    {
        let _g = SEEN_LOCK.lock();
        save_seen(key, &seen);
    }
    out.retain(|a| p.notify_events.iter().any(|e| e == a.event.name()));
    // (Said once, whatever is on: that server isn't asked any more until ArrCtrl is opened.)
    for (s, before) in list.iter().zip(refused_before) {
        if !before && refused(s) {
            out.retain(|a| a.event != Event::Offline || a.key != s.id);
            out.push(Alert {
                event: Event::Offline,
                key: format!("{REFUSED}{}", s.id),
                title: f("Can't sign in to {a0}", &[("a0", &s.display_name())]),
                text: t("The server refused the saved key or password, so it isn't checked any more. Open ArrCtrl to try again.").into(),
                open: format!("server/{}", s.id),
            });
        }
    }
    out
}

/// Posts `alerts`, one per item, or one summary per kind when a check finds more than 4 at once.
fn post(app: &adw::Application, alerts: &[Alert]) {
    let mut by_kind: Vec<(Event, Vec<&Alert>)> = vec![];
    for a in alerts {
        // (Each refused server has its own.)
        let own = |a: &Alert| a.key.starts_with(REFUSED);
        match by_kind.iter_mut().find(|(e, l)| *e == a.event && !own(a) && !own(l[0])) {
            Some((_, l)) => l.push(a),
            None => by_kind.push((a.event, vec![a])),
        }
    }
    for (event, list) in by_kind {
        if list.len() > 4 {
            let title = f("{a0}: {a1}", &[("a0", &event.label()), ("a1", &list.len())]);
            let mut lines: Vec<String> = list.iter().take(7).map(|a| a.title.clone()).collect();
            if list.len() > 7 {
                lines.push(f("+{a0} more", &[("a0", &(list.len() - 7))]));
            }
            let mut n = ntfyctrl::Note::new(&title);
            n.set_body(Some(&lines.join("\n")));
            n.set_priority(event.priority());
            n.set_icon(&gio::ThemedIcon::new(crate::APP_ID));
            let open = if matches!(event, Event::Health | Event::Disk | Event::Offline) { "health" } else { "activity" };
            n.set_default_action_and_target_value("app.open", Some(&open.to_variant()));
            ntfyctrl::send(app, Some(&format!("summary:{}", event.name())), &n);
        } else {
            for a in list {
                let mut n = ntfyctrl::Note::new(&a.title);
                if !a.text.is_empty() {
                    n.set_body(Some(&a.text));
                }
                n.set_priority(a.event.priority());
                n.set_icon(&gio::ThemedIcon::new(crate::APP_ID));
                n.set_category(Some("transfer"));
                n.set_default_action_and_target_value("app.open", Some(&a.open.to_variant()));
                ntfyctrl::send(app, Some(&format!("{}:{}", a.event.name(), a.key)), &n);
            }
        }
    }
}

/// The ongoing "downloading" notification (Ongoing in NotifyWork.kt); None while nothing downloads.
async fn ongoing(muted: Vec<String>) -> Option<(String, Vec<String>)> {
    let list: Vec<Server> = servers::current().into_iter().filter(|s| !muted.contains(&s.id)).collect();
    let mut queue = vec![];
    let mut torrents = vec![];
    for s in &list {
        let api = Api::new(s);
        if s.kind.is_media_arr() {
            queue.extend(arr::queue(&api).await.unwrap_or_default().into_iter().filter(|q| q.status == "downloading" && q.size_left > 0));
        } else if s.kind == ServiceType::Qbittorrent {
            let mut st = qbit::SyncState::default();
            if qbit::sync(&api, &mut st).await.is_ok() {
                torrents.extend(qbit::torrents(s, &st).into_iter().filter(|x| x.kind() == qbit::TorrentKind::Downloading));
            }
        }
    }
    let speed: i64 = torrents.iter().map(|x| x.dl_speed).sum();
    let count = queue.len().max(torrents.len());
    if count == 0 {
        return None;
    }
    // Prefer the *arr queue (titles people recognise); fall back to torrent names.
    let lines: Vec<String> = if !queue.is_empty() {
        queue.sort_by(|a, b| b.progress().total_cmp(&a.progress()));
        queue.iter().map(|q| f("{a0} · {a1}%", &[("a0", &join(&[Some(q.title.clone()), q.detail.clone()])), ("a1", &((q.progress() * 100.0) as i64))])).collect()
    } else {
        torrents.sort_by(|a, b| b.progress.total_cmp(&a.progress));
        torrents.iter().map(|x| f("{a0} · {a1}%", &[("a0", &x.name), ("a1", &((x.progress * 100.0) as i64))])).collect()
    };
    let title = if speed > 0 { p("{n} download · {a1}", "{n} downloads · {a1}", count as i64, &[("a1", &fmt::speed(speed))]) } else { p("{n} download", "{n} downloads", count as i64, &[]) };
    Some((title, lines))
}

// ---------------------------------------------------------------- scheduling

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PushState {
    Off,
    Connecting,
    Connected,
    Unavailable,
}

thread_local! {
    static APP: RefCell<Option<adw::Application>> = const { RefCell::new(None) };
    static TIMER: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    static ONGOING: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    static PUSH: RefCell<Option<(String, rt::TaskGuard)>> = const { RefCell::new(None) };
    static PUSH_STATE: Cell<PushState> = const { Cell::new(PushState::Off) };
    static CHECKING: Cell<bool> = const { Cell::new(false) };
    static HELD: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
    static WATCHERS: RefCell<Vec<(glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
}

pub fn push_state() -> PushState {
    if ntfyctrl::in_use() {
        // NtfyCtrl holds the stream: its state, in the same words.
        let p = prefs::load();
        if !(p.notify_enabled && p.push_enabled && !p.push_server.is_empty() && !p.push_topic.is_empty()) {
            return PushState::Off;
        }
        return match ntfyctrl::stream_state(&p.push_server, &p.push_topic).as_deref() {
            Some("connected") => PushState::Connected,
            Some("waiting") | Some("failed") => PushState::Unavailable,
            _ => PushState::Connecting,
        };
    }
    PUSH_STATE.with(|p| p.get())
}

/// Calls `f` when the push state or the last check changes, while `owner` is alive.
pub fn watch(owner: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, Rc::new(f)))));
}

fn changed() {
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in list {
        f();
    }
}

/// Whether ArrCtrl keeps running with the window closed (notifications on).
pub fn keeps_running() -> bool {
    let p = prefs::load();
    // Handed over to NtfyCtrl, only the "downloading" notification needs ArrCtrl running.
    p.run_in_background && p.notify_enabled && (!ntfyctrl::in_use() || p.notify_ongoing)
}

/// A new random ntfy topic ("up" + 12 letters and digits, as ntfy's own UnifiedPush topics).
pub fn new_topic() -> String {
    use rand::Rng;
    let chars: Vec<char> = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".chars().collect();
    let mut r = rand::thread_rng();
    format!("up{}", (0..12).map(|_| chars[r.gen_range(0..chars.len())]).collect::<String>())
}

/// Checks straight away (a wake-up arrived, or you tapped Check now). Checks never overlap.
pub fn check_now(push: bool) {
    check_now_then(push, || {});
}

/// `check_now`, then `done` (also when a check was already running).
fn check_now_then(push: bool, done: impl FnOnce() + 'static) {
    if CHECKING.with(|c| c.replace(true)) {
        done();
        return;
    }
    rt::spawn_local(async move {
        if push {
            // A wake-up usually arrives the moment Radarr or Sonarr acts; give it a moment to write its history.
            glib::timeout_future_seconds(3).await;
        }
        let alerts = rt::run(check(prefs::reload())).await;
        CHECKING.with(|c| c.set(false));
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            post(&app, &alerts);
        }
        changed();
        kick_ongoing();
        done();
    });
}

/// NtfyCtrl woke ArrCtrl: a push on its topic (a wake-up call, as from its own stream) or a due
/// background check.
pub fn on_wake(trigger: ntfyctrl::Trigger, work: ntfyctrl::Work) {
    let push = matches!(trigger, ntfyctrl::Trigger::Push { .. });
    if push {
        set_state(|s| s.last_push = fmt::now());
    }
    check_now_then(push, move || work.finish());
}

/// What NtfyCtrl does for ArrCtrl: the push topic and the check interval (as `apply`).
fn registration(p: &prefs::Prefs) -> ntfyctrl::Registration {
    let push = p.notify_enabled && p.push_enabled && !p.push_server.is_empty() && !p.push_topic.is_empty();
    ntfyctrl::Registration {
        name: "ArrCtrl",
        enabled: p.notify_enabled,
        topics: if push { vec![(p.push_server.clone(), p.push_topic.clone())] } else { vec![] },
        check_every_min: p.notify_interval,
        // At login ArrCtrl checked 20 seconds after it had started.
        first_check_after_s: 20,
        push_min_gap_s: 0,
        extra_checks: vec![],
        // The "downloading" notification updates every minute while something downloads.
        resident: p.notify_ongoing,
        background_args: vec!["--background".into()],
        categories: Event::ALL.iter().map(|e| (e.name().to_string(), e.label().to_string(), p.notify_events.iter().any(|x| x == e.name()))).collect(),
        settings_action: String::new(),
    }
}

/// Takes back the notification that stays while something downloads ("Forgot PIN?").
pub fn withdraw_all() {
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        ntfyctrl::withdraw(&app, "ongoing");
    }
}

fn kick_ongoing() {
    let p = prefs::load();
    let Some(app) = APP.with(|a| a.borrow().clone()) else { return };
    if !p.notify_enabled || !p.notify_ongoing {
        ntfyctrl::withdraw(&app, "ongoing");
        if let Some(id) = ONGOING.with(|o| o.borrow_mut().take()) {
            id.remove();
        }
        return;
    }
    if ONGOING.with(|o| o.borrow().is_some()) {
        return;
    }
    let update = move || {
        let app = app.clone();
        let muted = prefs::load().notify_muted;
        rt::spawn_local(async move {
            // (Off the main thread: blocked() may have to wait for the keyring.)
            match rt::run(async move { if blocked() { None } else { ongoing(muted).await } }).await {
                Some((title, lines)) => {
                    let mut n = ntfyctrl::Note::new(&title);
                    n.set_body(Some(&lines.iter().take(6).cloned().collect::<Vec<_>>().join("\n")));
                    n.set_priority(gio::NotificationPriority::Low);
                    n.set_icon(&gio::ThemedIcon::new(crate::APP_ID));
                    n.set_default_action_and_target_value("app.open", Some(&"activity".to_variant()));
                    ntfyctrl::send(&app, Some("ongoing"), &n);
                }
                None => ntfyctrl::withdraw(&app, "ongoing"),
            }
        });
    };
    update();
    let id = glib::timeout_add_seconds_local(60, move || {
        update();
        glib::ControlFlow::Continue
    });
    ONGOING.with(|o| o.replace(Some(id)));
}

enum PushEvent {
    Open,
    Message,
    Down,
}

/// Listens on the ntfy topic over HTTP streaming (ntfy's /json endpoint); every message is a wake-up.
fn start_push(server: String, topic: String) {
    let key = format!("{server}/{topic}");
    if PUSH.with(|p| p.borrow().as_ref().map(|(k, _)| k == &key)).unwrap_or(false) {
        return;
    }
    PUSH_STATE.with(|p| p.set(PushState::Connecting));
    let url = format!("{}/{}/json", server.trim_end_matches('/'), topic);
    let guard = rt::forward(
        move || subscribe(url),
        |ev: PushEvent| {
            match ev {
                PushEvent::Open => PUSH_STATE.with(|p| p.set(PushState::Connected)),
                PushEvent::Down => PUSH_STATE.with(|p| p.set(PushState::Unavailable)),
                PushEvent::Message => {
                    PUSH_STATE.with(|p| p.set(PushState::Connected));
                    set_state(|s| s.last_push = fmt::now());
                    check_now(true);
                }
            }
            changed();
        },
    );
    PUSH.with(|p| p.replace(Some((key, guard))));
}

/// Follows the ntfy topic, reconnecting with a growing pause, for as long as somebody asks.
async fn listen(url: &str, tx: &async_channel::Sender<PushEvent>) {
    let client = reqwest::Client::builder()
        .referer(false)
        .use_preconfigured_tls(crate::api::tls::client_config(None))
        .user_agent(crate::api::USER_AGENT)
        .connect_timeout(std::time::Duration::from_secs(15))
        // ntfy sends a keepalive every 45 s.
        .read_timeout(std::time::Duration::from_secs(120))
        .build();
    let Ok(client) = client else { return };
    let mut pause = 5u64;
    loop {
        if let Ok(r) = client.get(url).send().await {
            if r.status().is_success() {
                pause = 5;
                let mut body = r.bytes_stream();
                let mut buf = Vec::new();
                while let Some(Ok(chunk)) = body.next().await {
                    buf.extend_from_slice(&chunk);
                    while let Some(i) = buf.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = buf.drain(..=i).collect();
                        let ev = serde_json::from_slice::<serde_json::Value>(&line).ok().and_then(|v| v.get("event").and_then(|e| e.as_str()).map(str::to_owned));
                        let out = match ev.as_deref() {
                            Some("open") => Some(PushEvent::Open),
                            Some("message") => Some(PushEvent::Message),
                            _ => None,
                        };
                        if let Some(o) = out {
                            if tx.send(o).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            }
        }
        if tx.send(PushEvent::Down).await.is_err() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(pause)).await;
        pause = (pause * 2).min(300);
    }
}

/// The ntfy subscription as a stream of events; its connection goes when nobody listens any more (turned off, or
/// another address).
fn subscribe(url: String) -> async_channel::Receiver<PushEvent> {
    let (tx, rx) = async_channel::unbounded::<PushEvent>();
    rt::rt().spawn(async move {
        tokio::select! {
            _ = listen(&url, &tx) => {}
            _ = tx.closed() => {}
        }
    });
    rx
}

/// Posts a test message to the push address, exactly as your servers will.
pub async fn send_test(endpoint: String) -> bool {
    let client = reqwest::Client::builder().referer(false).use_preconfigured_tls(crate::api::tls::client_config(None)).user_agent(crate::api::USER_AGENT).timeout(std::time::Duration::from_secs(15)).build();
    let Ok(client) = client else { return false };
    client.post(&endpoint).body(t("ArrCtrl test")).send().await.map(|r| r.status().is_success()).unwrap_or(false)
}

/// Applies the notification settings: periodic checks, ongoing updates, the ntfy subscription, staying
/// alive with the window closed and starting at login.
pub fn apply() {
    let p = prefs::load();
    let Some(app) = APP.with(|a| a.borrow().clone()) else { return };
    if let Some(id) = TIMER.with(|t| t.borrow_mut().take()) {
        id.remove();
    }
    if ntfyctrl::in_use() && p.run_in_background {
        // NtfyCtrl listens and keeps the time; ArrCtrl only checks when it's woken, and stays
        // running only for the "downloading" notification.
        PUSH.with(|x| x.replace(None));
        PUSH_STATE.with(|x| x.set(PushState::Off));
        kick_ongoing();
        HELD.with(|h| {
            let mut h = h.borrow_mut();
            if keeps_running() && h.is_none() {
                *h = Some(app.hold());
            } else if !keeps_running() {
                *h = None;
            }
        });
        set_autostart(false);
        ntfyctrl::register(&registration(&p));
        if lock::is_open() {
            let _ = servers::apply_sealing();
        }
        return;
    }
    ntfyctrl::unregister();
    if p.notify_enabled && p.notify_interval > 0 {
        let id = glib::timeout_add_seconds_local(p.notify_interval * 60, || {
            check_now(false);
            glib::ControlFlow::Continue
        });
        TIMER.with(|t| t.replace(Some(id)));
    }
    if p.notify_enabled && p.push_enabled && !p.push_server.is_empty() && !p.push_topic.is_empty() {
        start_push(p.push_server.clone(), p.push_topic.clone());
    } else {
        PUSH.with(|x| x.replace(None));
        PUSH_STATE.with(|x| x.set(PushState::Off));
    }
    kick_ongoing();
    HELD.with(|h| {
        let mut h = h.borrow_mut();
        if keeps_running() && h.is_none() {
            *h = Some(app.hold());
        } else if !keeps_running() {
            *h = None;
        }
    });
    // "Run in the background" off: nothing starts ArrCtrl, and it ends with its window.
    set_autostart(keeps_running());
    // Notifications on: secrets must be readable while locked (background checks sign in).
    if lock::is_open() {
        let _ = servers::apply_sealing();
    }
}

fn set_autostart(on: bool) {
    let dir = glib::user_config_dir().join("autostart");
    let file = dir.join("com.vknxworks.ArrCtrl.Background.desktop");
    if !on {
        let _ = std::fs::remove_file(file);
        return;
    }
    // Written again when it differs (a path that changed, or one with " (deleted)" from an update).
    let exe = installed_exe();
    let _ = std::fs::create_dir_all(&dir);
    let text = format!("[Desktop Entry]\nType=Application\nName=ArrCtrl (notifications)\nComment=Checks your servers and tells you what's new\nExec={exe} --background\nIcon=com.vknxworks.ArrCtrl\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        let _ = std::fs::write(file, text);
    }
}

/// The path to start ArrCtrl by (autostart): the running binary's, without the " (deleted)" Linux
/// adds to /proc/self/exe while an update replaces the file; if that file is gone, the installed one in
/// ~/.local/bin, or just the program's name.
fn installed_exe() -> String {
    let exe = std::env::current_exe().ok().map(|p| p.display().to_string()).unwrap_or_default();
    let exe = exe.strip_suffix(" (deleted)").unwrap_or(&exe).to_string();
    let name = std::path::Path::new(&exe).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "arrctrl".into());
    let local = glib::home_dir().join(".local/bin").join(&name);
    if !exe.is_empty() && std::path::Path::new(&exe).is_file() {
        exe
    } else if local.is_file() {
        local.display().to_string()
    } else {
        name
    }
}

/// Called once at start-up.
pub fn start(app: &adw::Application) {
    APP.with(|a| a.replace(Some(app.clone())));
    apply();
    if prefs::load().notify_enabled && !ntfyctrl::in_use() {
        // A first check soon after start (login), so nothing waits for the first interval.
        glib::timeout_add_seconds_local_once(20, || check_now(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_key_nothing_goes_to_disk() {
        assert!(sealed(None, b"names").is_none());
        let b = sealed(Some([7; 32]), b"names").unwrap();
        assert!(b.starts_with(SEALED) && !b.windows(5).any(|w| w == b"names"));
        assert_eq!(keys::open(&[7; 32], &b[SEALED.len()..]).as_deref(), Some(&b"names"[..]));
    }
}

#[cfg(test)]
mod push_tests {
    use std::io::{Read, Write};
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_connection_goes_when_push_is_turned_off() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let rx = subscribe(format!("http://{}/topic/json", l.local_addr().unwrap()));
        let (mut c, _) = l.accept().unwrap();
        c.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        let mut b = [0u8; 4096];
        assert!(c.read(&mut b).unwrap() > 0);
        c.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\n\r\n{\"event\":\"open\"}\n{\"event\":\"message\",\"message\":\"hello\"}\n").unwrap();
        assert!(matches!(rx.recv_blocking(), Ok(PushEvent::Open)));
        assert!(matches!(rx.recv_blocking(), Ok(PushEvent::Message)));
        drop(rx);
        // (Closed, not still open after a minute.)
        assert!(matches!(c.read(&mut b), Ok(0) | Err(_)) && c.peek(&mut b).is_ok_and(|n| n == 0));
    }
}
