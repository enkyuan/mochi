//! Operates the controls of captured pages, one after the other, and records what each does
//! (`evidence::operated`). Every page is loaded once more for it, in a context of its own, so the
//! snapshots stay what a visitor first sees. The page stays where it is: links are not followed,
//! forms not sent, and only requests that read something reach the site.
use crate::{
    crawl,
    evidence::{
        self, Bounds, Capture, Content, Issue, Node, Viewport,
        operated::{
            self, Action, Added, Changed, Checked, Ends, NewText, Operated, SameAs, Skipped,
            Source, State,
        },
    },
};
use anyhow::{Context, Result, anyhow, ensure};
use headless_chrome::{
    Browser, Tab,
    protocol::cdp::{Browser as Downloads, Emulation, Page, Target},
};
use line::Line;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use url::{Host, Position, Url};

mod line;

const SCRIPT: &str = include_str!("operate.js");
/// How often one page is loaded at one size: once, and again after what could not be undone.
const LOADS: usize = 8;
/// Controls in what another one shows: how deep, and how many of one.
const DEPTH: usize = 2;
const INSIDE: usize = 10;
/// So many controls of a kind speak for the others: buttons that do nothing, or cannot be undone.
const ALIKE: usize = 2;
/// How long the page is waited for after each step, requests included.
const STEP: Duration = Duration::from_secs(5);
/// Pages whose header and footer are remembered for the pages after them.
const REMEMBERED: usize = 8;
/// Pages of a site on this machine that are operated at the same time.
const AT_ONCE: usize = 3;

#[derive(Debug, Clone)]
pub struct Options {
    /// The most controls operated on one page at one size; 0 leaves them all alone.
    pub controls: usize,
    /// How long one page may take at one size.
    pub time: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            controls: 40,
            time: Duration::from_secs(120),
        }
    }
}

/// How much was operated.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    /// Snapshots whose controls were operated.
    pub snapshots: usize,
    pub states: usize,
    pub skipped: usize,
    /// Snapshots with something that went wrong; see `issues` in their files.
    pub incomplete: usize,
}

impl Totals {
    fn count(&mut self, snapshot: &Operated) {
        self.snapshots += 1;
        self.states += snapshot.states.len();
        self.skipped += snapshot.skipped.len();
        self.incomplete += usize::from(!snapshot.issues.is_empty());
    }
}

/// Where the pages are loaded from.
pub(crate) enum Place {
    /// The site itself, no faster than it wants.
    Live(Pause),
    /// The copy of the site, served on this machine.
    Replay { server: Url, site: Url },
}

impl Place {
    fn address(&self, page: &Url) -> Result<Url> {
        Ok(match self {
            Place::Live(_) => page.clone(),
            Place::Replay { server, .. } => {
                server.join(&page[Position::BeforePath..Position::AfterQuery])?
            }
        })
    }

    /// A text of the page as it is on the site.
    fn on_site<'t>(&self, text: &'t str) -> Cow<'t, str> {
        let Place::Replay { server, site } = self else {
            return Cow::Borrowed(text);
        };
        let here = server.origin().ascii_serialization();
        if !text.contains(&here) {
            return Cow::Borrowed(text);
        }
        Cow::Owned(text.replace(&here, &site.origin().ascii_serialization()))
    }
}

pub(crate) struct Operator<'a> {
    pub browser: &'a Browser,
    /// The capture directory.
    pub root: &'a Path,
    pub options: &'a Options,
    pub place: Place,
    /// Is told every new tab, so that the files it loads are copied too.
    pub listen: &'a (dyn Fn(&Tab) -> Result<()> + Sync),
}

/// Between two pages of a site.
pub(crate) enum Pause {
    /// The site is on this machine: several pages at once do no harm.
    None,
    /// One after the other, and so much time in between.
    Of(Duration, Mutex<Instant>),
}

impl Pause {
    pub fn of(site: &Url, time: Duration) -> Pause {
        let is_here = match site.host() {
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            Some(Host::Domain(name)) => name == "localhost",
            None => false,
        };
        match is_here && time.is_zero() {
            true => Pause::None,
            false => Pause::Of(time, Mutex::new(Instant::now())),
        }
    }

    /// Wait for the next page; says for how long.
    fn wait(&self) -> Duration {
        let Pause::Of(time, last) = self else {
            return Duration::ZERO;
        };
        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
        let wait = time.saturating_sub(last.elapsed());
        std::thread::sleep(wait);
        *last = Instant::now();
        wait
    }
}

/// A control in a header, a footer or a navigation: the size, that landmark, the key of the
/// control and its place among equals.
type Stands = (Viewport, String, String, usize);

/// A page whose header and footer stand on others too.
struct Remembered {
    snapshot: String,
    viewport: Viewport,
    nodes: Vec<Node>,
    out: Operated,
}

/// What is known of a control in a header or a footer from another page.
enum Known {
    Nothing,
    /// The page, by its place in `Shared::pages`, and the control there.
    Does(usize, usize),
}

/// What was seen on the pages so far.
#[derive(Default)]
struct Shared {
    pages: Vec<Remembered>,
    controls: HashMap<Stands, Known>,
}

/// A snapshot whose controls were operated.
struct Done {
    page: Remembered,
    /// Its controls that other pages have as well, and whether they do anything.
    controls: Vec<(Stands, usize, bool)>,
}

impl Shared {
    fn remember(&mut self, done: Done) {
        let size = &done.page.viewport;
        if self.pages.iter().filter(|p| p.viewport == *size).count() >= REMEMBERED {
            return;
        }
        let here = self.pages.len();
        for (stands, control, does) in done.controls {
            let known = match does {
                true => Known::Does(here, control),
                false => Known::Nothing,
            };
            self.controls.insert(stands, known);
        }
        self.pages.push(done.page);
    }
}

impl Operator<'_> {
    /// Operate the controls of the captured pages: for each, its snapshots at every size.
    pub fn run(&self, pages: &[Vec<String>]) -> Result<Totals> {
        let mut totals = Totals::default();
        if self.options.controls == 0 {
            return Ok(totals);
        }
        // Each page takes over what the headers and footers before it do. Several at a time know
        // the first one's, so that what is recorded does not depend on which is done first.
        let at_once = self.at_once();
        let ahead = if at_once > 1 { 1 } else { pages.len() };
        let (ahead, together) = pages.split_at(ahead.min(pages.len()));
        let mut shared = Shared::default();
        for page in ahead {
            for done in self.page(page, &shared)? {
                totals.count(&done.page.out);
                shared.remember(done);
            }
        }
        let next = AtomicUsize::new(0);
        let work = || -> Result<Totals> {
            let mut totals = Totals::default();
            while let Some(page) = together.get(next.fetch_add(1, Ordering::Relaxed)) {
                for done in self.page(page, &shared)? {
                    totals.count(&done.page.out);
                }
            }
            Ok(totals)
        };
        std::thread::scope(|scope| {
            let workers = (0..at_once.min(together.len())).map(|_| scope.spawn(work));
            let workers: Vec<_> = workers.collect();
            for worker in workers {
                let stopped = |_| Err(anyhow!("a page stopped the recorder"));
                let done = worker.join().unwrap_or_else(stopped)?;
                totals.snapshots += done.snapshots;
                totals.states += done.states;
                totals.skipped += done.skipped;
                totals.incomplete += done.incomplete;
            }
            Ok(totals)
        })
    }

    /// How many pages are operated at the same time. A site elsewhere is asked for one after the
    /// other.
    fn at_once(&self) -> usize {
        match &self.place {
            Place::Live(Pause::Of(..)) => 1,
            _ => AT_ONCE,
        }
    }

    /// Operate the controls of one page at every size.
    fn page(&self, snapshots: &[String], shared: &Shared) -> Result<Vec<Done>> {
        let mut sizes = Vec::new();
        for snapshot in snapshots {
            let (capture, sha256) = evidence::load_with_digest(self.root, Path::new(snapshot))?;
            sizes.push((snapshot, capture, sha256));
        }
        // What a control does at the largest size, it does at the others.
        sizes.sort_by_key(|(_, capture, _)| Reverse(capture.viewport.width));
        let mut wider = HashMap::new();
        let mut done = Vec::new();
        for (snapshot, capture, sha256) in sizes {
            let mut session = Session::new(self, snapshot, &capture, &sha256);
            if let Err(error) = session.run(&mut wider, shared) {
                session.issue("operate_failed", &format!("{error:#}"));
            }
            session.close();
            let (out, controls) = (session.out, session.controls);
            out.check(&capture, &sha256)
                .with_context(|| format!("states of {snapshot}"))?;
            operated::write(self.root, Path::new(snapshot), &out)?;
            done.push(Done {
                page: Remembered {
                    snapshot: snapshot.clone(),
                    viewport: capture.viewport.clone(),
                    nodes: capture.nodes,
                    out,
                },
                controls,
            });
        }
        if let Some(first) = done.first() {
            let sizes = done.iter().map(|d| {
                let (states, size) = (d.page.out.states.len(), &d.page.viewport);
                format!("{states} at {}x{}", size.width, size.height)
            });
            let sizes: Vec<String> = sizes.collect();
            println!("    {}: states {}", first.page.out.url, sizes.join(", "));
        }
        Ok(done)
    }
}

/// Operate the controls of a capture on its own copy of the site, without the network of the site.
pub fn replay(capture: &Path, options: &Options) -> Result<Totals> {
    let root = capture.canonicalize()?;
    let report = evidence::inventory(&root)?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("manifest.json"))?)?;
    let site = manifest["source"].as_str().context("manifest source")?;
    let site = Url::parse(site)?;
    let mut pages: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for page in &report.captures {
        // `page-00003-1440x900.json`
        let name = Path::new(&page.snapshot).file_stem();
        let name = name.and_then(|n| n.to_str()).context("snapshot name")?;
        let (page_name, _) = name.rsplit_once('-').context("snapshot name")?;
        let sizes = pages.entry(page_name.to_owned()).or_default();
        sizes.push(page.snapshot.clone());
    }
    let server = crate::serve::background(&root.join("site"))?;
    let browser = crawl::launch(
        manifest["render_backend"] == "swiftshader",
        manifest["hide_scrollbars"] == true,
    )?;
    let totals = Operator {
        browser: &browser,
        root: &root,
        options,
        place: Place::Replay {
            server: server.url.clone(),
            site,
        },
        listen: &|_| Ok(()),
    }
    .run(&pages.into_values().collect::<Vec<_>>())?;
    evidence::inspect(&root)?;
    Ok(totals)
}

// ----- what the page answers (`operate.js`) ---------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct Control {
    id: usize,
    kind: String,
    key: String,
    nth: usize,
    rank: u8,
    /// Its attributes say what it shows.
    states: bool,
    landmark: Option<String>,
    closes: bool,
    skip: Option<String>,
    refuses: Option<String>,
}

impl Control {
    fn is_link(&self) -> bool {
        self.refuses.as_deref() == Some("is a link")
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct At {
    x: f64,
    y: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Effect {
    /// The number of the first of `nodes`; the page goes on counting from the snapshot's last.
    first: usize,
    nodes: Vec<Node>,
    #[serde(with = "evidence::compact")]
    styles: Vec<BTreeMap<String, String>>,
    added: Vec<Added>,
    removed: Vec<usize>,
    changed: Vec<Changed>,
    texts: Vec<NewText>,
    checked: Vec<Checked>,
    bounds: Option<Bounds>,
    copied: Option<String>,
    left: Option<String>,
    address: String,
    unplaced: usize,
    /// Something changed around the control.
    near: bool,
    /// Something was added that does not stand near it.
    apart: bool,
}

/// By place in the lists of an effect.
#[derive(Debug, Default, Deserialize)]
struct Stays {
    added: Vec<usize>,
    removed: Vec<usize>,
    changed: Vec<usize>,
    texts: Vec<usize>,
    checked: Vec<usize>,
}

#[derive(Debug, Deserialize)]
struct Remains {
    closed: bool,
    stays: Stays,
    /// Milliseconds, when it was waited for.
    #[serde(default)]
    took: u64,
    /// When the pointer has left and the page is not back.
    #[serde(default)]
    after: Option<After>,
}

/// Before a control is operated.
#[derive(Debug, Deserialize)]
struct Ready {
    /// Where the pointer reaches it.
    at: Option<At>,
}

/// With the pointer on it.
#[derive(Debug, Deserialize)]
struct Seen {
    effect: Option<Effect>,
    away: At,
    /// A click closed what showed the control.
    outer: bool,
}

#[derive(Debug, Deserialize)]
struct After {
    effect: Option<Effect>,
    controls: Vec<Control>,
    /// Members of the same control that were on before.
    others: Vec<usize>,
    /// The pointer reaches the control as before.
    reached: bool,
    away: At,
}

impl Effect {
    /// The effect without what stayed when it was undone.
    fn without(mut self, stays: &Stays) -> Effect {
        fn drop<T>(list: &mut Vec<T>, places: &[usize]) {
            let mut at = 0;
            list.retain(|_| {
                at += 1;
                !places.contains(&(at - 1))
            });
        }
        drop(&mut self.added, &stays.added);
        drop(&mut self.removed, &stays.removed);
        drop(&mut self.changed, &stays.changed);
        drop(&mut self.texts, &stays.texts);
        drop(&mut self.checked, &stays.checked);
        self
    }

    /// Nothing a visitor could notice: scripts keep account of what has the focus.
    fn is_trivial(&self) -> bool {
        let focus =
            |c: &Changed| c.attribute == "tabindex" || c.attribute.starts_with("data-focus");
        self.added.is_empty()
            && self.removed.is_empty()
            && self.texts.is_empty()
            && self.checked.is_empty()
            && self.copied.is_none()
            && self.left.is_none()
            && self.changed.iter().all(focus)
    }

    fn root(&self, added: &Added) -> Option<&Node> {
        self.nodes.get(added.node.checked_sub(self.first)?)
    }

    /// Where something is added, and what it is.
    fn place(&self, added: &Added) -> (Option<usize>, Option<&str>) {
        let root = self.root(added);
        let tag = root.and_then(|n| match &n.content {
            Content::Element { tag, .. } => Some(tag.as_str()),
            Content::Text { .. } => None,
        });
        (root.and_then(|n| n.parent), tag)
    }

    /// The effect as far as it is that of `first`, which was the same control before.
    fn limited_to(mut self, first: &Effect) -> Effect {
        let places: HashSet<_> = first.added.iter().map(|a| first.place(a)).collect();
        let keep: Vec<bool> = (self.added.iter())
            .map(|a| places.contains(&self.place(a)))
            .collect();
        let mut keep = keep.into_iter();
        self.added.retain(|_| keep.next().unwrap_or(false));
        self.removed.retain(|n| first.removed.contains(n));
        self.changed.retain(|c| {
            let same = |f: &Changed| f.node == c.node && f.attribute == c.attribute;
            first.changed.iter().any(same)
        });
        self.texts
            .retain(|t| first.texts.iter().any(|f| f.node == t.node));
        self.checked
            .retain(|c| first.checked.iter().any(|f| f.node == c.node));
        self
    }

    /// What is different in the page, whatever numbers the new nodes have.
    fn signature(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in &self.changed {
            out.push(format!("{} {} {:?}", c.node, c.attribute, c.after));
        }
        out.extend(self.texts.iter().map(|t| format!("{} {}", t.node, t.after)));
        out.extend(
            self.checked
                .iter()
                .map(|c| format!("{} {}", c.node, c.value)),
        );
        out.extend(self.removed.iter().map(|n| format!("{n} removed")));
        for added in &self.added {
            out.push(format!("{:?} added", self.place(added)));
        }
        let texts = self.nodes.iter().filter_map(|n| match &n.content {
            Content::Text { value } => Some(value.trim()),
            Content::Element { .. } => None,
        });
        out.push(texts.collect());
        out.sort();
        out
    }
}

/// What the pointer does on a control.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Hover,
    /// Stay for what comes late.
    Wait,
    Click,
}

/// One thing a control does, with the numbers of the page.
struct Found {
    control: usize,
    action: Action,
    effect: Effect,
    ends: Ends,
    closes: bool,
    refused: Vec<String>,
    /// What the controls do that it shows.
    inside: Vec<Found>,
}

/// A way back to the page before a control was operated.
#[derive(Clone, Copy)]
enum Way {
    Click(usize),
    Again,
    Escape,
    Outside,
    Wait(Duration),
}

// ----- one page at one size --------------------------------------------------------------------

struct Open {
    tab: Arc<Tab>,
    context: String,
    line: Line,
    /// Where the page is, without query.
    address: String,
}

struct Session<'a> {
    operator: &'a Operator<'a>,
    capture: &'a Capture,
    snapshot: &'a str,
    page: Option<Open>,
    loads: usize,
    end: Instant,
    /// The page is not what the snapshot has any more.
    spoilt: bool,
    out: Operated,
    styles: HashMap<String, usize>,
    /// The controls that were operated and stand on other pages as well; see [`Done`].
    controls: Vec<(Stands, usize, bool)>,
}

impl<'a> Session<'a> {
    fn new(
        operator: &'a Operator<'a>,
        snapshot: &'a str,
        capture: &'a Capture,
        sha256: &str,
    ) -> Session<'a> {
        Session {
            operator,
            capture,
            snapshot,
            page: None,
            loads: 0,
            end: Instant::now() + operator.options.time,
            spoilt: false,
            out: Operated {
                schema_version: 1,
                url: capture.url.clone(),
                viewport: capture.viewport.clone(),
                snapshot_sha256: sha256.to_owned(),
                source: match operator.place {
                    Place::Live(_) => Source::Live,
                    Place::Replay { .. } => Source::Replay,
                },
                nodes: Vec::new(),
                styles: Vec::new(),
                states: Vec::new(),
                skipped: Vec::new(),
                issues: Vec::new(),
            },
            styles: HashMap::new(),
            controls: Vec::new(),
        }
    }

    fn issue(&mut self, code: &str, detail: &str) {
        if self.out.issues.len() < 32 {
            self.out.issues.push(Issue {
                code: code.into(),
                detail: detail.chars().take(512).collect(),
                node: None,
            });
        }
    }

    fn skip(&mut self, control: usize, why: &str) {
        self.out.skipped.push(Skipped {
            control,
            why: why.chars().take(200).collect(),
            same_as: None,
        });
    }

    fn close(&mut self) {
        if let Some(open) = self.page.take() {
            // The context goes with its only tab; a browser that is gone needs neither.
            let _ = open.tab.call_method(Target::DisposeBrowserContext {
                browser_context_id: open.context,
            });
            let _ = open.tab.close_target();
        }
    }

    fn open(&mut self) -> Result<&mut Open> {
        self.page.as_mut().context("no page is open")
    }

    /// Load the page like the capture did, and give its nodes the numbers of the snapshot.
    fn load(&mut self) -> Result<()> {
        self.close();
        ensure!(
            self.loads < LOADS,
            "the page could not be brought back {} times",
            self.loads
        );
        self.loads += 1;
        self.spoilt = false;
        if let Place::Live(pause) = &self.operator.place {
            self.end += pause.wait();
        }
        let context = self.operator.browser.new_context()?;
        let tab = context.new_tab()?;
        self.page = Some(Open {
            tab: Arc::clone(&tab),
            context: context.get_id().to_owned(),
            line: Line::to(self.operator.browser, tab.get_target_id())?,
            address: String::new(),
        });
        tab.set_default_timeout(Duration::from_secs(45));
        tab.call_method(Downloads::SetDownloadBehavior {
            behavior: Downloads::SetDownloadBehaviorBehaviorOption::Deny,
            browser_context_id: Some(context.get_id().to_owned()),
            download_path: None,
            events_enabled: None,
        })
        .context("refuse downloads")?;
        tab.set_file_chooser_dialog_interception(true, None)?;
        tab.call_method(Page::AddScriptToEvaluateOnNewDocument {
            source: SCRIPT.into(),
            world_name: None,
            include_command_line_api: None,
            run_immediately: None,
        })?;
        (self.operator.listen)(&tab)?;
        let metrics: Emulation::SetDeviceMetricsOverride = serde_json::from_value(
            json!({"width": self.capture.viewport.width, "height": self.capture.viewport.height, "deviceScaleFactor": 1, "mobile": false}),
        )?;
        tab.call_method(metrics)?;
        tab.call_method(Emulation::SetFocusEmulationEnabled { enabled: true })?;
        let url = Url::parse(&self.capture.url)?;
        let url = self.operator.place.address(&url)?;
        let status = crawl::visit(&tab, &url)?;
        ensure!(status < 400, "HTTP {status}");
        crawl::wait_until_complete(&tab);
        tab.evaluate(
            "new Promise(resolve=>setTimeout(()=>requestAnimationFrame(()=>requestAnimationFrame(()=>setTimeout(resolve,400))),800))",
            true,
        )
        .context("settle the page")?;
        let base: Vec<_> = (self.capture.nodes.iter())
            .map(|node| {
                let tag = match &node.content {
                    Content::Element { tag, .. } => Some(tag),
                    Content::Text { .. } => None,
                };
                let parent = node.parent.map_or(-1, |p| p as i64);
                json!([parent, tag, operated::key(node)])
            })
            .collect();
        let found: usize = self.ask(&format!("align({})", serde_json::to_string(&base)?))?;
        ensure!(
            found * 10 >= base.len() * 7,
            "the page is not the captured one: {found} of its {} nodes were found",
            base.len()
        );
        self.ask::<bool>("visit()")?;
        self.open()?.line.guard(url)?;
        self.ask::<bool>("watch(700)")?;
        self.open()?.address = self.ask("where()")?;
        let away = self.ask("away(0)")?;
        self.point(away)
    }

    /// Ask the page's own part of this module.
    fn ask<T: DeserializeOwned>(&mut self, question: &str) -> Result<T> {
        let name = || question.split('(').next().unwrap_or("").to_owned();
        let expression =
            format!("(async()=>JSON.stringify(await window.mochiOperate.{question}??null))()");
        let answer = self.open()?.line.evaluate(&expression).with_context(name)?;
        serde_json::from_str(&answer).with_context(name)
    }

    /// Ask again while the page still loads something for what was done: the answer is about the
    /// page as it is then.
    fn ask_settled<T: DeserializeOwned>(&mut self, question: &str) -> Result<T> {
        let end = Instant::now() + STEP;
        loop {
            let answer = self.ask(question)?;
            if !self.open()?.line.arrived(end)? {
                return Ok(answer);
            }
        }
    }

    fn point(&mut self, at: At) -> Result<()> {
        self.open()?.line.point(at.x, at.y)
    }

    fn click(&mut self, at: At) -> Result<()> {
        self.open()?.line.click(at.x, at.y)
    }

    /// Do something with a control, and see what is different.
    fn try_out(&mut self, at: At, how: How, level: usize, control: usize) -> Result<Seen> {
        let name = match how {
            How::Hover => "hover",
            How::Wait => "wait",
            How::Click => "click",
        };
        if how == How::Click {
            self.click(at)?;
        } else {
            self.open()?.line.enter(at.x, at.y)?;
        }
        self.ask_settled(&format!("seen({level}, {control}, '{name}')"))
    }

    /// Is the page back? `question`: how to look.
    fn back(&mut self, question: &str) -> Result<Option<Stays>> {
        let is: Remains = self.ask_settled(question)?;
        Ok(is.closed.then_some(is.stays))
    }

    /// Bring the page back, the likely way first. `None`: it stays as it is.
    fn undo(
        &mut self,
        control: usize,
        level: usize,
        ways: &[Way],
        away: At,
    ) -> Result<Option<(Ends, Stays)>> {
        for way in ways {
            let ends = match *way {
                Way::Click(_) | Way::Again => {
                    let (on, ends) = match *way {
                        Way::Click(other) => (other, Ends::By(other)),
                        _ => (control, Ends::Again),
                    };
                    let at: Option<At> = self.ask(&format!("reach({on})"))?;
                    at.map(|at| self.click(at)).transpose()?;
                    at.map(|_| ends)
                }
                Way::Escape => {
                    self.open()?.line.escape()?;
                    Some(Ends::Escape)
                }
                Way::Outside => {
                    self.click(away)?;
                    Some(Ends::Outside)
                }
                Way::Wait(most) => {
                    let most = most.as_millis();
                    let is: Remains = self.ask(&format!("wait({level}, {control}, {most})"))?;
                    if is.closed {
                        return Ok(Some((Ends::Itself(is.took), is.stays)));
                    }
                    None
                }
            };
            let Some(ends) = ends else { continue };
            self.point(away)?;
            if let Some(stays) = self.back(&format!("undone({level}, {control})"))? {
                return Ok(Some((ends, stays)));
            }
        }
        Ok(None)
    }

    /// Operate the controls of the page that were not operated at a wider size.
    fn run(&mut self, wider: &mut HashMap<(String, usize), SameAs>, shared: &Shared) -> Result<()> {
        self.load()?;
        let mut controls: Vec<Control> = self.ask("controls()")?;
        let visible: HashSet<usize> = controls.iter().map(|c| c.id).collect();
        controls.sort_by_key(|c| c.rank);
        let mut silent: HashMap<String, usize> = HashMap::new();
        let mut lasting: HashMap<String, usize> = HashMap::new();
        let mut operated = 0;
        for control in &controls {
            let place = (control.key.clone(), control.nth);
            let landmark = control.landmark.clone().map(|landmark| {
                let viewport = self.capture.viewport.clone();
                (viewport, landmark, control.key.clone(), control.nth)
            });
            let count = |of: &HashMap<String, usize>| of.get(&control.kind).copied().unwrap_or(0);
            if let Some(why) = &control.skip {
                self.skip(control.id, why);
            } else if let Some(same) = wider.get(&place) {
                self.out.skipped.push(Skipped {
                    control: control.id,
                    why: "operated at a larger size".into(),
                    same_as: Some(same.clone()),
                });
            } else if let Some(known) = landmark.as_ref().and_then(|l| shared.controls.get(l))
                && self.take(control, known, &shared.pages)
            {
                if !control.is_link() || matches!(known, Known::Does(..)) {
                    wider.insert(place, self.same_as(control));
                }
            } else if !control.states && count(&silent) >= ALIKE {
                if !control.is_link() {
                    self.skip(control.id, "others of its kind do nothing");
                }
            } else if count(&lasting) >= ALIKE {
                self.skip(control.id, "others of its kind cannot be undone");
            } else if operated >= self.operator.options.controls && !control.is_link() {
                self.skip(control.id, "more controls than the limit for a page");
            } else if Instant::now() >= self.end {
                if !control.is_link() {
                    self.skip(control.id, "no time left for the page");
                }
            } else {
                operated += usize::from(!control.is_link());
                let states = self.out.states.len();
                match self.operate(control, 0, &visible) {
                    Ok(found) => {
                        if found.is_empty() {
                            *silent.entry(control.kind.clone()).or_default() += 1;
                        }
                        if found
                            .iter()
                            .any(|f| f.ends == Ends::Never && f.effect.left.is_none())
                        {
                            *lasting.entry(control.kind.clone()).or_default() += 1;
                        }
                        let mut numbers = HashMap::new();
                        for found in found {
                            self.keep(found, None, &mut numbers);
                        }
                    }
                    Err(error) => {
                        self.skip(control.id, &format!("failed: {error:#}"));
                        self.spoilt = true;
                    }
                }
                if !control.is_link() || self.out.states.len() > states {
                    wider.insert(place, self.same_as(control));
                }
                if let Some(landmark) = landmark {
                    let does = self.out.states.len() > states;
                    self.controls.push((landmark, control.id, does));
                }
                if self.spoilt {
                    self.load()?;
                }
            }
        }
        Ok(())
    }

    fn same_as(&self, control: &Control) -> SameAs {
        let name = Path::new(self.snapshot).file_name();
        SameAs {
            snapshot: name.unwrap_or_default().to_string_lossy().into_owned(),
            control: control.id,
        }
    }

    /// Operate one control. The page is what it was afterwards, or `spoilt`.
    fn operate(
        &mut self,
        control: &Control,
        level: usize,
        visible: &HashSet<usize>,
    ) -> Result<Vec<Found>> {
        let id = control.id;
        let mut found = Vec::new();
        let ready: Ready = self.ask(&format!("ready({level}, {id})"))?;
        let Some(at) = ready.at else {
            if !control.is_link() {
                self.skip(id, "covered by something else");
            }
            return Ok(found);
        };
        self.open()?.line.traffic.begin();
        let seen = self.try_out(at, How::Hover, level, id)?;
        // Where to click: the pointer is there already when it has shown nothing.
        let mut aimed = Some(at);
        // What a visitor sees before they click.
        let mut hovered = None;
        if let Some(effect) = seen.effect.filter(|e| !e.is_trivial()) {
            aimed = None;
            self.point(seen.away)?;
            let near = effect.near;
            let left = self.back(&format!("back({level}, {id}, 5)"))?;
            let mut undone = left.map(|stays| (Ends::Leave, stays));
            if undone.is_none() && near {
                let ways = [Way::Escape, Way::Outside, Way::Wait(Duration::from_secs(2))];
                undone = self.undo(id, level, &ways, seen.away)?;
            }
            match undone {
                Some((ends, stays)) => {
                    let signature = effect.signature();
                    let effect = effect.without(&stays);
                    if !effect.is_trivial() {
                        hovered = Some(signature);
                        found.push(self.found(id, Action::Hover, effect, ends)?);
                    }
                }
                None if near => {
                    found.push(self.found(id, Action::Hover, effect, Ends::Never)?);
                    self.spoilt = true;
                    return Ok(found);
                }
                None => {
                    self.ask::<bool>(&format!("forget({level})"))?;
                }
            }
        }
        if let Some(why) = &control.refuses {
            if !control.is_link() {
                self.skip(id, why);
            }
            return Ok(found);
        }
        if let Some(clicked) = self.click_through(control, level, visible, aimed, hovered)? {
            found.push(clicked);
        }
        Ok(found)
    }

    fn found(
        &mut self,
        control: usize,
        action: Action,
        effect: Effect,
        ends: Ends,
    ) -> Result<Found> {
        Ok(Found {
            control,
            action,
            effect,
            ends,
            closes: false,
            refused: self.open()?.line.traffic.refused.clone(),
            inside: Vec::new(),
        })
    }

    /// Click a control, see what stays when the pointer has gone, and undo it.
    fn click_through(
        &mut self,
        control: &Control,
        level: usize,
        visible: &HashSet<usize>,
        aimed: Option<At>,
        hovered: Option<Vec<String>>,
    ) -> Result<Option<Found>> {
        let id = control.id;
        let ready = match aimed {
            Some(at) => Ready { at: Some(at) },
            None => self.ask(&format!("ready({level}, {id})"))?,
        };
        let Some(at) = ready.at else {
            self.skip(id, "covered by something else");
            return Ok(None);
        };
        if hovered.is_some() {
            // Whoever clicks sees first what is shown to the pointer.
            self.try_out(at, How::Hover, level, id)?;
        }
        self.open()?.line.traffic.begin();
        let seen = self.try_out(at, How::Click, level, id)?;
        let blocked = self.open()?.line.traffic.left.take();
        if seen.outer && blocked.is_none() {
            self.point(seen.away)?;
            let bounds = seen.effect.and_then(|e| e.bounds);
            let effect = Effect {
                bounds,
                ..Effect::default()
            };
            let found = self.found(id, Action::Click, effect, Ends::Never)?;
            return Ok(Some(Found {
                closes: true,
                ..found
            }));
        }
        let mut on = match (seen.effect, blocked) {
            (None, None) => return Ok(None),
            (effect, blocked) => {
                let mut effect = effect.unwrap_or_default();
                effect.left = blocked.or(effect.left);
                effect
            }
        };
        let moved = !on.address.is_empty() && on.address != self.open()?.address;
        if moved || on.left.is_some() {
            // The page would be another one now.
            let address = on.left.take().unwrap_or(on.address);
            self.spoilt = true;
            let effect = Effect {
                left: Some(address),
                bounds: on.bounds,
                ..Effect::default()
            };
            return self.found(id, Action::Click, effect, Ends::Never).map(Some);
        }
        self.point(seen.away)?;
        if on.is_trivial() || hovered.as_ref() == Some(&on.signature()) {
            return Ok(None);
        }
        let tries = if hovered.is_some() { 3 } else { 1 };
        let left: Remains = self.ask_settled(&format!("left({level}, {id}, {tries})"))?;
        let Some(after) = left.after else {
            let effect = on.without(&left.stays);
            if effect.is_trivial() {
                return Ok(None);
            }
            // Most of what goes with the pointer came with it, only later than it was waited for.
            let late = hovered.is_none() && self.comes_late(level, id, &effect)?;
            let action = if late { Action::Hover } else { Action::Click };
            return self.found(id, action, effect, Ends::Leave).map(Some);
        };
        let Some(off) = after.effect.as_ref().filter(|e| !e.is_trivial()).cloned() else {
            return Ok(None);
        };
        let shown = shown(&after, visible);
        let ways = ways(&after, &shown, off.copied.is_some());
        let Some((ends, stays)) = self.undo(id, level, &ways, after.away)? else {
            if !off.near {
                // It has nothing to do with the control.
                self.ask::<bool>(&format!("forget({level})"))?;
                return Ok(None);
            }
            self.spoilt = true;
            return self.found(id, Action::Click, off, Ends::Never).map(Some);
        };
        let apart = off.apart;
        let first = off.without(&stays);
        if first.is_trivial() {
            return Ok(None);
        }
        let inside = |c: &&Control| {
            level + 1 < DEPTH && !c.closes && c.skip.is_none() && c.refuses.is_none()
        };
        let mut found = self.found(id, Action::Click, first, ends)?;
        if !apart && !shown.iter().any(|c| inside(&c)) {
            return Ok(Some(found));
        }
        // Once more: for the controls that it shows, and because something that comes by itself
        // does not come twice.
        let ready: Ready = self.ask(&format!("ready({level}, {id})"))?;
        let Some(at) = ready.at else {
            return Ok(Some(found));
        };
        let seen = self.try_out(at, How::Click, level, id)?;
        self.point(seen.away)?;
        let left: Remains = self.ask_settled(&format!("left({level}, {id}, 1)"))?;
        let Some(after) = left.after else {
            return Ok((!apart).then_some(found));
        };
        let again = after.effect.clone().map(|e| e.limited_to(&found.effect));
        let again = again.filter(|e| e.added.len() == found.effect.added.len());
        let Some(again) = again else {
            self.spoilt = true;
            return Ok((!apart).then_some(found));
        };
        found.effect = again;
        let shown = self::shown(&after, visible);
        // Its nodes are new ones, and so is the button that closes it.
        if let (Ends::By(_), Some(close)) = (&found.ends, close(&shown)) {
            found.ends = Ends::By(close);
        }
        let mut all = visible.clone();
        all.extend(shown.iter().map(|c| c.id));
        let mut closed = false;
        for control in shown.iter().filter(inside).take(INSIDE) {
            if Instant::now() >= self.end {
                break;
            }
            found.inside.extend(self.operate(control, level + 1, &all)?);
            closed = !self.spoilt && self.back(&format!("back({level}, {id}, 1)"))?.is_some();
            if self.spoilt || closed {
                break;
            }
        }
        if !self.spoilt && !closed {
            let ways = self::ways(&after, &shown, found.effect.copied.is_some());
            match self.undo(id, level, &ways, after.away)? {
                Some((ends, _)) => found.ends = ends,
                None => self.spoilt = true,
            }
        }
        Ok(Some(found))
    }

    /// Does the pointer alone do the same, when it stays?
    fn comes_late(&mut self, level: usize, control: usize, clicked: &Effect) -> Result<bool> {
        let ready: Ready = self.ask(&format!("ready({level}, {control})"))?;
        let Some(at) = ready.at else {
            return Ok(false);
        };
        let seen = self.try_out(at, How::Wait, level, control)?;
        self.point(seen.away)?;
        let is_back = self
            .back(&format!("back({level}, {control}, 5)"))?
            .is_some();
        self.spoilt = !is_back;
        let effect = seen.effect.map(|e| e.limited_to(clicked).signature());
        Ok(is_back && effect == Some(clicked.signature()))
    }

    // ----- writing it down ---------------------------------------------------------------------

    /// Add what a control does to the file, with numbers of the file's own for new nodes.
    /// `numbers`: those that nodes of this page already have.
    fn keep(&mut self, found: Found, within: Option<usize>, numbers: &mut HashMap<usize, usize>) {
        let base = self.capture.nodes.len();
        let (nodes, styles) = (self.out.nodes.len(), self.out.styles.len());
        let Found {
            control,
            action,
            effect,
            ends,
            closes,
            refused,
            inside,
        } = found;
        let roots: HashSet<usize> = effect.added.iter().map(|a| a.node).collect();
        for (at, mut node) in effect.nodes.into_iter().enumerate() {
            let id = effect.first + at;
            let own = |p: usize| p >= effect.first && numbers.contains_key(&p);
            if !roots.contains(&id) && !node.parent.is_some_and(own) {
                continue;
            }
            let Some(parent) = node.parent.and_then(|p| known(p, base, numbers)) else {
                continue;
            };
            node.parent = Some(parent);
            self.localize(&mut node, &effect.styles);
            numbers.insert(id, base + self.out.nodes.len());
            self.out.nodes.push(node);
        }
        if base + self.out.nodes.len() > evidence::MAX_NODES || self.out.styles.len() > 4096 {
            self.out.nodes.truncate(nodes);
            self.out.styles.truncate(styles);
            self.styles.retain(|_, at| *at < styles);
            self.issue(
                "node_limit",
                "what the controls show exceeds the limits of a page",
            );
            return;
        }
        let place = &self.operator.place;
        let site = |text: String| place.on_site(&text).into_owned();
        let number = |id: usize| known(id, base, numbers);
        let Some(control) = number(control) else {
            return;
        };
        // One that is gone with what it closed has the box it was shown with.
        let node = match control.checked_sub(base) {
            None => &self.capture.nodes[control],
            Some(own) => &self.out.nodes[own],
        };
        let bounds = effect.bounds.or_else(|| match &node.content {
            Content::Element { bounds, .. } => Some(bounds.clone()),
            Content::Text { .. } => None,
        });
        let Some(bounds) = bounds else {
            return;
        };
        let mut unplaced = effect.unplaced;
        let mut lost = || {
            unplaced += 1;
            None
        };
        let state = State {
            control,
            action,
            within,
            added: (effect.added.into_iter())
                .filter_map(|a| {
                    let node = number(a.node).or_else(&mut lost)?;
                    let before = a.before.and_then(number);
                    Some(Added { node, before })
                })
                .collect(),
            removed: (effect.removed.into_iter())
                .filter_map(|n| number(n).or_else(&mut lost))
                .collect(),
            changed: (effect.changed.into_iter())
                .filter_map(|c| {
                    Some(Changed {
                        node: number(c.node).or_else(&mut lost)?,
                        before: c.before.map(site),
                        after: c.after.map(site),
                        attribute: c.attribute,
                    })
                })
                .collect(),
            texts: (effect.texts.into_iter())
                .filter_map(|t| {
                    let node = number(t.node).or_else(&mut lost)?;
                    Some(NewText { node, ..t })
                })
                .collect(),
            checked: (effect.checked.into_iter())
                .filter_map(|c| {
                    let node = number(c.node).or_else(&mut lost)?;
                    Some(Checked { node, ..c })
                })
                .collect(),
            bounds,
            ends: match ends {
                Ends::By(other) => number(other).map_or(Ends::Escape, Ends::By),
                ends => ends,
            },
            closes,
            copied: effect.copied.map(site),
            left: effect.left.map(site),
            refused: refused.into_iter().map(&site).collect(),
            unplaced,
            seen_on: None,
        };
        let index = self.out.states.len();
        self.out.states.push(state);
        for found in inside {
            self.keep(found, Some(index), numbers);
        }
    }

    /// Give a node addresses of the site and styles of the file.
    fn localize(&mut self, node: &mut Node, styles: &[BTreeMap<String, String>]) {
        let place = &self.operator.place;
        let Content::Element {
            attributes,
            style,
            pseudo,
            ..
        } = &mut node.content
        else {
            return;
        };
        for attribute in attributes {
            if let Cow::Owned(value) = place.on_site(&attribute.value) {
                attribute.value = value;
            }
        }
        for id in std::iter::once(style).chain(pseudo.values_mut()) {
            let empty = BTreeMap::new();
            let style: BTreeMap<String, String> = (styles.get(*id).unwrap_or(&empty).iter())
                .map(|(k, v)| (k.clone(), place.on_site(v).into_owned()))
                .collect();
            let key = format!("{style:?}");
            *id = *self.styles.entry(key).or_insert_with(|| {
                self.out.styles.push(style);
                self.out.styles.len() - 1
            });
        }
    }

    /// Write down what the same control does on another page with the same header or footer.
    /// `false`: something it touches is not on this page, so it has to be operated here.
    fn take(&mut self, control: &Control, known: &Known, pages: &[Remembered]) -> bool {
        let Known::Does(page, there) = *known else {
            return true;
        };
        let Some(page) = pages.get(page) else {
            return false;
        };
        let same = operated::correspond(&page.nodes, &self.capture.nodes);
        if same[there] != Some(control.id) {
            return false;
        }
        // Two pages agree by place in what they share, not in what they are about.
        let above = |id: usize| std::iter::successors(Some(id), |&id| page.nodes[id].parent);
        let bar = above(there).find(|&id| {
            matches!(&page.nodes[id].content, Content::Element { tag, .. }
                if matches!(tag.as_str(), "header" | "footer" | "nav"))
        });
        let around: HashSet<usize> = above(there).collect();
        let is_shared = |id: usize| {
            around.contains(&id)
                || page.nodes[id].parent.is_some_and(|p| around.contains(&p))
                || above(id).any(|id| Some(id) == bar)
        };
        let first = self.capture.nodes.len() + self.out.nodes.len();
        let found = (page.out).of_control(page.nodes.len(), there, first, |id| {
            same[id].filter(|_| is_shared(id))
        });
        let Some((mut nodes, mut states)) = found else {
            return false;
        };
        let total = self.capture.nodes.len() + self.out.nodes.len() + nodes.len();
        if total > evidence::MAX_NODES || self.out.styles.len() + page.out.styles.len() > 4096 {
            return false;
        }
        for node in &mut nodes {
            self.localize(node, &page.out.styles);
        }
        self.out.nodes.extend(nodes);
        let first = self.out.states.len();
        for state in &mut states {
            state.within = state.within.map(|w| w + first);
            state.seen_on = Path::new(&page.snapshot)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
        }
        self.out.states.extend(states);
        true
    }
}

/// The controls that are in sight now and were not before.
fn shown(after: &After, visible: &HashSet<usize>) -> Vec<Control> {
    let mut controls = after.controls.clone();
    controls.retain(|c| !visible.contains(&c.id) && !c.is_link());
    controls
}

/// The button that closes what is shown, by its name.
fn close(shown: &[Control]) -> Option<usize> {
    let close = shown.iter().find(|c| c.closes && c.refuses.is_none());
    close.map(|c| c.id)
}

/// What may lead back, the likely way first.
fn ways(after: &After, shown: &[Control], copied: bool) -> Vec<Way> {
    let wait = Way::Wait(Duration::from_secs(4));
    let close = close(shown).map(Way::Click);
    let mut ways: Vec<Way> = after
        .others
        .iter()
        .take(1)
        .map(|&id| Way::Click(id))
        .collect();
    if copied {
        ways.push(wait);
    }
    if !after.reached {
        ways.extend(close);
    }
    ways.extend([Way::Again, Way::Escape, Way::Outside]);
    if after.reached {
        ways.extend(close);
    }
    if !copied {
        ways.push(wait);
    }
    ways
}

/// The number in the file of a node that has one in the page.
fn known(id: usize, base: usize, numbers: &HashMap<usize, usize>) -> Option<usize> {
    if id < base {
        Some(id)
    } else {
        numbers.get(&id).copied()
    }
}
