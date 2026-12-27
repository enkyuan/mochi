//! What a page may do while its controls are operated: it stays where it is, opens no window, and
//! only what reads something is asked of its site. That holds for its frames and workers too.
use super::wire::{Told, Wire};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
    },
    thread::Scope,
    time::Duration,
};

const HOLD: &str = include_str!("hold.js");
/// How the page's own part says what it held back.
const TOLD: &str = "mochiRefused";

/// Addresses that were asked for something else than to be read, and not sent.
pub(super) type Refused = Arc<Mutex<Vec<String>>>;

pub(super) fn list(refused: &Refused) -> MutexGuard<'_, Vec<String>> {
    refused.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn note(refused: &Refused, url: &str) {
    let mut refused = list(refused);
    let url: String = url.chars().take(2048).collect();
    if refused.len() < 256 && !refused.contains(&url) {
        refused.push(url);
    }
}

/// Every frame and worker that starts waits until it is let go, and says what starts in it.
pub(super) fn children() -> Value {
    json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true})
}

/// Hold back what a page, a frame or a worker sends, by its session. `calls` are to be answered
/// for a page to be operated; one of its frames or workers that knows less has no use for them.
pub(super) fn calls(kind: &str) -> Vec<(&'static str, Value)> {
    let hold = match kind {
        "page" | "iframe" => (
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source": HOLD, "runImmediately": true}),
        ),
        _ => ("Runtime.evaluate", json!({"expression": HOLD})),
    };
    let mut calls = vec![("Runtime.addBinding", json!({"name": TOLD}))];
    if matches!(kind, "page" | "iframe") {
        calls.push(("Page.enable", json!({})));
    }
    calls.push(hold);
    // Requests of a worker of one page are the page's.
    if kind != "worker" {
        calls.push(("Fetch.enable", json!({})));
    }
    calls.push(("Target.setAutoAttach", children()));
    calls
}

/// Something new has started. It goes on once it is held back.
pub(super) fn admit(wire: &mut Wire, session: &str, kind: &str) -> Result<()> {
    for (method, params) in calls(kind) {
        wire.send(Some(session), method, params)?;
    }
    release(wire, session)
}

fn release(wire: &mut Wire, session: &str) -> Result<()> {
    wire.send(Some(session), "Runtime.runIfWaitingForDebugger", json!({}))?;
    Ok(())
}

/// Send a request that waits, or say to the page why not.
pub(super) fn answer(wire: &mut Wire, event: &Value, refused: Option<&str>) -> Result<()> {
    let request = json!({"requestId": event["params"]["requestId"]});
    let session = event["sessionId"].as_str();
    match refused {
        None => wire.send(session, "Fetch.continueRequest", request)?,
        Some(reason) => {
            let mut request = request;
            request["errorReason"] = json!(reason);
            wire.send(session, "Fetch.failRequest", request)?
        }
    };
    Ok(())
}

/// Does a request only read something?
pub(super) fn reads(request: &Value) -> bool {
    let method = request["method"].as_str().unwrap_or_default();
    matches!(method, "GET" | "HEAD" | "OPTIONS")
}

/// What the page's own part held back, if that is what an event says.
pub(super) fn held(event: &Value) -> Option<&str> {
    let is_told = event["method"] == "Runtime.bindingCalled" && event["params"]["name"] == TOLD;
    event["params"]["payload"].as_str().filter(|_| is_told)
}

// ----- outside the tab -------------------------------------------------------------------------

/// Only the browser itself says when a page opens a window or starts a worker that tabs can share.
/// One thread listens for all pages: a window is closed before it has asked for anything, and a
/// worker is held back like the page that has started it.
pub(super) struct Door {
    orders: Mutex<Sender<Order>>,
}

/// Hold back the workers of a browser context from now on.
struct Order {
    context: String,
    refused: Refused,
    done: SyncSender<()>,
}

impl Door {
    /// The door is watched until it is dropped.
    pub fn open<'s>(scope: &'s Scope<'s, '_>, browser: &str) -> Result<Door> {
        let mut wire = Wire::to(browser)?;
        let mut watch = Watch::default();
        wire.call(&mut watch, None, "Target.setAutoAttach", children())?;
        let (sender, orders) = mpsc::channel();
        scope.spawn(move || {
            // Pages that find nobody at the door are not operated.
            let _ = watch.keep(wire, orders);
        });
        Ok(Door {
            orders: Mutex::new(sender),
        })
    }

    pub fn hold(&self, context: &str, refused: &Refused) -> Result<()> {
        let (done, is_done) = mpsc::sync_channel(1);
        let order = Order {
            context: context.to_owned(),
            refused: Arc::clone(refused),
            done,
        };
        let orders = self.orders.lock().unwrap_or_else(PoisonError::into_inner);
        let nobody = "the workers of the page cannot be held back";
        orders.send(order).map_err(|_| anyhow!(nobody))?;
        drop(orders);
        is_done
            .recv_timeout(Duration::from_secs(30))
            .map_err(|_| anyhow!(nobody))
    }
}

#[derive(Default)]
struct Watch {
    /// Contexts that have a tab. Every page that is operated has a context of its own, so that a
    /// second one is a window it opens.
    tabs: HashSet<String>,
    /// Workers that tabs can share, by session: their kind and their context.
    workers: HashMap<String, (String, String)>,
    /// The contexts whose workers are held back, and where to say what they ask for.
    held: HashMap<String, Refused>,
}

impl Watch {
    fn keep(mut self, mut wire: Wire, orders: Receiver<Order>) -> Result<()> {
        loop {
            match orders.try_recv() {
                Ok(order) => {
                    self.held.insert(order.context.clone(), order.refused);
                    let here = self.workers.iter().filter(|(_, w)| w.1 == order.context);
                    let here: Vec<_> = here.map(|(s, w)| (s.clone(), w.0.clone())).collect();
                    for (session, kind) in here {
                        admit(&mut wire, &session, &kind)?;
                        // One that has ended meanwhile sends nothing either.
                        let done = json!({"expression": "0"});
                        let _ = wire.call(&mut self, Some(&session), "Runtime.evaluate", done);
                    }
                    let _ = order.done.send(());
                }
                Err(TryRecvError::Disconnected) => return Ok(()),
                Err(TryRecvError::Empty) => {
                    wire.next(&mut self)?;
                }
            }
        }
    }

    /// The list of the page that has started a worker, when it is held back.
    fn list(&self, event: &Value) -> Option<&Refused> {
        let (_, context) = self.workers.get(event["sessionId"].as_str()?)?;
        self.held.get(context)
    }
}

impl Told for Watch {
    fn event(&mut self, wire: &mut Wire, event: &Value) -> Result<()> {
        let params = &event["params"];
        let session = params["sessionId"].as_str().unwrap_or_default();
        if let (Some(url), Some(list)) = (held(event), self.list(event)) {
            note(list, url);
        }
        match event["method"].as_str().unwrap_or_default() {
            "Target.attachedToTarget" => {
                let target = &params["targetInfo"];
                let context = target["browserContextId"].as_str().unwrap_or_default();
                let kind = target["type"].as_str().unwrap_or_default();
                let starts = params["waitingForDebugger"] == true;
                if kind == "page" {
                    let is_first = self.tabs.insert(context.to_owned());
                    if starts && (!is_first || target["openerId"].is_string()) {
                        // As long as it waits, so does the page that opens it. What it asks for
                        // when it goes on waits for an answer that never comes.
                        wire.send(Some(session), "Fetch.enable", json!({}))?;
                        release(wire, session)?;
                        let id = json!({"targetId": target["targetId"]});
                        wire.send(None, "Target.closeTarget", id)?;
                        return Ok(());
                    }
                }
                if matches!(kind, "shared_worker" | "service_worker") {
                    let worker = (kind.to_owned(), context.to_owned());
                    self.workers.insert(session.to_owned(), worker);
                    if self.held.contains_key(context) {
                        return admit(wire, session, kind);
                    }
                }
                release(wire, session)?;
            }
            "Target.detachedFromTarget" => {
                self.workers.remove(session);
            }
            "Fetch.requestPaused" if self.list(event).is_some() => {
                let reads = reads(&params["request"]);
                if let Some(list) = self.list(event).filter(|_| !reads) {
                    note(list, params["request"]["url"].as_str().unwrap_or_default());
                }
                answer(wire, event, (!reads).then_some("BlockedByClient"))?;
            }
            _ => {}
        }
        Ok(())
    }
}
