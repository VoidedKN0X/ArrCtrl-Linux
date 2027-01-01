// SPDX-License-Identifier: GPL-3.0-only
//! Live "the queue changed" signals from Radarr, Sonarr and Lidarr (QueueLive.kt, SignalRProtocol.kt),
//! over the SignalR hub their own web pages use (/signalr/messages). Here with SignalR's Server-Sent
//! Events transport on plain HTTP: negotiate, open the event stream, send the handshake. Only to the
//! server's own address with its pinned certificate; the API key only in the X-Api-Key header. Lives
//! exactly as long as the returned guard (while the Queue tab is on screen).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde_json::Value;

use crate::api::J;
use crate::data::servers::Server;
use crate::rt::{self, TaskGuard};

const SEP: char = '\u{1e}';
const HANDSHAKE: &str = "{\"protocol\":\"json\",\"version\":1}\u{1e}";
const PING: &str = "{\"type\":6}\u{1e}";

#[derive(PartialEq)]
enum Event {
    Ready,
    QueueChanged,
    Close,
    Other,
}

fn events(frame: &str) -> Vec<Event> {
    frame
        .split(SEP)
        .filter(|p| !p.trim().is_empty())
        .map(|part| {
            let Ok(o) = serde_json::from_str::<Value>(part) else { return Event::Other };
            let Some(m) = o.as_object() else { return Event::Other };
            if m.is_empty() {
                Event::Ready
            } else if m.contains_key("error") && !m.contains_key("type") || o.i("type") == Some(7) {
                Event::Close
            } else if o.i("type") == Some(1) && o.s("target").as_deref() == Some("receiveMessage") {
                let name = o.a("arguments").first().and_then(|a| a.s("name")).unwrap_or_default();
                if matches!(name.as_str(), "queue" | "queue/details" | "queue/status") { Event::QueueChanged } else { Event::Other }
            } else {
                Event::Other
            }
        })
        .collect()
}

/// Shared between the connections (Tokio) and the screen.
#[derive(Default)]
pub struct Live {
    /// Ids of the servers with a live connection right now.
    pub connected: Mutex<HashSet<String>>,
}

fn client(s: &Server) -> Option<reqwest::Client> {
    let pin = (!s.cert_sha256.is_empty()).then(|| s.cert_sha256.clone());
    reqwest::Client::builder()
        .referer(false)
        .use_preconfigured_tls(crate::api::tls::client_config(pin))
        .user_agent(crate::api::USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()
}

/// One connection, from negotiate to close. True when it got as far as ready.
async fn session(s: &Server, live: &Arc<Live>, changed: &async_channel::Sender<String>) -> bool {
    if s.api_key.trim().is_empty() {
        return false;
    }
    let Some(c) = client(s) else { return false };
    let key = s.api_key.trim().to_string();
    let hub = format!("{}/signalr/messages", s.url);
    let Ok(r) = c.post(format!("{hub}/negotiate?negotiateVersion=1")).header("X-Api-Key", &key).header("Content-Type", "text/plain").body("").send().await else { return false };
    if !r.status().is_success() {
        return false;
    }
    let Ok(answer) = r.json::<Value>().await else { return false };
    let Some(token) = answer.s("connectionToken").or_else(|| answer.s("connectionId")) else { return false };
    let id = crate::api::enc(&token);
    let Ok(stream) = c.get(format!("{hub}?id={id}")).header("X-Api-Key", &key).header("Accept", "text/event-stream").send().await else { return false };
    if !stream.status().is_success() {
        return false;
    }
    let send = |body: &'static str| {
        let (c, url, key) = (c.clone(), format!("{hub}?id={id}"), key.clone());
        async move { c.post(url).header("X-Api-Key", key).header("Content-Type", "text/plain").body(body).send().await.map(|r| r.status().is_success()).unwrap_or(false) }
    };
    if !send(HANDSHAKE).await {
        return false;
    }
    let mut bytes = stream.bytes_stream();
    let mut buf = String::new();
    let mut ready = false;
    let mut last_heard = Instant::now();
    let mut last_ping = Instant::now();
    loop {
        // The server drops a client it hasn't heard from for 30 seconds, and pings every 15 itself.
        let next = tokio::time::timeout(Duration::from_secs(5), bytes.next()).await;
        if ready && last_ping.elapsed() > Duration::from_secs(15) {
            last_ping = Instant::now();
            if !send(PING).await {
                break;
            }
        }
        match next {
            Err(_) => {
                if last_heard.elapsed() > Duration::from_secs(45) {
                    break;
                }
                continue;
            }
            Ok(None) | Ok(Some(Err(_))) => break,
            Ok(Some(Ok(chunk))) => {
                last_heard = Instant::now();
                buf.push_str(&String::from_utf8_lossy(&chunk));
            }
        }
        // Server-Sent Events: "data: …" lines, an empty line ends one event.
        while let Some(end) = buf.find("\n\n").or_else(|| buf.find("\r\n\r\n")) {
            let block: String = buf.drain(..end).collect();
            let data: String = block.lines().filter_map(|l| l.trim_end_matches('\r').strip_prefix("data:")).map(|l| l.strip_prefix(' ').unwrap_or(l)).collect::<Vec<_>>().join("\n");
            buf = buf.trim_start_matches(['\r', '\n']).to_string();
            for e in events(&data) {
                match e {
                    Event::Ready => {
                        ready = true;
                        if let Ok(mut c) = live.connected.lock() {
                            c.insert(s.id.clone());
                        }
                        let _ = changed.try_send(String::new());
                    }
                    Event::QueueChanged => {
                        let _ = changed.try_send(s.id.clone());
                    }
                    Event::Close => return ready,
                    Event::Other => {}
                }
            }
        }
    }
    ready
}

/// Keeps a live connection to each of `servers` until the guard is dropped, reconnecting when one
/// drops (5 s after a working one, backing off to a minute when it never came up). `on_change` runs on
/// the main loop with the server's id when its queue changed (and with "" when a connection came up).
pub fn run(servers: Vec<Server>, live: Arc<Live>, on_change: impl Fn(String) + 'static) -> TaskGuard {
    let (tx, rx) = async_channel::bounded::<String>(64);
    let l2 = live.clone();
    let handle = rt::rt().spawn(async move {
        let tasks: Vec<_> = servers
            .into_iter()
            .map(|s| {
                let (live, tx) = (l2.clone(), tx.clone());
                async move {
                    let mut wait = 5u64;
                    loop {
                        let up = session(&s, &live, &tx).await;
                        if let Ok(mut c) = live.connected.lock() {
                            c.remove(&s.id);
                        }
                        let _ = tx.try_send(String::new());
                        wait = if up { 5 } else { (wait * 2).min(60) };
                        tokio::time::sleep(Duration::from_secs(wait)).await;
                    }
                }
            })
            .collect();
        futures_util::future::join_all(tasks).await;
    });
    rt::spawn_local(async move {
        while let Ok(id) = rx.recv().await {
            on_change(id);
        }
    });
    let guard = TaskGuard::from_handle(handle);
    // Forget the connections once stopped.
    let _ = live;
    guard
}
