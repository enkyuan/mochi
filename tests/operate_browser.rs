//! The controls of a page are operated in a real browser: what each shows is stored, and the page
//! stays where it is. Only loopback servers, no remote services.
use axum::{Json, Router, extract::State as Shared, response::Html, routing::any, routing::get};
use mochi::{
    crawl,
    evidence::{
        self, Capture, Content, Node, Viewport,
        operated::{self, Action, Ends, Operated, State},
    },
    operate,
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Serve on a free port of this machine; the address ends with a slash.
async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

/// Capture one page at two sizes, controls included.
async fn capture(url: String, out: PathBuf) {
    let done = move || capture_pages(&url, &out, 1, &["1440x900", "375x812"]);
    tokio::task::spawn_blocking(done).await.unwrap();
}

fn capture_pages(url: &str, out: &Path, max_pages: usize, sizes: &[&str]) {
    let options = crawl::Options {
        max_pages,
        extract: false,
        keep_trackers: false,
        ignore_robots: false,
    };
    let sizes: Vec<Viewport> = sizes.iter().map(|v| v.parse().unwrap()).collect();
    let report = crawl::clone_with_controls(
        url,
        out,
        &options,
        &crawl::PipelineOptions::default(),
        &evidence::CaptureOptions { viewports: sizes },
        &operate::Options::default(),
    )
    .unwrap();
    assert!(report.failures.is_empty(), "{:?}", report.failures);
}

/// A few files, and a server for them that writes down what it is asked for and what its sockets
/// are told.
struct Site {
    port: u16,
    asked: Arc<Mutex<Vec<String>>>,
}

type Files = &'static [(&'static str, &'static str)];

impl Site {
    fn serve(files: Files) -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let log = Arc::clone(&asked);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let log = Arc::clone(&log);
                std::thread::spawn(move || drop(answer(stream, files, &log)));
            }
        });
        Site { port, asked }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// Everything that was not only read.
    fn sent(&self) -> Vec<String> {
        let mut asked = self.asked.lock().unwrap().clone();
        asked.retain(|a| !a.starts_with("GET "));
        asked.sort();
        asked.dedup();
        asked
    }
}

fn answer(mut stream: TcpStream, files: Files, asked: &Mutex<Vec<String>>) -> std::io::Result<()> {
    let note = |what: String| asked.lock().unwrap().push(what);
    // A request for a socket is read by the one who opens it.
    let mut head = [0; 2048];
    let length = stream.peek(&mut head)?;
    if length == 0 {
        // Opened in advance, and not needed.
        return Ok(());
    }
    let head = String::from_utf8_lossy(&head[..length]).into_owned();
    let mut words = head.split(' ');
    let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    if head.to_lowercase().contains("upgrade: websocket") {
        let mut socket = tungstenite::accept(stream).map_err(std::io::Error::other)?;
        while let Ok(message) = socket.read() {
            if message.is_text() {
                note(format!("SOCKET {path} {message}"));
            }
        }
        return Ok(());
    }
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let line = line.trim().to_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(n) = line.strip_prefix("content-length:") {
            length = n.trim().parse().unwrap_or(0);
        }
    }
    reader.read_exact(&mut vec![0; length])?;
    note(format!("{method} {path}"));
    let file = files.iter().find(|(name, _)| *name == path);
    let body = file.map_or("", |(_, body)| *body);
    let kind = match path.ends_with(".js") {
        true => "text/javascript",
        false => "text/html; charset=utf-8",
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A snapshot and what its controls did.
struct Page {
    capture: Capture,
    out: Operated,
}

impl Page {
    fn load(root: &Path, size: &str) -> Page {
        Page::nth(root, 0, size)
    }

    fn nth(root: &Path, page: usize, size: &str) -> Page {
        let snapshot = format!("reconstruction/pages/page-{page:05}-{size}.json");
        let capture = evidence::load(root, Path::new(&snapshot)).unwrap();
        let out = operated::load(root, Path::new(&snapshot)).unwrap().unwrap();
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        Page { capture, out }
    }

    fn node(&self, id: usize) -> &Node {
        let own = id.checked_sub(self.capture.nodes.len());
        own.map_or_else(|| &self.capture.nodes[id], |own| &self.out.nodes[own])
    }

    fn attribute(&self, id: usize, name: &str) -> Option<&str> {
        match &self.node(id).content {
            Content::Element { attributes, .. } => {
                let found = attributes.iter().find(|a| a.name == name);
                found.map(|a| a.value.as_str())
            }
            Content::Text { .. } => None,
        }
    }

    /// The text in a node, new nodes included.
    fn text(&self, id: usize) -> String {
        let total = self.capture.nodes.len() + self.out.nodes.len();
        let within = |mut node: usize| {
            while node != id {
                match self.node(node).parent {
                    Some(parent) => node = parent,
                    None => return false,
                }
            }
            true
        };
        let texts = (0..total).filter(|&n| within(n)).filter_map(|n| {
            let Content::Text { value } = &self.node(n).content else {
                return None;
            };
            // What a control adds inside is not what it says.
            (n < self.capture.nodes.len() || id >= self.capture.nodes.len()).then_some(value.trim())
        });
        texts
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn name(&self, id: usize) -> String {
        let said = ["aria-label", "title", "name", "aria-labelledby"]
            .iter()
            .find_map(|a| self.attribute(id, a));
        let text = Some(self.text(id)).filter(|t| !t.is_empty());
        text.filter(|_| self.attribute(id, "aria-label").is_none())
            .unwrap_or_else(|| said.unwrap_or_default().to_owned())
    }

    fn states(&self, name: &str, action: Action) -> Vec<&State> {
        let mut states: Vec<&State> = self.out.states.iter().collect();
        states.retain(|s| s.action == action && self.name(s.control) == name);
        states
    }

    /// The only state of a control, by its name.
    fn state(&self, name: &str, action: Action) -> &State {
        let states = self.states(name, action);
        assert_eq!(states.len(), 1, "{name}: {:#?}", self.summary());
        states[0]
    }

    /// What a state adds, in words.
    fn added(&self, state: &State) -> Vec<String> {
        state.added.iter().map(|a| self.text(a.node)).collect()
    }

    fn changed<'s>(
        &self,
        state: &'s State,
        attribute: &str,
    ) -> Vec<(Option<&'s str>, Option<&'s str>)> {
        let changes = state.changed.iter().filter(|c| c.attribute == attribute);
        changes
            .map(|c| (c.before.as_deref(), c.after.as_deref()))
            .collect()
    }

    fn skipped(&self, name: &str) -> Vec<&str> {
        let skipped = self
            .out
            .skipped
            .iter()
            .filter(|s| self.name(s.control) == name);
        skipped.map(|s| s.why.as_str()).collect()
    }

    fn summary(&self) -> Vec<String> {
        let state = |s: &State| {
            let name = self.name(s.control);
            format!("{name:?} {:?} {:?} {:?}", s.action, s.ends, self.added(s))
        };
        let skipped = |s: &operated::Skipped| format!("{:?}: {}", self.name(s.control), s.why);
        (self.out.states.iter().map(state))
            .chain(self.out.skipped.iter().map(skipped))
            .collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires installed Chrome; run cargo test --test operate_browser -- --ignored"]
async fn what_the_controls_of_a_page_show_is_stored() {
    let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/site");
    let url = serve(mochi::serve::router(site)).await;
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("clone");
    capture(format!("{url}menus/"), out.clone()).await;
    let summary = evidence::inspect(&out).unwrap();
    assert_eq!(summary.operated.len(), 2);

    let page = Page::load(&out, "1440x900");
    println!("{:#?}", page.summary());
    // Made by the pointer, in a panel that two controls share, and gone with it.
    let products = page.state("Products", Action::Hover);
    assert_eq!(page.added(products), ["Products Cards Accounts"]);
    assert_eq!(products.ends, Ends::Leave);
    let company = page.state("Company", Action::Hover);
    assert_eq!(page.added(company), ["Company About us Questions Prices"]);
    let class = [(Some("top__panel"), Some("top__panel top__panel--open"))];
    assert_eq!(page.changed(products, "class"), class);
    // The address of a new link is the site's, and its look and its box are written down.
    let link = (0..page.out.nodes.len())
        .map(|own| own + page.capture.nodes.len())
        .find(|&id| page.text(id) == "Accounts" && page.attribute(id, "href").is_some())
        .unwrap();
    assert_eq!(page.attribute(link, "href"), Some("/controls/"));
    let Content::Element { style, bounds, .. } = &page.node(link).content else {
        panic!("a link is an element");
    };
    assert_eq!(page.out.styles[*style]["color"], "rgb(29, 43, 58)");
    assert!(bounds.width > 20.0 && bounds.y > 60.0, "{bounds:?}");

    let sort = page.state("Sort by", Action::Click);
    assert_eq!(page.added(sort), ["Latest Oldest Title"]);
    assert_eq!(
        page.changed(sort, "aria-expanded"),
        [(Some("false"), Some("true"))]
    );
    assert_eq!(sort.ends, Ends::Again);
    // One of several: the way back is the one that was on, and the list changes with it.
    let tiles = page.state("Tiles", Action::Click);
    let Ends::By(rows) = tiles.ends else {
        panic!("{:?}", tiles.ends);
    };
    assert_eq!(page.name(rows), "Rows");
    assert_eq!(
        page.changed(tiles, "class"),
        [(Some("list list--rows"), Some("list list--tiles"))]
    );
    assert!(page.states("Rows", Action::Click).is_empty());
    let vue = page.state("Vue", Action::Click);
    assert_eq!(vue.texts.len(), 1);
    assert_eq!(vue.texts[0].after, "'./Button.vue'");
    let copy = page.state("Copy to clipboard", Action::Click);
    assert!(
        matches!(copy.ends, Ends::Itself(500..3000)),
        "{:?}",
        copy.ends
    );
    assert!(
        copy.copied
            .as_deref()
            .is_some_and(|t| t.contains("./Button.jsx"))
    );
    assert_eq!(
        page.changed(copy, "data-visible"),
        [(Some("false"), Some("true"))]
    );

    assert_eq!(
        page.added(page.state("Actions", Action::Click)),
        ["Rename Duplicate Archive"]
    );
    assert_eq!(
        page.added(page.state("File", Action::Click)),
        ["New Open Print"]
    );
    let popover = page.state("What is this?", Action::Click);
    assert_eq!(
        page.added(popover),
        ["A page made for tests. More controls"]
    );
    assert_eq!(
        page.added(page.state("Help", Action::Hover)),
        ["Ask us anything"]
    );
    // A window over the page covers its button: the way back is inside.
    let profile = page.state("Edit profile", Action::Click);
    assert_eq!(
        page.added(profile),
        ["", "Your profile Change how others see you. Close"]
    );
    let account = page.state("Delete account", Action::Click);
    assert!(page.added(account)[1].starts_with("Delete the account?"));
    let Ends::By(cancel) = account.ends else {
        panic!("{:?}", account.ends);
    };
    assert_eq!(page.name(cancel), "Cancel");
    // Its other button closes it as well.
    let delete = page.state("Delete", Action::Click);
    assert!(delete.closes);
    assert_eq!(
        page.out.states[delete.within.unwrap()].control,
        account.control
    );
    let country = page.state("country", Action::Click);
    assert_eq!(page.added(country), ["Austria Belgium Chile"]);
    let terms = page.state("terms", Action::Click);
    let on = [(Some("false"), Some("true"))];
    assert_eq!(page.changed(terms, "aria-checked"), on);

    // The drawer is only there on a small screen, and what was done at the large size is not
    // done again.
    assert!(page.states("Open menu", Action::Click).is_empty());
    let small = Page::load(&out, "375x812");
    println!("{:#?}", small.summary());
    let drawer = small.state("Open menu", Action::Click);
    assert_eq!(
        small.changed(drawer, "style"),
        [(Some("display: none;"), Some(""))]
    );
    assert_eq!(small.changed(drawer, "inert"), [(None, Some(""))]);
    assert_eq!(small.skipped("Sort by"), ["operated at a larger size"]);
}

const RESTLESS: &str = r##"<!doctype html><html lang="en"><head><title>Restless</title></head><body>
<p id="clock">0</p><div id="stars"><i></i><i></i></div>
<button type="button" id="far">Go to prices</button>
<button type="button" id="window">Open a window</button>
<button type="button" id="post">Like</button>
<form action="/sent" method="post"><button>Order now</button></form>
<a href="/other"><button type="button">Other page</button></a>
<button type="button" id="ask">Remove</button>
<button type="button" id="more" aria-expanded="false">More</button>
<script>
const one = (id) => document.getElementById(id)
// Something always moves.
setInterval(() => { one('clock').textContent = String(Date.now()) }, 40)
const stars = document.querySelectorAll('#stars i')
let n = 0
setInterval(() => { stars[n++ % 2].style.opacity = String(Math.random()) }, 60)
one('far').onclick = () => { location.href = '/prices' }
one('window').onclick = () => { open('/window') }
one('post').onclick = async () => { one('post').textContent = 'Liked'; await fetch('/like', { method: 'POST' }).catch(() => {}) }
one('ask').onclick = () => { if (confirm('Really?')) document.body.replaceChildren() }
one('more').onclick = async () => {
  const text = await (await fetch('/more')).text()
  const shown = one('more').getAttribute('aria-expanded') === 'true'
  one('more').setAttribute('aria-expanded', String(!shown))
  if (shown) one('text').remove()
  else one('more').insertAdjacentHTML('afterend', `<p id="text">${text}</p>`)
}
</script></body></html>"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires installed Chrome; run cargo test --test operate_browser -- --ignored"]
async fn a_page_stays_where_it_is_and_nothing_is_sent() {
    type Asked = Arc<Mutex<Vec<String>>>;
    let asked = Asked::default();
    let app = Router::new()
        .route("/", get(|| async { Html(RESTLESS) }))
        .route("/robots.txt", get(|| async { "User-agent: *\nAllow: /\n" }))
        .route("/favicon.ico", get(|| async { vec![0u8] }))
        .route(
            "/more",
            get(|| async {
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                "Loaded when it is asked for"
            }),
        )
        .fallback(any(
            |Shared(asked): Shared<Asked>, method: axum::http::Method, uri: axum::http::Uri| async move {
                asked.lock().unwrap().push(format!("{method} {}", uri.path()));
                (axum::http::StatusCode::NOT_FOUND, Json(()))
            },
        ))
        .with_state(asked.clone());
    let url = serve(app).await;
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("clone");
    capture(url.clone(), out.clone()).await;
    let asked = asked.lock().unwrap().clone();
    let sent = ["/like", "/sent", "/prices", "/window", "/other"];
    assert!(
        !asked
            .iter()
            .any(|a| sent.iter().any(|s| a.ends_with(s)) || a.starts_with("POST")),
        "{asked:?}"
    );

    let page = Page::load(&out, "1440x900");
    println!("{:#?}", page.summary());
    let far = page.state("Go to prices", Action::Click);
    assert_eq!(far.left, Some(format!("{url}prices")));
    let window = page.state("Open a window", Action::Click);
    assert_eq!(window.left, Some(format!("{url}window")));
    let like = page.state("Like", Action::Click);
    assert_eq!(like.refused, [format!("{url}like")]);
    assert_eq!(like.texts[0].after, "Liked");
    assert_eq!(page.skipped("Order now"), ["submits a form"]);
    assert_eq!(page.skipped("Other page"), ["follows a link"]);
    // Nobody confirms.
    assert!(page.states("Remove", Action::Click).is_empty());
    let more = page.state("More", Action::Click);
    assert_eq!(page.added(more), ["Loaded when it is asked for"]);
    // What moves by itself is nobody's doing.
    for state in &page.out.states {
        let moving = |id: usize| {
            let mut at = Some(id);
            while let Some(node) = at {
                if matches!(page.attribute(node, "id"), Some("clock" | "stars")) {
                    return true;
                }
                at = page.node(node).parent;
            }
            false
        };
        assert!(!state.changed.iter().any(|c| moving(c.node)), "{state:?}");
        assert!(!state.texts.iter().any(|t| moving(t.node)), "{state:?}");
    }
}

const SENDS: &str = r##"<!doctype html><html lang="en"><head><title>Sends</title></head><body><main>
<button type="button" class="a" id="socket">Vote</button>
<button type="button" class="b" id="worker">Ask a worker</button>
<button type="button" class="c" id="shared">Ask all tabs</button>
<button type="button" class="d" id="service">Ask the service worker</button>
<button type="button" class="e" id="tab">Prices in a new tab</button>
<button type="button" class="f" id="window">Pay in a window</button>
<button type="button" class="g" id="sink">Sign up</button>
<button type="button" class="h" id="other">Watch the film</button>
<form id="form" method="post" action="/form"><input type="hidden" name="a" value="1"></form>
<iframe name="inside" src="about:blank" style="width:10px;height:10px"></iframe></main>
<script>
const one = (id) => document.getElementById(id)
// What a page sends by itself while it loads is sent for every visitor.
fetch('/at-load', { method: 'POST' })
const socket = new WebSocket(`ws://${location.host}/votes`)
const code = `const s = new WebSocket('ws://${location.host}/worker')
onmessage = () => { fetch('http://${location.host}/from-worker', { method: 'POST' }); s.send('from a worker') }`
const worker = new Worker(URL.createObjectURL(new Blob([code])))
const shared = new SharedWorker('/shared.js')
shared.port.start()
navigator.serviceWorker.register('/service.js')
one('socket').onclick = () => socket.send('a vote')
one('worker').onclick = () => worker.postMessage('go')
one('shared').onclick = () => shared.port.postMessage('go')
one('service').onclick = async () => (await navigator.serviceWorker.ready).active.postMessage('go')
one('tab').onclick = () => {
  const link = Object.assign(document.createElement('a'), { href: '/prices.html', target: '_blank' })
  link.click()
}
const send = (action, target) => Object.assign(one('form'), { action, target }).submit()
one('window').onclick = () => send('/pay', 'pay')
one('sink').onclick = () => send('/sign-up', 'inside')
one('other').onclick = () => {
  const frame = document.createElement('iframe')
  frame.src = `http://localhost:${location.port}/film.html`
  one('other').after(frame)
}
</script></body></html>"##;

const FILM: &str = r##"<!doctype html><title>Film</title><p>Film</p><script>
fetch('/seen', { method: 'POST' })
const socket = new WebSocket(`ws://${location.host}/film`)
socket.onopen = () => socket.send('from a frame')
</script>"##;

const SHARED: &str = r##"onconnect = ({ ports: [port] }) => {
  port.onmessage = () => fetch('/from-shared', { method: 'POST' })
}"##;

const SERVICE: &str = r##"oninstall = () => skipWaiting()
onactivate = (event) => event.waitUntil(clients.claim())
onmessage = () => fetch('/from-service', { method: 'POST' })"##;

/// Sockets, workers, windows and frames are held back like the page itself.
#[test]
#[ignore = "requires installed Chrome; run cargo test --test operate_browser -- --ignored"]
fn only_what_reads_something_leaves_a_page() {
    let site = Site::serve(&[
        ("/", SENDS),
        ("/film.html", FILM),
        ("/shared.js", SHARED),
        ("/service.js", SERVICE),
        (
            "/prices.html",
            "<!doctype html><title>Prices</title><script>fetch('/visited', { method: 'POST' })</script>",
        ),
    ]);
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("clone");
    capture_pages(&site.url(), &out, 1, &["1440x900"]);
    assert_eq!(site.sent(), ["POST /at-load"]);

    let page = Page::load(&out, "1440x900");
    println!("{:#?}", page.summary());
    let held = |path: &str| {
        let scheme = if path.starts_with('/') { "http" } else { "ws" };
        let path = path.trim_start_matches('/');
        let address = format!("{scheme}://127.0.0.1:{}/{path}", site.port);
        [format!("what it sends is held back: {address}")]
    };
    assert_eq!(page.skipped("Vote"), held("votes"));
    assert_eq!(page.skipped("Ask a worker").len(), 1);
    assert_eq!(page.skipped("Ask all tabs"), held("/from-shared"));
    assert_eq!(
        page.skipped("Ask the service worker"),
        held("/from-service")
    );
    let left = |name: &str| page.state(name, Action::Click).left.clone().unwrap();
    assert_eq!(left("Prices in a new tab"), site.url() + "prices.html");
    assert_eq!(left("Pay in a window"), site.url() + "pay");
    let sink = page.state("Sign up", Action::Click);
    assert_eq!(sink.refused, [site.url() + "sign-up"]);
}

/// A page whose controls are easily taken for something else than they are.
const TRICKY: &str = r##"<!doctype html><html lang="en"><head><title>Tricky</title><style>
body { font: 16px/1.5 sans-serif; margin: 20px } button { margin: 2px }
.answer { display: none } .layer { position: absolute; left: 500px; top: 60px; width: 300px; background: #ddd }
.cover { position: fixed; inset: 0; background: #0008 } .window { position: fixed; left: 300px; top: 100px; width: 300px; background: #fff }
.dark body { background: #111; color: #eee } .dim body { background: #555; color: #eee }
.bar { position: fixed; left: 0; bottom: 0; background: #eee } .help { position: fixed; right: 0; bottom: 0 }
.dot { position: fixed; left: 0; top: 0; width: 8px; height: 8px; background: red; pointer-events: none }
</style></head><body><div class="dot"></div><main><h1>Tricky</h1>
<div><button type="button" class="theme" aria-label="Look"><svg width="16" height="16"></svg></button></div>
<div><button type="button" class="ask">Is it safe?</button><p class="answer">Yes, it is.</p></div>
<div><button type="button" class="grows">Read on</button></div>
<div><button type="button" class="hides">Hide the note</button><p class="note">Closed on Monday.</p></div>
<div><button type="button" class="keeps" aria-expanded="false">Contact</button></div>
<div><button type="button" class="opens">Share</button></div>
<div><button type="button" class="sorts">By price</button><ul class="list"><li>Hat 20</li><li>Shoe 80</li><li>Sock 5</li></ul></div>
<div class="account"><button type="button" class="menu" aria-expanded="false">Account</button></div>
<div><button type="button" class="saves">Save</button></div>
<p title="half">Half a face</p>
<div class="end" style="margin-top: 1500px"></div></main>
<div class="bar"><p>We use cookies for advertising.</p><button type="button" class="yes">Accept all</button></div>
<script>
const one = (selector) => document.querySelector(selector)
const html = document.documentElement
const toggle = (place, name, make) => () => {
  const found = one('.' + name)
  if (found) return found.remove()
  one(place).insertAdjacentHTML('beforeend', make)
}
// A dot that never rests, a clock that a library stops, and half of a character.
let turn = 0
const move = () => { one('.dot').style.transform = `translate(${(turn += 0.7) % 90}px, 0)`; requestAnimationFrame(move) }
move()
addEventListener('load', () => setTimeout(() => { performance.now = () => 1000 }, 900))
Array.prototype.toJSON = function () { return `[${this.join()}]` }
one('[title=half]').title = '\\ud83d'
// A chat that arrives while the controls are operated.
addEventListener('scroll', () => setTimeout(() => document.body.insertAdjacentHTML('beforeend', '<div class="help">Chat with us</div>'), 2500), { once: true })
// One of three looks after the other.
const looks = ['', 'dark', 'dim']
one('.theme').onclick = () => { html.className = looks[(looks.indexOf(html.className) + 1) % 3] }
// Shown and hidden by a style of its own, which a stylesheet did before.
one('.ask').onclick = () => { one('.answer').style.display = one('.answer').style.display === 'block' ? 'none' : 'block' }
// Leaves a trace when the pointer goes.
one('.grows').onmouseenter = () => { one('.grows').style.transform = 'scale(1.1)' }
one('.grows').onmouseleave = () => { one('.grows').style.transform = 'none' }
one('.grows').onclick = toggle('.grows + *, .grows', 'rest', ' <i class="rest">and on</i>')
one('.hides').onclick = () => one('.note').remove()
// Made once, and only hidden after that.
let layer = null
one('.keeps').onclick = () => {
  const open = one('.keeps').getAttribute('aria-expanded') === 'true'
  one('.keeps').setAttribute('aria-expanded', String(!open))
  if (!layer) {
    layer = Object.assign(document.createElement('div'), { className: 'layer', innerHTML: '<h2>Contact</h2><p>mail@example.test</p>' })
    document.body.append(layer)
  }
  layer.hidden = open
  layer.style.display = open ? 'none' : 'block'
}
// A window whose first button is a cross without a name.
one('.opens').onclick = () => {
  const portal = Object.assign(document.createElement('div'), { className: 'portal', innerHTML: `<div class="cover"></div>
    <div class="window" role="dialog"><button type="button" class="x"><svg width="16" height="16"></svg></button><h2>Share this page</h2>
    <p>With everybody.</p><button type="button" class="more" aria-expanded="false">Details</button><button type="button" class="fine">Got it</button><button type="button" class="link">Copy</button></div>` })
  document.body.append(portal)
  portal.querySelector('.x').onclick = portal.querySelector('.fine').onclick = () => portal.remove()
  const more = portal.querySelector('.more')
  more.onclick = () => {
    const open = more.getAttribute('aria-expanded') === 'true'
    more.setAttribute('aria-expanded', String(!open))
    if (open) one('.all').remove()
    else more.insertAdjacentHTML('afterend', '<p class="all">All about it</p>')
  }
  const copy = portal.querySelector('.link')
  copy.onclick = () => {
    navigator.clipboard?.writeText('https://example.test/')
    copy.textContent = 'Copied'
    setTimeout(() => { copy.textContent = 'Copy' }, 1200)
  }
}
one('.sorts').onclick = () => {
  const price = (item) => Number(item.textContent.split(' ')[1])
  const sorted = [...one('.list').children].sort((a, b) => price(a) - price(b))
  one('.list').append(...sorted)
}
// Plain buttons that are a menu all the same.
one('.menu').onclick = () => {
  const open = one('.menu').getAttribute('aria-expanded') === 'true'
  one('.menu').setAttribute('aria-expanded', String(!open))
  if (open) return one('.entries').remove()
  one('.account').insertAdjacentHTML('beforeend', '<div class="entries"><button type="button">Log out</button><button type="button">Empty the basket</button></div>')
  for (const entry of one('.entries').children) entry.onclick = () => fetch(`/chosen?${entry.textContent}`)
}
one('.saves').onclick = () => {
  const note = Object.assign(document.createElement('div'), { className: 'toast', textContent: 'Saved' })
  document.body.append(note)
  setTimeout(() => note.remove(), 5000)
}
one('.yes').onclick = () => { fetch('/accepted'); one('.bar').remove() }
</script></body></html>"##;

/// What controls do is told from what a page does by itself, and what is left alone has a reason.
#[test]
#[ignore = "requires installed Chrome; run cargo test --test operate_browser -- --ignored"]
fn what_a_control_does_is_told_from_everything_else() {
    let site = Site::serve(&[("/", TRICKY)]);
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("clone");
    capture_pages(&site.url(), &out, 1, &["1440x900"]);
    let page = Page::load(&out, "1440x900");
    println!("{:#?}", page.summary());

    let look = page.state("Look", Action::Click);
    assert_eq!(look.ends, Ends::Never);
    assert_eq!(page.changed(look, "class"), [(None, Some("dark"))]);
    let ask = page.state("Is it safe?", Action::Click);
    assert_eq!(ask.ends, Ends::Again);
    let shown = [(None, Some("display: block;"))];
    assert_eq!(page.changed(ask, "style"), shown);
    assert_eq!(page.state("Read on", Action::Hover).ends, Ends::Leave);
    let on = page.state("Read on", Action::Click);
    assert_eq!(page.added(on).concat(), "and on");
    assert_eq!(on.ends, Ends::Again);
    // What a visitor sees at first is gone for good.
    let hides = page.state("Hide the note", Action::Click);
    assert_eq!((hides.removed.len(), &hides.ends), (1, &Ends::Never));
    assert_eq!(page.text(hides.removed[0]), "Closed on Monday.");
    let keeps = page.state("Contact", Action::Click);
    assert_eq!(page.added(keeps), ["Contact mail@example.test"]);
    assert_eq!(keeps.ends, Ends::Again);

    // The cross closes the window; every other button in it is operated all the same.
    let opens = page.state("Share", Action::Click);
    assert!(page.added(opens)[0].starts_with("Share this page With everybody."));
    let all = page.state("Details", Action::Click);
    assert_eq!(page.added(all), ["All about it"]);
    assert!(page.state("Got it", Action::Click).closes);
    let copy = page.state("Copy", Action::Click);
    assert!(matches!(copy.ends, Ends::Itself(1000..3000)), "{copy:?}");
    let closes = page.out.states.iter().filter(|s| s.closes);
    assert_eq!(closes.count(), 2);

    let saves = page.state("Save", Action::Click);
    assert_eq!(page.added(saves), ["Saved"]);
    assert!(matches!(saves.ends, Ends::Itself(4500..7000)), "{saves:?}");
    assert_eq!(page.state("Account", Action::Click).ends, Ends::Again);
    let offered = ["does what a menu offers"];
    assert_eq!(page.skipped("Log out"), offered);
    assert_eq!(page.skipped("Empty the basket"), offered);
    assert_eq!(page.skipped("Accept all"), ["asks for consent"]);
    assert_eq!(
        page.skipped("By price"),
        ["only puts a list in another order"]
    );
    let asked = site.asked.lock().unwrap().clone();
    let chosen = |a: &&String| a.contains("chosen") || a.contains("accepted");
    assert_eq!(asked.iter().find(chosen), None);
    // The chat is nobody's doing.
    let chat = |s: &State| page.added(s).iter().any(|a| a.contains("Chat"));
    assert!(!page.out.states.iter().any(chat));
}

/// An offer covers this page, but not on a small screen. One of its controls shows more than a file
/// can hold, and the header is that of the article, not that of the site.
const COVERED: &str = r##"<!doctype html><html lang="en"><head><title>Covered</title><style>
.offer { position: fixed; inset: 0; background: #000a } @media (max-width: 1000px) { .offer { display: none } }
</style></head><body><a href="/b">Next</a>
<main><article><header><button type="button" class="by" aria-expanded="false">Author</button></header>
<p><button type="button" class="big">Everything</button></p></article></main><div class="offer">10% off</div><script>
const one = (selector) => document.querySelector(selector)
one('.by').onclick = () => {
  const open = one('.by').getAttribute('aria-expanded') === 'true'
  one('.by').setAttribute('aria-expanded', String(!open))
  if (open) one('.name').remove()
  else one('.by').insertAdjacentHTML('afterend', `<i class="name">${location.pathname === '/' ? 'Ada' : 'Grace'}</i>`)
}
one('.big').onclick = () => {
  if (one('.all')) return one('.all').remove()
  const all = Object.assign(document.createElement('p'), { className: 'all', textContent: 'All of it' })
  all.setAttribute('data-all', 'x'.repeat(1_100_000))
  one('.big').after(all)
}
</script></body></html>"##;

/// What cannot be kept costs neither the page nor its other controls, and files from before do
/// not matter to a replay.
#[test]
#[ignore = "requires installed Chrome; run cargo test --test operate_browser -- --ignored"]
fn a_problem_with_one_control_is_that_control_s_alone() {
    let site = Site::serve(&[("/", COVERED), ("/b", COVERED)]);
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("clone");
    capture_pages(&site.url(), &out, 2, &["1440x900", "375x812"]);
    let check = |out: &Path| {
        let page = Page::load(out, "1440x900");
        println!("{:#?}", page.summary());
        assert!(page.out.states.is_empty());
        assert_eq!(page.skipped("Author"), ["covered by something else"]);
        // It was not operated there, so it is here.
        let small = Page::load(out, "375x812");
        println!("{:#?}", small.summary());
        let author = small.state("Author", Action::Click);
        assert_eq!(small.added(author), ["Ada"]);
        assert!(small.skipped("Everything")[0].starts_with("cannot be kept"));
        // The same button with another author.
        let other = Page::nth(out, 1, "375x812");
        let author = other.state("Author", Action::Click);
        assert_eq!(other.added(author), ["Grace"]);
    };
    check(&out);

    let states = |size: &str| out.join(format!("reconstruction/states/page-00000-{size}.json"));
    let stale = std::fs::read_to_string(states("375x812")).unwrap();
    let digest = stale.split("\"snapshot_sha256\":\"").nth(1).unwrap();
    let stale = stale.replace(&digest[..64], &"0".repeat(64));
    std::fs::write(states("375x812"), stale).unwrap();
    std::fs::write(states("1440x900"), "{\"schema_version\":1,").unwrap();
    assert!(evidence::inspect(&out).is_err());
    operate::replay(&out, &operate::Options::default()).unwrap();
    check(&out);
}

/// A shop that shows its cards in another order on every visit.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires Chromium; explicit opt-in never downloads"]
async fn a_page_that_is_shuffled_on_every_visit_is_the_same_everywhere() {
    const CARDS: [&str; 5] = ["Fern", "Moss", "Ivy", "Sage", "Reed"];
    let visits = Arc::new(Mutex::new(0));
    let count = Arc::clone(&visits);
    let app = Router::new()
        .route(
            "/",
            get(|| async { axum::response::Redirect::temporary("/shop") }),
        )
        .route(
            "/shop",
            get(move || async move {
                let visit = {
                    let mut count = count.lock().unwrap();
                    *count += 1;
                    *count
                };
                let cards = (0..CARDS.len()).map(|i| CARDS[(i * visit + visit) % CARDS.len()]);
                let cards: String = cards.map(|c| format!("<li>{c} ü</li>")).collect();
                let cookies = [("set-cookie", "visitor=1; HttpOnly"), ("set-cookie", "b=2")];
                let html = Html(format!(
                    "<!doctype html><html lang=en><meta charset=utf-8><title>Shop</title>\
                     <link rel=icon href=data:,><ul>{cards}</ul>\
                     <button aria-expanded=false>More</button><p hidden>Open daily</p><script>\
                     document.querySelector('button').onclick=async(e)=>{{\
                     const p=document.querySelector('p');\
                     if(await(await fetch('/hours')).text()!='yes')return;p.hidden=!p.hidden;\
                     e.target.setAttribute('aria-expanded',!p.hidden)}}</script></html>"
                ));
                (axum::response::AppendHeaders(cookies), html)
            }),
        )
        .route(
            "/hours",
            get(|headers: axum::http::HeaderMap| async move {
                let cookie = headers.get("cookie").and_then(|c| c.to_str().ok());
                match cookie.is_some_and(|c| c.contains("visitor=1") && c.contains("b=2")) {
                    true => "yes",
                    false => "no",
                }
            }),
        );
    let url = serve(app).await;
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("shop");
    let to = out.clone();
    let sizes = ["1440x900", "768x1024", "375x812"];
    tokio::task::spawn_blocking(move || capture_pages(&url, &to, 1, &sizes))
        .await
        .unwrap();
    let order = |text: &str| -> Vec<usize> {
        CARDS
            .iter()
            .map(|card| text.find(&format!("{card} ü")).unwrap())
            .collect()
    };
    let ranks = |places: Vec<usize>| -> Vec<usize> {
        places
            .iter()
            .map(|p| places.iter().filter(|q| *q < p).count())
            .collect()
    };
    let file = std::fs::read_to_string(out.join("site/index.html")).unwrap();
    let shown = ranks(order(&file));
    for size in sizes {
        let name = format!("reconstruction/pages/page-00000-{size}.json");
        let capture = evidence::load(&out, Path::new(&name)).unwrap();
        let texts = capture.nodes.iter().filter_map(|node| match &node.content {
            evidence::Content::Text { value, .. } => Some(value.as_str()),
            _ => None,
        });
        assert_eq!(ranks(order(&texts.collect::<String>())), shown, "{size}");
        let operated = evidence::operated::load(&out, Path::new(&name))
            .unwrap()
            .unwrap();
        // The page is found again, and what the button does is stored once for all sizes.
        assert!(operated.issues.is_empty(), "{size}: {:?}", operated.issues);
        assert_eq!(operated.states.len() + operated.skipped.len(), 1, "{size}");
    }
    // Once to see which renderer the site needs, and once for everything else.
    assert_eq!(*visits.lock().unwrap(), 2);
}
