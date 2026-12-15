// SPDX-License-Identifier: GPL-3.0-only
//! The last connection check of each saved server (ServerStatus.kt), for the Servers list and the
//! profile picture's "connected" badge.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gtk::prelude::*;

use crate::api::test::{self, TestResult};
use crate::data::servers::{self, Server};
use crate::rt;

#[derive(Clone, Debug)]
pub enum Check {
    Checking,
    Done(TestResult),
}

thread_local! {
    static STATE: RefCell<HashMap<String, Check>> = RefCell::new(HashMap::new());
    static GEN: RefCell<HashMap<String, u64>> = RefCell::new(HashMap::new());
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
}

pub fn get(id: &str) -> Option<Check> {
    STATE.with(|s| s.borrow().get(id).cloned())
}

/// Some server answered and accepted its credentials.
pub fn any_connected() -> bool {
    STATE.with(|s| s.borrow().values().any(|c| matches!(c, Check::Done(r) if r.is_ok())))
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

pub fn watch(owner: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|w| w.borrow_mut().push((weak, crate::ui::release::tie(owner, Rc::new(f)))));
}

/// Checks one server again.
pub fn check(server: &Server) {
    let id = server.id.clone();
    let g = GEN.with(|g| {
        let mut g = g.borrow_mut();
        let e = g.entry(id.clone()).or_insert(0);
        *e += 1;
        *e
    });
    STATE.with(|s| s.borrow_mut().insert(id.clone(), Check::Checking));
    changed();
    let s = server.clone();
    rt::spawn_local(async move {
        let r = rt::run(test::run(s, false)).await;
        if GEN.with(|x| x.borrow().get(&id).copied()) == Some(g) {
            STATE.with(|st| st.borrow_mut().insert(id, Check::Done(r)));
            changed();
        }
    });
}

/// Checks every saved server and drops results for servers that are gone.
pub fn refresh() {
    let list = servers::all();
    let ids: Vec<String> = list.iter().map(|s| s.id.clone()).collect();
    STATE.with(|s| s.borrow_mut().retain(|k, _| ids.contains(k)));
    for s in &list {
        check(s);
    }
    changed();
}
