//! The document of every captured page, kept from its first visit. A site may answer each request
//! with another page: cards in another order, another headline. All sizes, the controls and the
//! mirrored file are to show the same one, so that every later visit gets the kept document.
use crate::mirror;
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use headless_chrome::{
    Tab,
    browser::tab::RequestPausedDecision,
    protocol::cdp::{Fetch, Network, Page, types::Event},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use url::Url;

/// Of all documents together. Pages beyond it are asked for again at every size.
const MAX_BYTES: usize = 256 * 1024 * 1024;

/// Whether everything that a page has loaded is from its own address.
const OWN_FILES: &str = "performance.getEntriesByType('resource')\
    .every(r=>/^https?:/.test(r.name)?new URL(r.name).origin===location.origin:true)";

/// From where an address can be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Reach {
    Machine,
    Network,
    Internet,
}

fn reach(ip: IpAddr) -> Reach {
    let ip = ip.to_canonical();
    let is_near = match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            // The last two are shared by providers, and used by some proxies.
            ip.is_private()
                || ip.is_link_local()
                || (a == 100 && b & 0xc0 == 64)
                || (a == 198 && b & 0xfe == 18)
        }
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
    };
    match ip.is_loopback() || ip.is_unspecified() {
        true => Reach::Machine,
        false if is_near => Reach::Network,
        false => Reach::Internet,
    }
}

/// A name that is only known behind a proxy is one of the internet.
fn nearest(url: &Url) -> Reach {
    let found: Vec<SocketAddr> = url.socket_addrs(|| None).unwrap_or_default();
    let reaches = found.iter().map(|at| reach(at.ip()));
    reaches.min().unwrap_or(Reach::Internet)
}

/// What a browser asks for before it goes to a kept document.
pub(crate) fn patterns() -> Value {
    json!([{"resourceType": "Document", "requestStage": "Request"}])
}

struct Document {
    headers: Vec<(String, String)>,
    text: String,
}

#[derive(Default)]
struct Kept {
    /// By the address that answered, without a fragment.
    documents: HashMap<String, Arc<Document>>,
    /// Where the address of a page led.
    led: HashMap<String, String>,
    bytes: usize,
}

#[derive(Default)]
pub(crate) struct Documents {
    kept: Mutex<Kept>,
    /// What answered the latest navigations of the tab, by the number of the document.
    answers: Mutex<HashMap<String, Network::Response>>,
    /// And the cookies that came with it, which the browser only tells apart from the answer.
    cookies: Mutex<HashMap<String, Vec<String>>>,
}

fn key(url: &str) -> String {
    url.split('#').next().unwrap_or_default().to_owned()
}

impl Documents {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn answers(&self) -> MutexGuard<'_, HashMap<String, Network::Response>> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cookies(&self) -> MutexGuard<'_, HashMap<String, Vec<String>>> {
        self.cookies.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From now on, what is kept answers the navigations of a tab.
    pub fn answer_in(self: &Arc<Self>, tab: &Tab) -> Result<()> {
        let documents = Arc::clone(self);
        tab.add_event_listener(Arc::new(move |event: &Event| {
            if let Event::NetworkResponseReceivedExtraInfo(event) = event {
                let lines = cookies(&event.params.headers);
                if !lines.is_empty() {
                    let mut cookies = documents.cookies();
                    // Pictures and scripts send some as well.
                    if cookies.len() > 4096 {
                        cookies.clear();
                    }
                    cookies.insert(event.params.request_id.clone(), lines);
                }
            }
            if let Event::NetworkResponseReceived(event) = event
                && event.params.Type == Network::ResourceType::Document
            {
                let mut answers = documents.answers();
                if answers.len() > 256 {
                    answers.clear();
                }
                let response = event.params.response.clone();
                answers.insert(event.params.loader_id.clone(), response);
            }
        }))?;
        let documents = Arc::clone(self);
        tab.enable_request_interception(Arc::new(
            move |_, _, event: Fetch::events::RequestPausedEvent| {
                let request = &event.params.request;
                let answer = (request.method == "GET")
                    .then(|| documents.answer(&event.params.request_id, &request.url))
                    .flatten();
                match answer.map(serde_json::from_value) {
                    Some(Ok(answer)) => RequestPausedDecision::Fulfill(answer),
                    _ => RequestPausedDecision::Continue(None),
                }
            },
        ))?;
        let patterns: Vec<Fetch::RequestPattern> = serde_json::from_value(patterns())?;
        tab.enable_fetch(Some(&patterns), None)?;
        Ok(())
    }

    /// Keep the document that a tab shows for a page. A page may load itself again, as after a
    /// check of the browser: it is the last one that counts.
    pub fn keep(&self, tab: &Tab, page: &Url) -> Result<()> {
        let frame = tab.call_method(Page::GetFrameTree(None))?.frame_tree.frame;
        let answers = std::mem::take(&mut *self.answers());
        let mut cookies = std::mem::take(&mut *self.cookies());
        let response = answers
            .get(&frame.loader_id)
            .context("its answer was not seen")?;
        let address = key(&response.url);
        if self.kept().documents.contains_key(&address) {
            self.kept().led.insert(key(page.as_str()), address);
            return Ok(());
        }
        ensure!(response.status == 200, "HTTP {}", response.status);
        ensure!(response.mime_type.contains("html"), "not HTML");
        let mut headers = headers(response);
        // A control is operated in a profile of its own, and its site may want to see them.
        let cookies = cookies.remove(&frame.loader_id).unwrap_or_default();
        headers.extend(cookies.into_iter().map(|line| ("set-cookie".into(), line)));
        ensure!(!asks_for_the_size(&headers), "it depends on the window");
        // The browser takes a kept document for one of the internet, which may not load from the
        // network it is in. Only a page of this machine may still load from its own address.
        match nearest(&Url::parse(&response.url)?) {
            Reach::Internet => {}
            Reach::Network => bail!("it is on a private network"),
            Reach::Machine => ensure!(
                tab.evaluate(OWN_FILES, false)?.value == Some(json!(true)),
                "it is on this machine and loads from another address"
            ),
        }
        // The browser gives it as text. In another encoding the file would not say what it is in.
        let encoding = tab.evaluate("document.characterSet", false)?.value;
        ensure!(encoding == Some(json!("UTF-8")), "not in UTF-8");
        let body = tab.call_method(Network::GetResponseBody {
            request_id: frame.loader_id,
        })?;
        ensure!(!body.base_64_encoded, "not a text");
        let size = body.body.len();
        ensure!(size as u64 <= mirror::MAX_BODY, "too large");
        let mut kept = self.kept();
        ensure!(
            kept.bytes + size <= MAX_BYTES,
            "too many documents are kept already"
        );
        kept.bytes += size;
        kept.led.insert(key(page.as_str()), address.clone());
        let document = Document {
            headers,
            text: body.body,
        };
        kept.documents.insert(address, Arc::new(document));
        Ok(())
    }

    pub fn has(&self, url: &str) -> bool {
        self.kept().documents.contains_key(&key(url))
    }

    /// The answer to a request that waits, as `Fetch.fulfillRequest` takes it.
    pub fn answer(&self, request: &str, url: &str) -> Option<Value> {
        let document = self.kept().documents.get(&key(url)).cloned()?;
        let headers = document.headers.iter();
        let headers = headers.map(|(name, value)| json!({"name": name, "value": value}));
        Some(json!({
            "requestId": request,
            "responseCode": 200,
            "responseHeaders": headers.collect::<Vec<_>>(),
            "body": base64::engine::general_purpose::STANDARD.encode(&document.text),
        }))
    }

    /// The document of a page, whatever address it was asked for at.
    pub fn text(&self, page: &Url) -> Option<String> {
        let address = self.kept().led.get(&key(page.as_str()))?.clone();
        self.at(&address)
    }

    /// The document that this address itself answered with.
    pub fn at(&self, url: &str) -> Option<String> {
        Some(self.kept().documents.get(&key(url))?.text.clone())
    }
}

fn cookies(headers: &Network::Headers) -> Vec<String> {
    let all = headers.0.as_ref().and_then(Value::as_object);
    all.into_iter()
        .flatten()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .flat_map(|(_, value)| value.as_str().unwrap_or_default().lines())
        .map(str::to_owned)
        .collect()
}

/// The headers that a kept document is answered with. Its text is neither packed nor in parts any
/// more, and its cookies are told apart.
fn headers(response: &Network::Response) -> Vec<(String, String)> {
    let all = response.headers.0.as_ref().and_then(Value::as_object);
    let mut out = Vec::new();
    for (name, value) in all.into_iter().flatten() {
        let name = name.to_ascii_lowercase();
        let is_left_out = matches!(
            name.as_str(),
            "content-encoding"
                | "content-length"
                | "content-type"
                | "transfer-encoding"
                | "set-cookie"
                | "clear-site-data"
        );
        if is_left_out || name.starts_with(':') {
            continue;
        }
        // A header that came several times has a line for each.
        for line in value.as_str().unwrap_or_default().lines() {
            out.push((name.clone(), line.to_owned()));
        }
    }
    out.push(("content-type".into(), "text/html; charset=utf-8".into()));
    out
}

/// Whether the browser is asked to say how large its window is: then every size has its own page.
fn asks_for_the_size(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        let value = value.to_ascii_lowercase();
        matches!(name.as_str(), "accept-ch" | "critical-ch" | "vary")
            && (value.split(',').map(str::trim)).any(|hint| {
                let hint = hint.strip_prefix("sec-ch-").unwrap_or(hint);
                matches!(hint, "viewport-width" | "viewport-height" | "width")
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_depends_on_the_window_is_told_by_its_headers() {
        let of = |name: &str, value: &str| asks_for_the_size(&[(name.into(), value.into())]);
        assert!(of("accept-ch", "Sec-CH-UA, Sec-CH-Viewport-Width"));
        assert!(of("vary", "Accept-Encoding, viewport-width"));
        assert!(!of(
            "accept-ch",
            "Sec-CH-UA-Platform, Sec-CH-Prefers-Color-Scheme"
        ));
        assert!(!of("x-width", "width"));
    }

    #[test]
    fn an_address_tells_from_where_it_is_reached() {
        let of = |url: &str| nearest(&Url::parse(url).unwrap());
        for here in [
            "http://127.0.0.1:3000/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
        ] {
            assert_eq!(of(here), Reach::Machine, "{here}");
        }
        for near in [
            "http://192.168.1.4/",
            "https://10.0.0.1/",
            "http://[fd00::1]/",
            "http://100.100.0.1/",
        ] {
            assert_eq!(of(near), Reach::Network, "{near}");
        }
        for far in [
            "https://1.1.1.1/",
            "https://[2606:4700::1111]/",
            "https://no-such-name.invalid/",
        ] {
            assert_eq!(of(far), Reach::Internet, "{far}");
        }
    }

    #[test]
    fn a_kept_document_says_nothing_of_how_it_was_sent() {
        let response: Network::Response = serde_json::from_value(json!({
            "url": "https://a.test/", "status": 200, "statusText": "", "mimeType": "text/html",
            "charset": "", "connectionReused": false, "connectionId": 0.0, "encodedDataLength": 0.0,
            "securityState": "secure",
            "headers": {
                "Content-Encoding": "br", "Content-Type": "text/html", "Set-Cookie": "a=1",
                "Link": "</a.css>\n</b.css>", ":status": "200",
            },
        }))
        .unwrap();
        let line = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        assert_eq!(
            headers(&response),
            [
                line("link", "</a.css>"),
                line("link", "</b.css>"),
                line("content-type", "text/html; charset=utf-8"),
            ]
        );
    }
}
