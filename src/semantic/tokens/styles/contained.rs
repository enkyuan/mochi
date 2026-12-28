//! Container queries: what an element looks like in a container of every size.
//!
//! The rules behind `@container` are decided for each interval between the widths they name, like
//! those behind `@media`, and what differs is written with Tailwind's container variants
//! (`@min-[448px]:flex-row`). The narrowest container gives the classes without one. Which
//! element is the container is not said: it is the nearest one in the rebuilt page as well, since
//! `container-type` and `container-name` are declarations like any other.
//!
//! An element that asks two containers follows the first; what depends on the other one stays
//! undecided, and so does a condition on something else than the width.

use super::super::capture::Snapshot;
use super::super::cascade::{Cascade, winner_cmp};
use super::super::container::Query;
use super::super::css;
use super::super::selector::{Dom, Tri};
use super::switches::{EditedDom, Gate, Overrides};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// What the width of a container is counted in. `Rem` where all conditions on it are: it follows
/// the font size of the page, which may depend on the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Unit {
    Px,
    Rem,
}

impl Unit {
    fn name(self) -> &'static str {
        match self {
            Unit::Px => "px",
            Unit::Rem => "rem",
        }
    }

    /// In how many parts one is counted.
    fn parts(self) -> u32 {
        match self {
            Unit::Px => 100,
            Unit::Rem => 1000,
        }
    }
}

/// A container at least this wide: `@min-[448px]`, `@min-[28rem]/card`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Within {
    /// In parts of the unit ([`Unit::parts`]).
    pub min: u32,
    pub unit: Unit,
    pub name: Option<String>,
}

/// Can a class carry this name of a container?
pub fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

impl Within {
    fn width(&self) -> String {
        let width = f64::from(self.min) / f64::from(self.unit.parts());
        format!("{width}{}", self.unit.name())
    }

    pub fn variant(&self) -> String {
        let name = self.name.iter().map(|n| format!("/{n}"));
        format!("@min-[{}]{}", self.width(), name.collect::<String>())
    }

    pub fn parse(variant: &str) -> Option<Within> {
        let (width, name) = variant.strip_prefix("@min-[")?.split_once(']')?;
        let units = [Unit::Rem, Unit::Px].into_iter();
        let (unit, min) = units
            .filter_map(|unit| Some((unit, width.strip_suffix(unit.name())?)))
            .next()?;
        let min = min.parse::<f64>().ok().filter(|m| *m >= 0.0)?;
        Some(Within {
            min: (min * f64::from(unit.parts())).round() as u32,
            unit,
            name: match name {
                "" => None,
                name => Some(name.strip_prefix('/')?.to_owned()),
            },
        })
    }

    /// As what follows `@container`.
    pub fn condition(&self) -> String {
        let name = self.name.iter().map(|n| format!("{n} "));
        format!("{}(width >= {})", name.collect::<String>(), self.width())
    }
}

/// What a class asks for beside the width of the page and the pointer: the size of the container,
/// and the state of the control the element belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct When {
    pub within: Option<Within>,
    pub gate: Option<Gate>,
}

impl When {
    /// Nothing.
    pub const ALWAYS: &'static When = &When {
        within: None,
        gate: None,
    };

    /// Does something written for this apply in a look? The looks behind two gates are not
    /// combined.
    pub fn applies(&self, look: &When) -> bool {
        let wide = |w: &Within| look.within.as_ref().is_some_and(|l| w.min <= l.min);
        self.within.as_ref().is_none_or(wide) && (self.gate.is_none() || self.gate == look.gate)
    }

    /// How much it adds to the specificity of a rule: the size of a container nothing.
    pub fn conditions(&self) -> u32 {
        self.gate.as_ref().map_or(0, Gate::conditions)
    }
}

impl From<Gate> for When {
    fn from(gate: Gate) -> When {
        When {
            within: None,
            gate: Some(gate),
        }
    }
}

/// What the container queries over one element ask.
#[derive(Debug, Clone)]
pub struct Queried {
    /// Where the answers change: the lower bounds of the intervals of the container's width, in
    /// parts of the unit.
    pub bounds: Vec<u32>,
    unit: Unit,
    /// The name to ask for it by.
    name: Option<String>,
    /// The names by which the queries mean this container.
    names: Vec<Option<String>>,
    /// Names no element around has.
    nowhere: Vec<Option<String>>,
    /// By width interval of the page: is there a container?
    there: Vec<bool>,
    /// The element is a container itself: that is the one its pseudo-elements ask.
    own: bool,
    /// How wide the container is in the capture.
    captured: Option<f64>,
    /// Pixels in one `rem`: 1 where all lengths are in it, and `None` where that depends on the
    /// window.
    root: Option<f64>,
}

impl Queried {
    /// In how many sizes of the container the element is looked at.
    pub fn sizes(&self) -> usize {
        self.bounds.len()
    }

    /// The size it has in the capture. Without a box no condition on it holds; the narrowest one
    /// is taken.
    pub fn captured(&self) -> usize {
        let width = self.captured.unwrap_or(0.0);
        let parts = f64::from(self.unit.parts());
        let at = self
            .bounds
            .iter()
            .rposition(|b| f64::from(*b) <= width * parts + 1e-6);
        at.unwrap_or(0)
    }

    pub fn within(&self, size: usize) -> Option<Within> {
        (size > 0).then(|| Within {
            min: self.bounds[size],
            unit: self.unit,
            name: self.name.clone(),
        })
    }

    /// For one width interval of the page alone.
    pub fn at_width(&self, width: usize) -> Queried {
        Queried {
            there: vec![self.there[width]],
            ..self.clone()
        }
    }

    fn answer(&self, width: usize, size: usize, of_pseudo: bool, query: &Query) -> Tri {
        if of_pseudo && self.own {
            Tri::Unknown
        } else if self.nowhere.contains(&query.name) {
            Tri::No
        } else if !self.names.contains(&query.name) {
            Tri::Unknown
        } else if !self.there[width] {
            Tri::No
        } else if self.root.is_none() && query.units().contains("rem") {
            Tri::Unknown
        } else {
            let width = f64::from(self.bounds[size]) / f64::from(self.unit.parts());
            query.holds(width, self.root.unwrap_or(16.0))
        }
    }

    /// The same element in another capture of the page, in the sizes it is looked at here. `None`
    /// when its rules ask for others there.
    pub fn in_sizes_of(mut self, other: &Queried) -> Option<Queried> {
        let known = self.unit == other.unit && self.bounds.iter().all(|b| other.bounds.contains(b));
        self.bounds.clone_from(&other.bounds);
        known.then_some(self)
    }
}

/// A page in which one element's container has one of its sizes.
pub struct InContainer<'a, D: Dom + ?Sized> {
    pub inner: &'a D,
    pub node: usize,
    pub queried: Option<&'a Queried>,
    /// The width interval of the page.
    pub width: usize,
    /// The interval of [`Queried::bounds`].
    pub size: usize,
}

impl<D: Dom + ?Sized> Dom for InContainer<'_, D> {
    fn tag(&self, node: usize) -> &str {
        self.inner.tag(node)
    }
    fn attr(&self, node: usize, name: &str) -> Option<&str> {
        self.inner.attr(node, name)
    }
    fn parent(&self, node: usize) -> Option<usize> {
        self.inner.parent(node)
    }
    fn element_children(&self, node: usize) -> &[usize] {
        self.inner.element_children(node)
    }
    fn is_empty(&self, node: usize) -> bool {
        self.inner.is_empty(node)
    }
    fn state(&self, node: usize, name: &str) -> Tri {
        self.inner.state(node, name)
    }
    fn container(&self, node: usize, of_pseudo: bool, query: &Query) -> Tri {
        match self.queried.filter(|_| node == self.node) {
            Some(q) => q.answer(self.width, self.size, of_pseudo, query),
            None => self.inner.container(node, of_pseudo, query),
        }
    }
}

/// Is an element a container for the width of what is inside, and under which names?
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    No,
    Named(Vec<String>),
    /// It says that it is one, but without a block of its own no condition on it holds.
    Boxless(Vec<String>),
    /// It says so by a variable, or only in some state of the page.
    Unsure,
}

/// One capture of a page with its cascade per width interval.
#[derive(Clone, Copy)]
pub struct Page<'a> {
    pub snap: &'a Snapshot,
    pub cascades: &'a [Cascade],
    /// First width interval with the same active rules, per interval.
    pub rep_of: &'a [usize],
}

/// The elements of a page looked at so far.
#[derive(Default)]
pub struct Containers {
    known: HashMap<(usize, usize), Kind>,
    /// By state of the page as well: is it the same there?
    kept: HashMap<(*const Overrides, usize, usize), bool>,
}

impl Containers {
    fn kind(&mut self, page: Page<'_>, looks: &[&Overrides], width: usize, node: usize) -> Kind {
        let cascade = &page.cascades[width];
        let found = self.known.entry((width, node));
        let found = found.or_insert_with(|| kind_of(cascade, page.snap, page.snap, node));
        let found = found.clone();
        for overrides in looks {
            let key = (std::ptr::from_ref(*overrides), width, node);
            let kept = self.kept.entry(key).or_insert_with(|| {
                let dom = EditedDom {
                    inner: page.snap,
                    overrides,
                };
                kind_of(cascade, page.snap, &dom, node) == found
            });
            if !*kept {
                return Kind::Unsure;
            }
        }
        found
    }

    /// The nearest container of a name; `Err` when it is not known which one that is.
    fn around(
        &mut self,
        page: Page<'_>,
        looks: &[&Overrides],
        width: usize,
        node: usize,
        name: Option<&str>,
    ) -> Result<Option<usize>, ()> {
        let mut at = page.snap.parent(node);
        let is_meant = |names: &[String]| name.is_none_or(|n| names.iter().any(|x| x == n));
        while let Some(node) = at {
            match self.kind(page, looks, width, node) {
                Kind::Named(names) if is_meant(&names) => return Ok(Some(node)),
                Kind::Boxless(names) if is_meant(&names) => return Ok(None),
                Kind::Unsure => return Err(()),
                _ => at = page.snap.parent(node),
            }
        }
        Ok(None)
    }

    /// What the container queries over an element ask, in every state its page can be in; `None`
    /// without any. `captured` is the width interval of the capture, `like` the same element in
    /// another one, whose unit is used.
    pub fn queried(
        &mut self,
        page: Page<'_>,
        node: usize,
        looks: &[&Overrides],
        captured: usize,
        like: Option<&Queried>,
    ) -> Option<Queried> {
        let widths = || (0..page.rep_of.len()).filter(|i| page.rep_of[*i] == *i);
        let mut queries: Vec<Rc<Query>> = Vec::new();
        for width in widths() {
            for overrides in looks {
                let dom = EditedDom {
                    inner: page.snap,
                    overrides,
                };
                for query in page.cascades[width].queries(&dom, node) {
                    if !queries.contains(&query) {
                        queries.push(query);
                    }
                }
            }
        }
        if queries.is_empty() {
            return None;
        }
        let mut names: Vec<Option<String>> = Vec::new();
        let mut nowhere = Vec::new();
        // By width interval, the container that the first name means.
        let mut of: Option<Vec<Option<usize>>> = None;
        for query in &queries {
            if names.contains(&query.name) || nowhere.contains(&query.name) {
                continue;
            }
            let name = query.name.as_deref();
            let meant = page.rep_of.iter();
            let meant = meant.map(|width| self.around(page, looks, *width, node, name));
            let Ok(meant) = meant.collect::<Result<Vec<_>, _>>() else {
                continue;
            };
            if meant.iter().all(Option::is_none) {
                // The capture may know of one that its stylesheets do not tell.
                if shown_around(page.snap, node) {
                    continue;
                }
                nowhere.push(query.name.clone());
            } else if *of.get_or_insert_with(|| meant.clone()) == meant {
                names.push(query.name.clone());
            }
        }
        let of = of.unwrap_or_else(|| vec![None; page.rep_of.len()]);
        let name = match names.contains(&None) {
            true => None,
            false => names.first().cloned().flatten(),
        };
        if !name.as_deref().is_none_or(is_name) {
            return None;
        }
        queries.retain(|q| names.contains(&q.name));
        // `rem` in a condition follows the page's font size. Beside pixels only a fixed one can be
        // told.
        let units: BTreeSet<String> = queries.iter().flat_map(|q| q.units()).collect();
        let pixels = page.snap.root_font_size_px().unwrap_or(16.0);
        let (has_rem, has_others) = (units.contains("rem"), units.iter().any(|u| u != "rem"));
        let (unit, root) = match (like, has_rem) {
            (Some(like), _) if like.unit == Unit::Rem && has_others => return None,
            (Some(like), _) if like.unit == Unit::Rem => (Unit::Rem, Some(1.0)),
            (Some(like), _) => (Unit::Px, like.root.map(|_| pixels)),
            (None, true) if !has_others => (Unit::Rem, Some(1.0)),
            (None, true) => (Unit::Px, (!root_grows(page)).then_some(pixels)),
            (None, false) => (Unit::Px, Some(pixels)),
        };
        if root.is_none() {
            queries.retain(|q| !q.units().contains("rem"));
        }
        let (parts, root_px) = (unit.parts(), root.unwrap_or(pixels));
        let changes = queries.iter().flat_map(|q| q.thresholds(root_px, parts));
        let changes: BTreeSet<u32> = changes.collect();
        let answers = |width: u32| -> Vec<Tri> {
            let width = f64::from(width) / f64::from(parts);
            queries.iter().map(|q| q.holds(width, root_px)).collect()
        };
        let mut bounds = vec![0];
        let mut last = answers(0);
        for width in changes {
            let now = answers(width);
            if now != last {
                bounds.push(width);
                last = now;
            }
        }
        let own = widths().any(|w| !matches!(self.kind(page, looks, w, node), Kind::No));
        Some(Queried {
            bounds,
            unit,
            name,
            names,
            nowhere,
            there: of.iter().map(Option::is_some).collect(),
            own,
            captured: (of[captured].and_then(|c| content_width(page.snap, c))).map(|width| {
                match unit {
                    Unit::Px => width,
                    Unit::Rem => width / pixels,
                }
            }),
            root,
        })
    }
}

/// Does the font size of the page depend on the window?
fn root_grows(page: Page<'_>) -> bool {
    let snap = page.snap;
    let Some(root) = (0..snap.nodes.len()).find(|n| snap.tag(*n) == "html") else {
        return false;
    };
    let mut sizes = page.rep_of.iter().map(|width| {
        let resolved = page.cascades[*width].resolve(snap, root, None);
        let sure = !resolved.uncertain.contains("font-size");
        let size = resolved.winners.get("font-size");
        let size = size.map_or(String::new(), |w| css::to_css(&css::trim(&w.value)));
        let plain = size
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "%. ".contains(c));
        let of_window = ["vw", "vh", "vmin", "vmax", "vi", "vb"];
        let fixed = plain && !of_window.iter().any(|unit| size.ends_with(unit));
        (sure && fixed).then_some(size)
    });
    let first = sizes.next().flatten();
    first.is_none() || sizes.any(|size| size != first)
}

/// Tags without a block of their own, those with a hyphen aside.
const INLINE: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font", "i", "ins",
    "kbd", "label", "mark", "output", "q", "s", "samp", "small", "span", "strong", "sub", "sup",
    "time", "u", "var",
];

/// `dom`: the page `snap`, perhaps in another state.
fn kind_of(cascade: &Cascade, snap: &Snapshot, dom: &dyn Dom, node: usize) -> Kind {
    let resolved = cascade.resolve(dom, node, None);
    let props = ["container-type", "container-name", "container"];
    let unsure = |p: &&str| resolved.uncertain.contains(*p);
    let mut said: Vec<_> = props
        .iter()
        .filter_map(|p| Some((*p, resolved.winners.get(*p)?)))
        .collect();
    said.sort_by(|a, b| winner_cmp(a.1, b.1));
    let mut size = String::new();
    let mut names = String::new();
    for (prop, winner) in said {
        let value = css::to_css(&css::trim(&winner.value));
        let (name, kind) = match prop {
            "container-type" => (None, Some(value)),
            "container-name" => (Some(value), None),
            _ => match value.split_once('/') {
                Some((name, kind)) => (Some(name.trim().into()), Some(kind.trim().into())),
                None => (Some(value), Some(String::new())),
            },
        };
        names = name.unwrap_or(names);
        size = kind.unwrap_or(size);
    }
    if props.iter().any(unsure) || size.contains("var(") || names.contains("var(") {
        return Kind::Unsure;
    }
    let sized = |word: &str| matches!(&*word.to_ascii_lowercase(), "size" | "inline-size");
    if !size.split_whitespace().any(sized) {
        return Kind::No;
    }
    let names = names.split_whitespace().filter(|n| *n != "none");
    let names = names.map(str::to_owned).collect();
    // An inline element that floats or is an
    // item of a flex box is a block.
    let shown = snap.computed(node).and_then(|c| c.get("display"));
    let shown = shown.map_or("", String::as_str);
    let said = resolved.winners.get("display");
    let said = said.map(|w| css::to_css(&css::trim(&w.value)).to_ascii_lowercase());
    let tag = snap.tag(node);
    let of_tag = match tag.contains('-') || INLINE.contains(&tag) {
        true => "inline",
        false => "block",
    };
    match said.as_deref().unwrap_or(of_tag) {
        _ if resolved.uncertain.contains("display") => Kind::Unsure,
        said if said.contains("var(") => Kind::Unsure,
        "contents" => Kind::Boxless(names),
        "inline" if matches!(shown, "inline" | "contents") => Kind::Boxless(names),
        "inline" if shown == "none" => Kind::Unsure,
        _ => Kind::Named(names),
    }
}

/// Has the capture a container around an element?
fn shown_around(snap: &Snapshot, node: usize) -> bool {
    std::iter::successors(snap.parent(node), |n| snap.parent(*n)).any(|n| {
        let kind = snap.computed(n).and_then(|c| c.get("container-type"));
        kind.is_some_and(|k| k.contains("size"))
    })
}

/// The width a container has for what is inside; `None` without a box.
fn content_width(snap: &Snapshot, node: usize) -> Option<f64> {
    let outer = snap.element(node)?.bounds?[2];
    let computed = snap.computed(node)?;
    let px = |prop: &str| -> Option<f64> { computed.get(prop)?.strip_suffix("px")?.parse().ok() };
    let around = [
        "padding-left",
        "padding-right",
        "border-left-width",
        "border-right-width",
    ];
    let around: f64 = around.iter().filter_map(|p| px(p)).sum();
    // A transform changes the box, not what the queries ask for.
    match (px("width"), computed.get("box-sizing").map(String::as_str)) {
        (Some(width), Some("border-box")) => Some(width - around),
        (Some(width), Some(_)) => Some(width),
        _ => Some(outer - around),
    }
}
