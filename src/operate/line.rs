//! One tab of its own in the browser, from the moment it opens to its end.
use super::{
    guard::{self, Refused},
    wire::{Told, Wire},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use url::Url;

use crate::{
    documents::{self, Documents},
    evidence::Viewport,
    mirror,
    pace::Seen,
};

/// How long a document may take until it is read.
const READ: Duration = Duration::from_secs(45);

pub(super) struct Line<'a> {
    wire: Wire,
    tab: Tab<'a>,
    /// The browser profile that the tab has for itself.
    context: String,
    pointer: Option<(f64, f64)>,
}

struct Tab<'a> {
    session: String,
    /// The number of its main frame.
    main: String,
    /// Is told the address of every file that the page loads.
    saw: &'a (dyn Fn(&str) + Sync),
    /// The documents that the snapshots show.
    documents: &'a Documents,
    /// Documents of the main frame that are read, and what the server answered for each.
    read: HashSet<String>,
    answers: HashMap<String, Seen>,
    /// The site, once the page stays where it is.
    guard: Option<Url>,
    traffic: Traffic,
}

/// What the page asked the network for since a control was operated.
#[derive(Default)]
struct Traffic {
    /// Requests without an answer, by number: the address without its query.
    open: HashMap<String, String>,
    /// Addresses that take too long to be waited for.
    slow: HashSet<String>,
    refused: Refused,
    /// Where the page would have gone, or what it would have opened.
    left: Option<String>,
}

impl<'a> Line<'a> {
    /// Open an empty tab. It goes when the line does.
    pub fn open(
        browser: &str,
        saw: &'a (dyn Fn(&str) + Sync),
        documents: &'a Documents,
    ) -> Result<Line<'a>> {
        struct Nobody;
        impl Told for Nobody {
            fn event(&mut self, _: &mut Wire, _: &Value) -> Result<()> {
                Ok(())
            }
        }
        let mut wire = Wire::to(browser)?;
        let mut ask = |method: &str, params: Value, name: &str| -> Result<String> {
            let answer = wire.call(&mut Nobody, None, method, params)?;
            let text = answer[name].as_str().context("no tab")?;
            Ok(text.to_owned())
        };
        let context = ask(
            "Target.createBrowserContext",
            json!({"disposeOnDetach": true}),
            "browserContextId",
        )?;
        let target = ask(
            "Target.createTarget",
            json!({"url": "about:blank", "browserContextId": context}),
            "targetId",
        )?;
        let session = ask(
            "Target.attachToTarget",
            json!({"targetId": target, "flatten": true}),
            "sessionId",
        )?;
        let mut line = Line {
            wire,
            tab: Tab {
                session,
                main: String::new(),
                saw,
                documents,
                read: HashSet::new(),
                answers: HashMap::new(),
                guard: None,
                traffic: Traffic::default(),
            },
            context,
            pointer: None,
        };
        line.ask_browser(
            "Browser.setDownloadBehavior",
            json!({"behavior": "deny", "browserContextId": line.context}),
        )
        .context("refuse downloads")?;
        line.call("Page.enable", json!({}))?;
        let tree = line.call("Page.getFrameTree", json!({}))?;
        let main = tree["frameTree"]["frame"]["id"].as_str();
        line.tab.main = main.context("no main frame")?.to_owned();
        line.call("Page.setLifecycleEventsEnabled", json!({"enabled": true}))?;
        line.call("Network.enable", json!({}))?;
        line.call(
            "Page.setInterceptFileChooserDialog",
            json!({"enabled": true}),
        )?;
        // Pages behind a link that the pointer comes near are not loaded ahead. Not every browser
        // knows this.
        let _ = line.call("Page.setPrerenderingAllowed", json!({"isAllowed": false}));
        Ok(line)
    }

    /// Close the tab and everything that belongs to it.
    pub fn close(mut self) {
        let context = json!({"browserContextId": self.context});
        // The browser does it as well when the line has gone.
        let _ = self.ask_browser("Target.disposeBrowserContext", context);
    }

    fn ask_browser(&mut self, method: &str, params: Value) -> Result<Value> {
        self.wire.call(&mut self.tab, None, method, params)
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let session = self.tab.session.clone();
        self.wire
            .call(&mut self.tab, Some(&session), method, params)
    }

    pub fn resize(&mut self, viewport: &Viewport) -> Result<()> {
        let (width, height) = (viewport.width, viewport.height);
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": width, "height": height, "deviceScaleFactor": 1, "mobile": false}),
        )?;
        self.call(
            "Emulation.setFocusEmulationEnabled",
            json!({"enabled": true}),
        )?;
        Ok(())
    }

    /// Go to an address and wait until its document is read. Returns what the server answered, if
    /// it was asked.
    pub fn go(&mut self, url: &Url) -> Result<Option<Seen>> {
        if self.tab.documents.has(url.as_str()) {
            let patterns = documents::patterns();
            self.call("Fetch.enable", json!({"patterns": patterns}))?;
        }
        let going = self.call("Page.navigate", json!({"url": url.as_str()}))?;
        let loader = going["loaderId"].as_str().map(str::to_owned);
        if let Some(error) = going["errorText"].as_str() {
            // An error status without a body is a failed navigation to Chrome. What the server
            // answered can come a moment after.
            let end = Instant::now() + Duration::from_millis(500);
            while let Some(loader) = &loader
                && Instant::now() < end
            {
                match self.tab.answers.get(loader) {
                    Some(seen) if seen.status >= 400 => return Ok(Some(seen.clone())),
                    _ => drop(self.wire.next(&mut self.tab)?),
                }
            }
            bail!("navigation failed: {error}");
        }
        ensure!(
            going["isDownload"] != true,
            "navigation returned a download"
        );
        let Some(loader) = loader else {
            return Ok(None);
        };
        let end = Instant::now() + READ;
        while !self.tab.read.contains(&loader) {
            ensure!(Instant::now() < end, "document readiness deadline exceeded");
            self.wire.next(&mut self.tab)?;
        }
        Ok(self.tab.answers.get(&loader).cloned())
    }

    /// From here on the page stays where it is, and only reads.
    pub fn guard(&mut self, site: Url, door: &guard::Door) -> Result<()> {
        // What a page asks for goes past its service worker, so that all of it is seen here.
        self.call("Network.setBypassServiceWorker", json!({"bypass": true}))?;
        self.tab.guard = Some(site);
        for (method, params) in guard::calls("page") {
            self.call(method, params)?;
        }
        door.hold(&self.context, &self.tab.traffic.refused)?;
        // Everything that the page has started so far is held back when this is answered.
        self.evaluate("''").map(drop)
    }

    // ----- what the page asks for --------------------------------------------------------------

    /// What was asked for so far was not for the next step.
    pub fn begin(&mut self) {
        let traffic = &mut self.tab.traffic;
        traffic.open.clear();
        guard::list(&traffic.refused).clear();
        traffic.left = None;
    }

    /// Where the page would have gone since, or what it would have opened.
    pub fn left(&mut self) -> Option<String> {
        self.tab.traffic.left.take()
    }

    /// What the site was asked for since and did not get.
    pub fn refused(&self) -> Vec<String> {
        let refused = guard::list(&self.tab.traffic.refused);
        let own = |url: &&String| {
            let site = self.tab.guard.as_ref();
            // An address of a socket is one of the site too.
            let url = url.replacen("ws", "http", usize::from(url.starts_with("ws")));
            Url::parse(&url).is_ok_and(|url| site.is_some_and(|s| mirror::same_site(&url, s)))
        };
        refused.iter().filter(own).take(32).cloned().collect()
    }

    /// Wait for what the page has asked for, until `end` at the latest. `false`: nothing was open.
    pub fn arrived(&mut self, end: Instant) -> Result<bool> {
        if self.tab.traffic.open.is_empty() {
            return Ok(false);
        }
        while !self.tab.traffic.open.is_empty() {
            if Instant::now() >= end {
                let traffic = &mut self.tab.traffic;
                let late: Vec<String> = traffic.open.drain().map(|(_, url)| url).collect();
                traffic.slow.extend(late);
                return Ok(false);
            }
            self.wire.next(&mut self.tab)?;
        }
        Ok(true)
    }

    // ----- a visitor ---------------------------------------------------------------------------

    /// The text that an expression gives, or promises.
    pub fn evaluate(&mut self, expression: &str) -> Result<String> {
        let answer = self.call(
            "Runtime.evaluate",
            json!({"expression": expression, "awaitPromise": true, "returnByValue": true}),
        )?;
        if let Some(text) = answer["result"]["value"].as_str() {
            return Ok(text.to_owned());
        }
        let error = &answer["exceptionDetails"]["exception"]["description"];
        bail!("{}", error.as_str().unwrap_or("no answer"))
    }

    fn mouse(&mut self, kind: &str, x: f64, y: f64, button: &str) -> Result<()> {
        let clicks = u8::from(button != "none");
        self.call(
            "Input.dispatchMouseEvent",
            json!({"type": kind, "x": x, "y": y, "button": button, "clickCount": clicks}),
        )?;
        self.pointer = Some((x, y));
        Ok(())
    }

    pub fn point(&mut self, x: f64, y: f64) -> Result<()> {
        if self.pointer == Some((x, y)) {
            return Ok(());
        }
        self.mouse("mouseMoved", x, y, "none")
    }

    /// Like a hand does it: some scripts only react to a pointer that moves inside.
    pub fn enter(&mut self, x: f64, y: f64) -> Result<()> {
        self.point(x - 1.0, y)?;
        self.point(x, y)
    }

    pub fn click(&mut self, x: f64, y: f64) -> Result<()> {
        self.point(x, y)?;
        self.mouse("mousePressed", x, y, "left")?;
        self.mouse("mouseReleased", x, y, "left")
    }

    pub fn escape(&mut self) -> Result<()> {
        for kind in ["keyDown", "keyUp"] {
            self.call(
                "Input.dispatchKeyEvent",
                json!({"type": kind, "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27}),
            )?;
        }
        Ok(())
    }
}

impl Tab<'_> {
    /// The kept document that a request before the guard gets.
    fn kept(&self, params: &Value) -> Option<Value> {
        let request = &params["request"];
        if self.guard.is_some() || request["method"] != "GET" {
            return None;
        }
        self.documents
            .answer(params["requestId"].as_str()?, request["url"].as_str()?)
    }

    /// Why a request is not sent, or `None`.
    fn refuse(&mut self, params: &Value) -> Option<&'static str> {
        self.guard.as_ref()?;
        let url = params["request"]["url"].as_str().unwrap_or_default();
        let is_document = params["resourceType"] == "Document";
        // The page stays as if nothing had been asked, and so does a frame in it.
        if is_document && params["frameId"] == self.main.as_str() {
            self.traffic.left = Some(url.to_owned());
            return Some("Aborted");
        }
        if guard::reads(&params["request"]) {
            return None;
        }
        guard::note(&self.traffic.refused, url);
        Some(if is_document {
            "Aborted"
        } else {
            "BlockedByClient"
        })
    }
}

impl Told for Tab<'_> {
    fn event(&mut self, wire: &mut Wire, event: &Value) -> Result<()> {
        let params = &event["params"];
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        if let Some(url) = guard::held(event) {
            guard::note(&self.traffic.refused, url);
        }
        match event["method"].as_str().unwrap_or_default() {
            "Fetch.requestPaused" if let Some(answer) = self.kept(params) => {
                let session = event["sessionId"].as_str();
                wire.send(session, "Fetch.fulfillRequest", answer)?;
            }
            "Fetch.requestPaused" => {
                let refused = self.refuse(params);
                guard::answer(wire, event, refused)?;
            }
            // A frame of another site, or a worker.
            "Target.attachedToTarget" => {
                let session = text(&params["sessionId"]);
                guard::admit(wire, &session, &text(&params["targetInfo"]["type"]))?;
            }
            "Page.windowOpen" if self.guard.is_some() => {
                let url = text(&params["url"]);
                self.traffic.left.get_or_insert(url);
            }
            "Page.lifecycleEvent"
                if params["name"] == "DOMContentLoaded"
                    && params["frameId"] == self.main.as_str() =>
            {
                self.read.insert(text(&params["loaderId"]));
            }
            "Network.responseReceived" => {
                (self.saw)(&text(&params["response"]["url"]));
                let is_main = params["frameId"] == self.main.as_str();
                if params["type"] == "Document"
                    && is_main
                    && let Ok(response) = serde_json::from_value(params["response"].clone())
                {
                    let seen = Seen::visit(&response);
                    self.answers.insert(text(&params["loaderId"]), seen);
                }
            }
            "Network.requestWillBeSent" => {
                // What decides how the page looks; streams and beacons never end.
                let kind = params["type"].as_str().unwrap_or_default();
                let url = text(&params["request"]["url"]);
                let url = url.split('?').next().unwrap_or_default();
                if ["Script", "Fetch", "XHR", "Stylesheet", "Image", "Font"].contains(&kind)
                    && !self.traffic.slow.contains(url)
                {
                    let id = text(&params["requestId"]);
                    self.traffic.open.insert(id, url.to_owned());
                }
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                self.traffic.open.remove(&text(&params["requestId"]));
            }
            _ => {}
        }
        Ok(())
    }
}
