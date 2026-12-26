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
    tokio::task::spawn_blocking(move || {
        let options = crawl::Options {
            max_pages: 1,
            extract: false,
            keep_trackers: false,
            ignore_robots: false,
        };
        let sizes: Vec<Viewport> = ["1440x900", "375x812"].map(|v| v.parse().unwrap()).into();
        let report = crawl::clone_with_controls(
            &url,
            &out,
            &options,
            &crawl::PipelineOptions::default(),
            &evidence::CaptureOptions { viewports: sizes },
            &operate::Options::default(),
        )
        .unwrap();
        assert!(report.failures.is_empty(), "{:?}", report.failures);
    })
    .await
    .unwrap();
}

/// A snapshot and what its controls did.
struct Page {
    capture: Capture,
    out: Operated,
}

impl Page {
    fn load(root: &Path, size: &str) -> Page {
        let snapshot = format!("reconstruction/pages/page-00000-{size}.json");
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
