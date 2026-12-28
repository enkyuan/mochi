//! Operates the controls of captured pages, one after the other, and records what each does
//! (`evidence::operated`). Every page is loaded once more for it, in a context of its own, so the
//! snapshots stay what a visitor first sees. The page stays where it is: links are not followed,
//! forms not sent, and only requests that read something reach the site.
use crate::{
    crawl,
    documents::Documents,
    evidence::{
        self, Bounds, Capture, Content, Issue, Node, Viewport,
        operated::{
            self, Action, Added, Changed, Checked, Ends, NewText, Operated, SameAs, Skipped,
            Source, State,
        },
    },
};
use anyhow::{Context, Result, anyhow, ensure};
use guard::Door;
use line::Line;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use url::{Host, Position, Url};

mod guard;
mod line;
mod scroll;
mod wire;

const SCRIPT: &str = include_str!("operate.js");
/// Resolves when the page and what it names is loaded, or after three seconds, and has come to rest.
const SETTLED: &str = "(async () => {
  const pause = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));
  for (let n = 0; n < 10 && document.readyState !== 'complete'; n++) await pause(300);
  await pause(800);
  await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  await pause(400);
  return '';
})()";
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
    /// How long scrolling through one page may take at one size; nothing leaves it out.
    pub scrolling: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            controls: 40,
            time: Duration::from_secs(120),
            scrolling: Duration::from_secs(360),
        }
    }
}

impl Options {
    /// So many controls, and whether the pages are scrolled too.
    pub fn of(controls: usize, scroll: bool) -> Options {
        let mut options = Options {
            controls,
            ..Options::default()
        };
        if !scroll {
            options.scrolling = Duration::ZERO;
        }
        options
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
    /// Snapshots whose page was scrolled.
    pub scrolled: usize,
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
    /// The address that the browser takes connections at.
    pub browser: String,
    /// The capture directory.
    pub root: &'a Path,
    pub options: &'a Options,
    pub place: Place,
    /// What the snapshots show, for a site that answers every visit with another page.
    pub documents: &'a Documents,
    /// Is told the address of every file that a page loads, so that it is copied too.
    pub saw: &'a (dyn Fn(&str) + Sync),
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
    /// It does nothing, or was not operated for a reason.
    Nothing(Option<String>),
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
    controls: Vec<OnOthers>,
}

/// A control that was operated and stands on other pages as well.
struct OnOthers {
    stands: Stands,
    control: usize,
    does: bool,
    /// Why it was not clicked.
    why: Option<String>,
}

impl Shared {
    fn remember(&mut self, done: Done) {
        let size = &done.page.viewport;
        if self.pages.iter().filter(|p| p.viewport == *size).count() >= REMEMBERED {
            return;
        }
        let here = self.pages.len();
        for of in done.controls {
            let known = match of.does {
                true => Known::Does(here, of.control),
                false => Known::Nothing(of.why),
            };
            self.controls.insert(of.stands, known);
        }
        self.pages.push(done.page);
    }
}

impl Operator<'_> {
    /// Operate the controls of the captured pages: for each, its snapshots at every size.
    pub fn run(&self, pages: &[Vec<String>]) -> Result<Totals> {
        if pages.is_empty() || (self.options.controls == 0 && self.options.scrolling.is_zero()) {
            return Ok(Totals::default());
        }
        std::thread::scope(|scope| {
            let door = Door::open(scope, &self.browser)?;
            let mut totals = Totals::default();
            if self.options.controls > 0 {
                totals = self.pages(pages, &door)?;
            }
            if !self.options.scrolling.is_zero() {
                // One at a time: how long a change takes is measured.
                totals.scrolled = pages.iter().map(|page| self.scroll(page, &door)).sum();
            }
            Ok(totals)
        })
    }

    fn pages(&self, pages: &[Vec<String>], door: &Door) -> Result<Totals> {
        let mut totals = Totals::default();
        // Each page takes over what the headers and footers before it do. Several at a time know
        // the first one's, so that what is recorded does not depend on which is done first.
        let at_once = self.at_once();
        let ahead = if at_once > 1 { 1 } else { pages.len() };
        let (ahead, together) = pages.split_at(ahead.min(pages.len()));
        let mut shared = Shared::default();
        for page in ahead {
            for done in self.page(page, &shared, door) {
                totals.count(&done.page.out);
                shared.remember(done);
            }
        }
        let next = AtomicUsize::new(0);
        let work = || -> Totals {
            let mut totals = Totals::default();
            while let Some(page) = together.get(next.fetch_add(1, Ordering::Relaxed)) {
                for done in self.page(page, &shared, door) {
                    totals.count(&done.page.out);
                }
            }
            totals
        };
        std::thread::scope(|scope| {
            let workers = (0..at_once.min(together.len())).map(|_| scope.spawn(work));
            let workers: Vec<_> = workers.collect();
            for worker in workers {
                let stopped = |_| anyhow!("a page stopped the recorder");
                let done = worker.join().map_err(stopped)?;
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

    /// Operate the controls of one page at every size. Whatever goes wrong with them, the page
    /// stays captured.
    fn page(&self, snapshots: &[String], shared: &Shared, door: &Door) -> Vec<Done> {
        let mut sizes = Vec::new();
        for snapshot in snapshots {
            match evidence::load_with_digest(self.root, Path::new(snapshot)) {
                Ok((capture, sha256)) => sizes.push((snapshot, capture, sha256)),
                Err(error) => println!("    {snapshot}: not operated: {error:#}"),
            }
        }
        // What a control does at the largest size, it does at the others.
        sizes.sort_by_key(|(_, capture, _)| Reverse(capture.viewport.width));
        let mut wider = HashMap::new();
        let mut done = Vec::new();
        for (snapshot, capture, sha256) in sizes {
            let known = wider.clone();
            let mut session = Session::new(self, door, snapshot, &capture, &sha256);
            if let Err(error) = session.run(&mut wider, shared) {
                session.issue("operate_failed", &format!("{error:#}"));
            }
            session.close();
            let (mut out, mut controls) = (session.out, session.controls);
            let mut written = (out.check(&capture, &sha256))
                .and_then(|()| operated::write(self.root, Path::new(snapshot), &out));
            if let Err(error) = &written {
                // Say so in the place of what cannot be kept.
                let issue = issue("states_lost", &format!("{error:#}"));
                out.issues = vec![issue];
                (out.nodes, out.styles) = Default::default();
                (out.states, out.skipped) = Default::default();
                (wider, controls) = (known, Vec::new());
                written = operated::write(self.root, Path::new(snapshot), &out);
            }
            for problem in (out.issues.iter().map(|i| i.detail.clone()))
                .chain(written.err().map(|error| format!("{error:#}")))
            {
                println!("    {snapshot}: {problem}");
            }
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
        done
    }
}

/// Operate the controls of a capture on its own copy of the site, without the network of the site.
pub fn replay(capture: &Path, options: &Options) -> Result<Totals> {
    let root = capture.canonicalize()?;
    // States from before are replaced, whatever has become of them.
    let report = evidence::snapshots(&root)?;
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
        browser: browser.get_ws_url(),
        root: &root,
        options,
        place: Place::Replay {
            server: server.url.clone(),
            site,
        },
        documents: &Documents::default(),
        saw: &|_| {},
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
    /// It has a text, or a name that is not seen: an icon may have neither.
    named: bool,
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
    /// A list stands in another order.
    sorted: bool,
    /// Something changed at once when the control was clicked, or changed around it: it is no
    /// coincidence.
    own: bool,
    /// Something was added that may be one.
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
    /// A click closed what showed the control, and so many things came into sight in its place.
    outer: bool,
    more: usize,
}

#[derive(Debug, Deserialize)]
struct After {
    effect: Option<Effect>,
    controls: Vec<Control>,
    /// Members of the same control that were on before.
    others: Vec<usize>,
    /// The pointer reaches the control as before.
    reached: bool,
    /// It is likely to go by itself: a note, or something that has disabled the control.
    waits: bool,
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
        !self.sorted && self.is_empty()
    }

    /// Nothing that can be written down.
    fn is_empty(&self) -> bool {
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

    /// Are its nodes those of another effect, made again?
    fn has_nodes_of(&self, other: &Effect) -> bool {
        let tag = |n: &Node| match &n.content {
            Content::Element { tag, .. } => Some(tag.clone()),
            Content::Text { .. } => None,
        };
        let place = |of: &Effect, n: &Node| n.parent.map(|p| p.checked_sub(of.first).ok_or(p));
        let same = |(a, b): (&Node, &Node)| tag(a) == tag(b) && place(self, a) == place(other, b);
        self.nodes.len() == other.nodes.len() && self.nodes.iter().zip(&other.nodes).all(same)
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
    /// The numbers that the first of its nodes had each time they were made again.
    again: Vec<usize>,
    /// The controls that it shows.
    inside: Vec<(usize, Outcome)>,
}

/// What came of a control.
#[derive(Default)]
struct Outcome {
    /// The pointer has reached it, so that what it does at one size or on one page is known.
    reached: bool,
    found: Vec<Found>,
    /// Why it was not operated, or not clicked.
    skipped: Option<String>,
}

const COVERED: &str = "covered by something else";
const NO_TIME: &str = "no time left for the page";

/// A way back to the page before a control was operated.
#[derive(Clone, Copy)]
enum Way {
    Click(usize),
    Again,
    Escape,
    Outside,
    Wait(Duration),
}

impl Found {
    /// Note why controls that it shows are not operated.
    fn leave<'c>(&mut self, shown: &'c [Control], why: impl Fn(&'c Control) -> Option<&'c str>) {
        for control in shown.iter().filter(|c| !c.closes) {
            if let Some(why) = why(control) {
                let outcome = Outcome {
                    skipped: Some(why.to_owned()),
                    ..Outcome::default()
                };
                self.inside.push((control.id, outcome));
            }
        }
    }
}

// ----- one page at one size --------------------------------------------------------------------

struct Open<'a> {
    line: Line<'a>,
    /// Where the page is, without query.
    address: String,
}

struct Session<'a> {
    operator: &'a Operator<'a>,
    door: &'a Door,
    capture: &'a Capture,
    snapshot: &'a str,
    page: Option<Open<'a>>,
    loads: usize,
    /// The page is only scrolled: nothing has been done to it, and its canvases are listened to.
    scrolls: bool,
    end: Instant,
    /// The page is not what the snapshot has any more.
    spoilt: bool,
    out: Operated,
    styles: HashMap<String, usize>,
    /// About how much the nodes, styles and states take in the file, and the texts in the styles.
    bytes: usize,
    strings: HashSet<String>,
    controls: Vec<OnOthers>,
}

fn issue(code: &str, detail: &str) -> Issue {
    Issue {
        code: code.into(),
        detail: detail.chars().take(512).collect(),
        node: None,
    }
}

impl<'a> Session<'a> {
    fn new(
        operator: &'a Operator<'a>,
        door: &'a Door,
        snapshot: &'a str,
        capture: &'a Capture,
        sha256: &str,
    ) -> Session<'a> {
        Session {
            operator,
            door,
            capture,
            snapshot,
            page: None,
            loads: 0,
            scrolls: false,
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
            bytes: 0,
            strings: HashSet::new(),
            controls: Vec::new(),
        }
    }

    fn issue(&mut self, code: &str, detail: &str) {
        if self.out.issues.len() < 32 {
            self.out.issues.push(issue(code, detail));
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
            open.line.close();
        }
    }

    fn line(&mut self) -> Result<&mut Line<'a>> {
        let open = self.page.as_mut().context("no page is open")?;
        Ok(&mut open.line)
    }

    /// Load the page like the capture did, and give its nodes the numbers of the snapshot.
    fn load(&mut self) -> Result<()> {
        self.close();
        ensure!(
            self.loads < LOADS,
            "the page had to be loaded {} times already",
            self.loads
        );
        self.loads += 1;
        self.spoilt = false;
        if let Place::Live(pause) = &self.operator.place {
            self.end += pause.wait();
        }
        let open = Open {
            line: Line::open(
                &self.operator.browser,
                self.operator.saw,
                self.operator.documents,
            )?,
            address: String::new(),
        };
        let scrolls = self.scrolls;
        let line = &mut self.page.insert(open).line;
        let scripts = [
            Some(SCRIPT),
            scrolls.then_some(scroll::SCRIPT),
            scrolls.then_some(scroll::MOVING),
        ];
        // The one that listens to the canvases comes first.
        for source in scripts.into_iter().rev().flatten() {
            line.call(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({"source": source}),
            )?;
        }
        line.resize(&self.capture.viewport)?;
        let url = Url::parse(&self.capture.url)?;
        let url = self.operator.place.address(&url)?;
        let status = crawl::visit(&url, |url| line.go(url))?;
        ensure!(status < 400, "HTTP {status}");
        // As the snapshot was taken.
        line.evaluate(SETTLED).context("settle the page")?;
        // What stands in a shadow root or in a frame is not among the page's own nodes.
        let surfaces = self.capture.surfaces.values();
        let apart: HashSet<usize> = surfaces.flat_map(|s| s.children.iter().copied()).collect();
        let mut own: Vec<bool> = Vec::with_capacity(self.capture.nodes.len());
        let mut base = Vec::with_capacity(self.capture.nodes.len());
        for (id, node) in self.capture.nodes.iter().enumerate() {
            own.push(!apart.contains(&id) && node.parent.is_none_or(|p| own[p]));
            let tag = match &node.content {
                Content::Element { tag, .. } => Some(tag),
                Content::Text { .. } => None,
            };
            let parent = node.parent.filter(|_| own[id]).map_or(-1, |p| p as i64);
            base.push(json!([parent, tag, operated::key(node)]));
        }
        let found: usize = self.ask(&format!("align({})", serde_json::to_string(&base)?))?;
        let total = own.iter().filter(|own| **own).count();
        ensure!(
            found * 10 >= total * 7,
            "the page is not the captured one: {found} of its {total} nodes were found"
        );
        if !scrolls {
            self.ask::<bool>("visit()")?;
        }
        let door = self.door;
        self.line()?.guard(url, door)?;
        if scrolls {
            return Ok(());
        }
        self.ask::<bool>("watch(700)")?;
        let address = self.ask("where()")?;
        self.page.as_mut().context("no page is open")?.address = address;
        let away = self.ask("away(0)")?;
        self.point(away)
    }

    /// Ask the page's own part of this module.
    fn ask<T: DeserializeOwned>(&mut self, question: &str) -> Result<T> {
        let name = || question.split('(').next().unwrap_or("").to_owned();
        let expression =
            format!("(async(page)=>page.say(await page.{question}))(window.mochiOperate)");
        let answer = self.line()?.evaluate(&expression).with_context(name)?;
        serde_json::from_str(&answer).with_context(name)
    }

    /// Ask again while the page still loads something for what was done: the answer is about the
    /// page as it is then.
    fn ask_settled<T: DeserializeOwned>(&mut self, question: &str) -> Result<T> {
        let end = Instant::now() + STEP;
        loop {
            let answer = self.ask(question)?;
            if !self.line()?.arrived(end)? {
                return Ok(answer);
            }
        }
    }

    fn point(&mut self, at: At) -> Result<()> {
        self.line()?.point(at.x, at.y)
    }

    fn click(&mut self, at: At) -> Result<()> {
        self.line()?.click(at.x, at.y)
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
            self.line()?.enter(at.x, at.y)?;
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
                    self.line()?.escape()?;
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
        // Why the page cannot be operated any more.
        let mut over: Option<String> = None;
        for control in &controls {
            let place = (control.key.clone(), control.nth);
            let landmark = control.landmark.clone().map(|landmark| {
                let viewport = self.capture.viewport.clone();
                (viewport, landmark, control.key.clone(), control.nth)
            });
            let count = |of: &HashMap<String, usize>| of.get(&control.kind).copied().unwrap_or(0);
            if let Some(why) = &control.skip {
                self.skip(control.id, why);
                continue;
            }
            if let Some(same) = wider.get(&place) {
                self.out.skipped.push(Skipped {
                    control: control.id,
                    why: "operated at a larger size".into(),
                    same_as: Some(same.clone()),
                });
                continue;
            }
            if let Some(known) = landmark.as_ref().and_then(|l| shared.controls.get(l))
                && self.take(control, known, &shared.pages)
            {
                if !control.is_link() || matches!(known, Known::Does(..)) {
                    wider.insert(place, self.same_as(control));
                }
                continue;
            }
            let why = if !control.states && count(&silent) >= ALIKE {
                Some("others of its kind do nothing")
            } else if count(&lasting) >= ALIKE {
                Some("others of its kind cannot be undone")
            } else if operated >= self.operator.options.controls && !control.is_link() {
                Some("more controls than the limit for a page")
            } else {
                (Instant::now() >= self.end).then_some(NO_TIME)
            };
            if why.is_none() && self.spoilt && over.is_none() {
                over = self.load().err().map(|error| format!("{error:#}"));
            }
            if let Some(why) = why.or(over.as_deref()) {
                if !control.is_link() {
                    self.skip(control.id, why);
                }
                continue;
            }
            operated += usize::from(!control.is_link());
            let mut outcome = Outcome::default();
            self.try_to_operate(control, 0, &visible, &mut outcome);
            if outcome.reached && outcome.found.is_empty() && outcome.skipped.is_none() {
                *silent.entry(control.kind.clone()).or_default() += 1;
            }
            let stays = |f: &Found| f.ends == Ends::Never && f.effect.left.is_none();
            if outcome.found.iter().any(stays) {
                *lasting.entry(control.kind.clone()).or_default() += 1;
            }
            let states = self.out.states.len();
            for found in outcome.found {
                self.keep(found, None, &mut HashMap::new());
            }
            let does = self.out.states.len() > states;
            if let Some(why) = outcome.skipped.as_ref().filter(|_| !control.is_link()) {
                self.skip(control.id, why);
            }
            // One that was not reached may be at the next size, or on the next page.
            if !outcome.reached {
                continue;
            }
            if !control.is_link() || does {
                wider.insert(place, self.same_as(control));
            }
            if let Some(stands) = landmark {
                self.controls.push(OnOthers {
                    stands,
                    control: control.id,
                    does,
                    why: outcome.skipped.filter(|_| !control.is_link()),
                });
            }
        }
        if let Some(why) = over {
            self.issue("operate_failed", &why);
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

    /// Operate one control. What it is known to do is kept when something goes wrong afterwards.
    fn try_to_operate(
        &mut self,
        control: &Control,
        level: usize,
        visible: &HashSet<usize>,
        out: &mut Outcome,
    ) {
        if let Err(error) = self.operate(control, level, visible, out) {
            out.reached = false;
            out.skipped = Some(format!("failed: {error:#}"));
            self.spoilt = true;
        }
    }

    /// Operate one control. The page is what it was afterwards, or `spoilt`.
    fn operate(
        &mut self,
        control: &Control,
        level: usize,
        visible: &HashSet<usize>,
        out: &mut Outcome,
    ) -> Result<()> {
        let id = control.id;
        let Some(at) = self.ready(level, id)? else {
            out.skipped = Some(COVERED.into());
            return Ok(());
        };
        out.reached = true;
        self.line()?.begin();
        let seen = self.try_out(at, How::Hover, level, id)?;
        // Where to click: the pointer is there already when it has shown nothing.
        let mut aimed = Some(at);
        // What a visitor sees before they click.
        let mut hovered = None;
        if let Some(effect) = seen.effect.filter(|e| !e.is_trivial()) {
            aimed = None;
            self.point(seen.away)?;
            let left = self.back(&format!("back({level}, {id}, 5, true)"))?;
            let mut undone = left.map(|stays| (Ends::Leave, stays));
            if undone.is_none() && effect.own {
                let ways = [Way::Escape, Way::Outside, Way::Wait(Duration::from_secs(2))];
                undone = self.undo(id, level, &ways, seen.away)?;
            }
            match undone {
                Some((ends, stays)) => {
                    let signature = effect.signature();
                    let effect = effect.without(&stays);
                    if !effect.is_empty() {
                        hovered = Some(signature);
                        out.found.push(self.found(id, Action::Hover, effect, ends)?);
                    }
                }
                None if effect.own => {
                    self.spoilt = true;
                    if !effect.is_empty() {
                        let found = self.found(id, Action::Hover, effect, Ends::Never)?;
                        out.found.push(found);
                    }
                    if control.refuses.is_none() && level == 0 {
                        // Whoever clicks finds what the pointer has left behind.
                        self.load()?;
                        if let Some(at) = self.ready(level, id)? {
                            self.try_out(at, How::Hover, level, id)?;
                        }
                        aimed = self.ready(level, id)?;
                        self.click_through(control, level, visible, (aimed, None), out)?;
                        self.spoilt = true;
                        return Ok(());
                    }
                }
                None => {
                    self.ask::<bool>(&format!("forget({level})"))?;
                }
            }
        }
        if let Some(why) = &control.refuses {
            out.skipped = Some(why.clone());
            return Ok(());
        }
        if self.spoilt {
            out.skipped = Some("the pointer alone changes the page for good".into());
            return Ok(());
        }
        self.click_through(control, level, visible, (aimed, hovered), out)
    }

    /// Bring a control into reach, and remember the page.
    fn ready(&mut self, level: usize, control: usize) -> Result<Option<At>> {
        let ready: Ready = self.ask(&format!("ready({level}, {control})"))?;
        Ok(ready.at)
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
            refused: self.line()?.refused(),
            again: Vec::new(),
            inside: Vec::new(),
        })
    }

    /// Click a control, see what stays when the pointer has gone, and undo it. `aimed`: where it
    /// is, if the pointer is on it and has shown nothing; `hovered`: what the pointer shows.
    fn click_through(
        &mut self,
        control: &Control,
        level: usize,
        visible: &HashSet<usize>,
        (aimed, hovered): (Option<At>, Option<Vec<String>>),
        out: &mut Outcome,
    ) -> Result<()> {
        let id = control.id;
        let at = match aimed {
            Some(at) => Some(at),
            None => self.ready(level, id)?,
        };
        let Some(at) = at else {
            out.skipped = Some(COVERED.into());
            return Ok(());
        };
        if hovered.is_some() {
            // Whoever clicks sees first what is shown to the pointer.
            self.try_out(at, How::Hover, level, id)?;
        }
        self.line()?.begin();
        let seen = self.try_out(at, How::Click, level, id)?;
        let blocked = self.line()?.left();
        // It may do nothing that is seen, or nothing before the site has answered.
        let sends = self.line()?.refused().into_iter().next();
        let sends = sends.map(|url| format!("what it sends is held back: {url}"));
        if seen.outer && blocked.is_none() {
            self.point(seen.away)?;
            let effect = Effect {
                bounds: seen.effect.and_then(|e| e.bounds),
                unplaced: seen.more,
                ..Effect::default()
            };
            self.spoilt |= seen.more > 0;
            let found = self.found(id, Action::Click, effect, Ends::Never)?;
            out.found.push(Found {
                closes: true,
                ..found
            });
            return Ok(());
        }
        let mut on = match (seen.effect, blocked) {
            (None, None) => {
                out.skipped = sends;
                return Ok(());
            }
            (effect, blocked) => {
                let mut effect = effect.unwrap_or_default();
                effect.left = blocked.or(effect.left);
                effect
            }
        };
        let address = self.page.as_ref().map(|open| &open.address);
        let moved = !on.address.is_empty() && address != Some(&on.address);
        if moved || on.left.is_some() {
            let address = on.left.take().unwrap_or(on.address.clone());
            // One that opens a window has changed nothing here.
            self.spoilt = moved || !on.is_trivial();
            let effect = Effect {
                left: Some(address),
                bounds: on.bounds,
                ..Effect::default()
            };
            out.found
                .push(self.found(id, Action::Click, effect, Ends::Never)?);
            return self.point(seen.away);
        }
        self.point(seen.away)?;
        if on.is_trivial() || hovered.as_ref() == Some(&on.signature()) {
            out.skipped = sends;
            return Ok(());
        }
        let tries = if hovered.is_some() { 3 } else { 1 };
        let left: Remains = self.ask_settled(&format!("left({level}, {id}, {tries})"))?;
        let Some(mut after) = left.after else {
            let effect = on.without(&left.stays);
            if !effect.is_empty() {
                // Most of what goes with the pointer came with it, only later than it was waited
                // for.
                let late = hovered.is_none() && self.comes_late(level, id, &effect)?;
                let action = if late { Action::Hover } else { Action::Click };
                out.found.push(self.found(id, action, effect, Ends::Leave)?);
            }
            return Ok(());
        };
        let Some(off) = after.effect.take().filter(|e| !e.is_trivial()) else {
            return Ok(());
        };
        let shown = shown(&after, visible);
        let ways = ways(&after, &shown, &off);
        let undone = self.undo(id, level, &ways, after.away)?;
        if off.is_empty() {
            self.spoilt = undone.is_none();
            out.skipped = Some("only puts a list in another order".into());
            return Ok(());
        }
        let Some((ends, stays)) = undone else {
            if off.own {
                self.spoilt = true;
                out.found
                    .push(self.found(id, Action::Click, off, Ends::Never)?);
            } else if after.reached {
                // It has nothing to do with the control.
                self.ask::<bool>(&format!("forget({level})"))?;
            } else {
                self.spoilt = true;
                out.skipped = Some("what came up after it may not be its doing".into());
            }
            return Ok(());
        };
        let in_doubt = off.apart || !off.own;
        let effect = off.without(&stays);
        if effect.is_empty() {
            return Ok(());
        }
        let mut found = self.found(id, Action::Click, effect, ends)?;
        let done = self.once_more(&mut found, level, visible, shown, in_doubt);
        if !matches!(done, Ok(false)) {
            out.found.push(found);
        }
        done.map(drop)
    }

    /// Click a control again whose effect was undone: for the controls that it shows, and, when it
    /// is `in_doubt`, because something that comes by itself does not come twice. `false`: it did
    /// not.
    fn once_more(
        &mut self,
        found: &mut Found,
        level: usize,
        visible: &HashSet<usize>,
        shown: Vec<Control>,
        in_doubt: bool,
    ) -> Result<bool> {
        const GONE: &str = "what shows it did not come up again";
        let id = found.control;
        let is_to_do = |c: &Control| !c.closes && why_not(c, level).is_none();
        if !in_doubt && !shown.iter().any(is_to_do) {
            found.leave(&shown, |c| why_not(c, level));
            return Ok(true);
        }
        let Some((again, mut now)) = self.open_again(level, id, &found.effect)? else {
            found.leave(&shown, |c| why_not(c, level).or(Some(GONE)));
            return Ok(!in_doubt);
        };
        let shown = self::shown(&now, visible);
        let first = again.first;
        let is_alike = again.has_nodes_of(&found.effect);
        if is_alike {
            found.again.push(first);
            found.effect = std::mem::take(&mut found.effect).limited_to(&again);
        } else {
            found.effect = again;
            // The button that closes it is another one too.
            if let (Ends::By(_), Some(close)) = (&found.ends, close(&shown)) {
                found.ends = Ends::By(close);
            }
        }
        found.leave(&shown, |c| why_not(c, level));
        let mut to_do: Vec<Control> = shown.into_iter().filter(is_to_do).collect();
        // Last those with nothing but an icon: most of them close what they stand in.
        to_do.sort_by_key(|c| !c.named);
        // The number of its first node as it is now.
        let mut moved = first;
        let mut is_open = true;
        for (n, mut control) in to_do.into_iter().enumerate() {
            let why = if self.spoilt {
                Some("what shows it could not be brought back")
            } else if n >= INSIDE {
                Some("more controls than the limit for what one shows")
            } else {
                (Instant::now() >= self.end).then_some(NO_TIME)
            };
            if let Some(why) = why {
                found.leave(&[control], |_| Some(why));
                continue;
            }
            if !is_open {
                // The one before has closed it.
                match self.open_again(level, id, &found.effect)? {
                    Some((again, after)) if again.has_nodes_of(&found.effect) => {
                        found.again.push(again.first);
                        (moved, now) = (again.first, after);
                    }
                    _ => {
                        self.spoilt = true;
                        found.leave(&[control], |_| Some(GONE));
                        continue;
                    }
                }
            }
            if control.id >= first {
                control.id = control.id - first + moved;
            }
            let mut all = visible.clone();
            all.extend(self::shown(&now, visible).iter().map(|c| c.id));
            let mut outcome = Outcome::default();
            self.try_to_operate(&control, level + 1, &all, &mut outcome);
            found.inside.push((control.id, outcome));
            is_open = self.spoilt
                || self
                    .back(&format!("back({level}, {id}, 1, false)"))?
                    .is_none();
        }
        if !self.spoilt && is_open {
            let ways = ways(&now, &self::shown(&now, visible), &found.effect);
            match self.undo(id, level, &ways, now.away)? {
                Some((ends, _)) if !is_alike => found.ends = ends,
                Some(_) => {}
                None => self.spoilt = true,
            }
        }
        Ok(true)
    }

    /// Click a control once more that has done `first` and was undone. `None`: it does something
    /// else now, or nothing.
    fn open_again(
        &mut self,
        level: usize,
        control: usize,
        first: &Effect,
    ) -> Result<Option<(Effect, After)>> {
        let Some(at) = self.ready(level, control)? else {
            return Ok(None);
        };
        let seen = self.try_out(at, How::Click, level, control)?;
        self.point(seen.away)?;
        let left: Remains = self.ask_settled(&format!("left({level}, {control}, 1)"))?;
        let Some(mut after) = left.after else {
            return Ok(None);
        };
        let again = after.effect.take().map(|e| e.limited_to(first));
        let again = again.filter(|e| !e.is_empty() && e.added.len() == first.added.len());
        self.spoilt |= again.is_none();
        Ok(again.map(|effect| (effect, after)))
    }

    /// Does the pointer alone do the same, when it stays?
    fn comes_late(&mut self, level: usize, control: usize, clicked: &Effect) -> Result<bool> {
        let Some(at) = self.ready(level, control)? else {
            return Ok(false);
        };
        let seen = self.try_out(at, How::Wait, level, control)?;
        self.point(seen.away)?;
        let is_back = self
            .back(&format!("back({level}, {control}, 5, true)"))?
            .is_some();
        self.spoilt = !is_back;
        let effect = seen.effect.map(|e| e.limited_to(clicked).signature());
        Ok(is_back && effect == Some(clicked.signature()))
    }

    // ----- writing it down ---------------------------------------------------------------------

    /// Add what a control does to the file, and what the controls do that it shows. What the file
    /// cannot hold is left out with the reason.
    fn keep(&mut self, found: Found, within: Option<usize>, numbers: &mut HashMap<usize, usize>) {
        let (nodes, styles) = (self.out.nodes.len(), self.out.styles.len());
        let (states, bytes) = (self.out.states.len(), self.bytes);
        let base = self.capture.nodes.len();
        let Some(control) = known(found.control, base, numbers) else {
            return;
        };
        let Err(why) = self.put(control, found, within, numbers) else {
            return;
        };
        self.out.nodes.truncate(nodes);
        self.out.styles.truncate(styles);
        self.out.states.truncate(states);
        self.styles.retain(|_, at| *at < styles);
        self.bytes = bytes;
        self.strings.clear();
        self.strings.extend(texts(&self.out.styles).cloned());
        numbers.retain(|_, own| *own < base + nodes);
        self.skip(control, &format!("cannot be kept: {why:#}"));
    }

    /// `numbers`: those that nodes of this page already have, with numbers of the file's own for
    /// new ones.
    fn put(
        &mut self,
        control: usize,
        found: Found,
        within: Option<usize>,
        numbers: &mut HashMap<usize, usize>,
    ) -> Result<()> {
        let base = self.capture.nodes.len();
        let (nodes, styles) = (self.out.nodes.len(), self.out.styles.len());
        let Found {
            control: _,
            action,
            effect,
            ends,
            closes,
            refused,
            again,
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
            for first in std::iter::once(&effect.first).chain(&again) {
                numbers.insert(first + at, base + self.out.nodes.len());
            }
            self.out.nodes.push(node);
        }
        let place = &self.operator.place;
        let site = |text: String| place.on_site(&text).into_owned();
        let number = |id: usize| known(id, base, numbers);
        // One that is gone with what it closed has the box it was shown with.
        let node = match control.checked_sub(base) {
            None => &self.capture.nodes[control],
            Some(own) => &self.out.nodes[own],
        };
        let bounds = effect.bounds.or_else(|| match &node.content {
            Content::Element { bounds, .. } => Some(bounds.clone()),
            Content::Text { .. } => None,
        });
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
            bounds: bounds.context("it has no box")?,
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
        self.out.check(self.capture, &self.out.snapshot_sha256)?;
        let new = (&self.out.nodes[nodes..], &self.out.states[index..]);
        self.bytes += serde_json::to_vec(&new)?.len();
        // A style is a list of pairs of numbers, those of its texts.
        for text in texts(&self.out.styles[styles..]) {
            self.bytes += 7;
            if !self.strings.contains(text) {
                self.bytes += text.len() + 3;
                self.strings.insert(text.clone());
            }
        }
        ensure!(
            self.bytes as u64 <= evidence::MAX_BYTES / 10 * 9,
            "what the controls of the page show is too much for a file"
        );
        for (control, outcome) in inside {
            for found in outcome.found {
                self.keep(found, Some(index), numbers);
            }
            if let (Some(why), Some(control)) = (outcome.skipped, known(control, base, numbers)) {
                self.skip(control, &why);
            }
        }
        Ok(())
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
        let (page, there) = match known {
            Known::Does(page, there) => (*page, *there),
            Known::Nothing(why) => {
                if let Some(why) = why {
                    self.skip(control.id, why);
                }
                return true;
            }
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

/// Why a control that another one shows is left alone, or `None`.
fn why_not(control: &Control, level: usize) -> Option<&str> {
    let says = control.skip.as_deref().or(control.refuses.as_deref());
    says.or((level + 1 >= DEPTH).then_some("stands in what a control shows that another one shows"))
}

/// What may lead back, the likely way first.
fn ways(after: &After, shown: &[Control], effect: &Effect) -> Vec<Way> {
    let mut ways: Vec<Way> = (after.others.iter().take(1))
        .map(|&id| Way::Click(id))
        .collect();
    if effect.is_empty() {
        // A list stands in another order.
        ways.push(Way::Again);
        return ways;
    }
    let wait = Way::Wait(Duration::from_secs(4));
    let is_first = effect.copied.is_some() || after.waits;
    let close = close(shown).map(Way::Click);
    if is_first {
        ways.push(wait);
    }
    if !after.reached {
        ways.extend(close);
    }
    ways.extend([Way::Again, Way::Escape, Way::Outside]);
    if after.reached {
        ways.extend(close);
    }
    // What covers the control may be closed by a button that does not say so.
    let may = |c: &&Control| !after.reached && !c.closes && why_not(c, 0).is_none();
    let (named, icons): (Vec<&Control>, _) = shown.iter().filter(may).partition(|c| c.named);
    ways.extend(icons.iter().take(2).map(|c| Way::Click(c.id)));
    if !is_first {
        ways.push(wait);
    }
    ways.extend(named.iter().take(3).map(|c| Way::Click(c.id)));
    ways
}

/// Every name and every value in some styles.
fn texts(styles: &[BTreeMap<String, String>]) -> impl Iterator<Item = &String> {
    let pairs = styles.iter().flatten();
    pairs.flat_map(|(name, value)| [name, value])
}

/// The number in the file of a node that has one in the page.
fn known(id: usize, base: usize, numbers: &HashMap<usize, usize>) -> Option<usize> {
    if id < base {
        Some(id)
    } else {
        numbers.get(&id).copied()
    }
}
