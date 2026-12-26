//! A line of its own to one tab. Every call through `headless_chrome` waits about a tenth of a
//! second for its socket, and to operate a control takes ten of them. This one also keeps the
//! page where it is, and knows what it still waits for.
use anyhow::{Context, Result, bail, ensure};
use headless_chrome::Browser;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::ErrorKind,
    net::TcpStream,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig, stream::MaybeTlsStream};
use url::Url;

use crate::mirror;

/// The longest that one call may take.
const ANSWER: Duration = Duration::from_secs(45);
/// How long the socket is listened to at a time.
const LISTEN: Duration = Duration::from_millis(20);

pub(super) struct Line {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    session: Option<String>,
    calls: u64,
    guard: Option<Guard>,
    pub traffic: Traffic,
    pointer: Option<(f64, f64)>,
}

/// The page stays, and only what reads something is asked of its site.
struct Guard {
    main: String,
    site: Url,
}

/// What the page asked the network for since a control was operated.
#[derive(Default)]
pub(super) struct Traffic {
    /// Requests without an answer, by number: the address without its query.
    open: HashMap<String, String>,
    /// Addresses that take too long to be waited for.
    slow: HashSet<String>,
    pub refused: Vec<String>,
    /// Where the page would have gone.
    pub left: Option<String>,
}

impl Traffic {
    /// What was asked for so far was not for the next step.
    pub fn begin(&mut self) {
        self.open.clear();
        self.refused.clear();
        self.left = None;
    }
}

impl Line {
    pub fn to(browser: &Browser, tab: &str) -> Result<Line> {
        let config = WebSocketConfig::default()
            .max_message_size(None)
            .max_frame_size(None);
        let address = browser.get_ws_url();
        let (mut socket, _) =
            tungstenite::client::connect_with_config(address.as_str(), Some(config), 3)
                .context("connect to the browser")?;
        match socket.get_mut() {
            MaybeTlsStream::Plain(stream) => {
                stream.set_read_timeout(Some(LISTEN))?;
                stream.set_nodelay(true)?;
            }
            _ => bail!("the browser is not on this machine"),
        }
        let mut line = Line {
            socket,
            session: None,
            calls: 0,
            guard: None,
            traffic: Traffic::default(),
            pointer: None,
        };
        let attached = line.call(
            "Target.attachToTarget",
            json!({"targetId": tab, "flatten": true}),
        )?;
        let session = attached["sessionId"].as_str().context("no session")?;
        line.session = Some(session.to_owned());
        Ok(line)
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        self.calls += 1;
        let mut message = json!({"id": self.calls, "method": method, "params": params});
        if let Some(session) = &self.session {
            message["sessionId"] = json!(session);
        }
        self.socket.send(Message::text(message.to_string()))?;
        Ok(self.calls)
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params)?;
        let end = Instant::now() + ANSWER;
        loop {
            if let Some(mut message) = self.listen()?
                && message["id"] == id
            {
                let error = &message["error"]["message"];
                ensure!(error.is_null(), "{method}: {error}");
                return Ok(message["result"].take());
            }
            ensure!(Instant::now() < end, "{method}: no answer in {ANSWER:?}");
        }
    }

    /// The next answer, once every event before it is dealt with.
    fn listen(&mut self) -> Result<Option<Value>> {
        let message = match self.socket.read() {
            Ok(Message::Text(text)) => text,
            Ok(_) => return Ok(None),
            Err(tungstenite::Error::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error).context("the browser is gone"),
        };
        let message: Value = serde_json::from_str(&message)?;
        if message["id"].is_u64() {
            return Ok(Some(message));
        }
        self.event(&message)?;
        Ok(None)
    }

    /// From here on the page stays where it is.
    pub fn guard(&mut self, site: Url) -> Result<()> {
        self.call("Page.enable", json!({}))?;
        let tree = self.call("Page.getFrameTree", json!({}))?;
        let main = tree["frameTree"]["frame"]["id"].as_str();
        self.guard = Some(Guard {
            main: main.context("no main frame")?.to_owned(),
            site,
        });
        self.call("Network.enable", json!({}))?;
        self.call("Fetch.enable", json!({}))?;
        Ok(())
    }

    fn event(&mut self, event: &Value) -> Result<()> {
        let params = &event["params"];
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        match event["method"].as_str().unwrap_or_default() {
            "Fetch.requestPaused" => {
                let request = json!({"requestId": params["requestId"]});
                match self.refuse(params) {
                    None => self.send("Fetch.continueRequest", request)?,
                    Some(reason) => {
                        let mut request = request;
                        request["errorReason"] = json!(reason);
                        self.send("Fetch.failRequest", request)?
                    }
                };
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

    /// Why a request is not sent, or `None`.
    fn refuse(&mut self, params: &Value) -> Option<&'static str> {
        let guard = self.guard.as_ref()?;
        let url = params["request"]["url"].as_str().unwrap_or_default();
        if params["resourceType"] == "Document" && params["frameId"] == guard.main.as_str() {
            self.traffic.left = Some(url.to_owned());
            // The page stays as if nothing had been asked.
            return Some("Aborted");
        }
        let method = params["request"]["method"].as_str().unwrap_or_default();
        if matches!(method, "GET" | "HEAD" | "OPTIONS") {
            return None;
        }
        let own = Url::parse(url).is_ok_and(|url| mirror::same_site(&url, &guard.site));
        let url: String = url.chars().take(2048).collect();
        if own && self.traffic.refused.len() < 32 && !self.traffic.refused.contains(&url) {
            self.traffic.refused.push(url);
        }
        Some("BlockedByClient")
    }

    /// Wait for what the page has asked for, until `end` at the latest. `false`: nothing was open.
    pub fn arrived(&mut self, end: Instant) -> Result<bool> {
        if self.traffic.open.is_empty() {
            return Ok(false);
        }
        while !self.traffic.open.is_empty() {
            if Instant::now() >= end {
                let late: Vec<String> = self.traffic.open.drain().map(|(_, url)| url).collect();
                self.traffic.slow.extend(late);
                return Ok(false);
            }
            self.listen()?;
        }
        Ok(true)
    }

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
