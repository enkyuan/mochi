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

/// A container at least this wide: `@min-[448px]`, `@min-[448px]/card`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Within {
    pub min: u32,
    pub name: Option<String>,
}

/// Can a class carry this name of a container?
pub fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

impl Within {
    pub fn variant(&self) -> String {
        let name = self.name.iter().map(|n| format!("/{n}"));
        format!("@min-[{}px]{}", self.min, name.collect::<String>())
    }

    pub fn parse(variant: &str) -> Option<Within> {
        let rest = variant.strip_prefix("@min-[")?;
        let (min, name) = match rest.split_once("px]")? {
            (min, "") => (min, None),
            (min, name) => (min, Some(name.strip_prefix('/')?)),
        };
        Some(Within {
            min: min.parse().ok()?,
            name: name.map(str::to_owned),
        })
    }

    /// As what follows `@container`.
    pub fn condition(&self) -> String {
        let name = self.name.iter().map(|n| format!("{n} "));
        format!("{}(width >= {}px)", name.collect::<String>(), self.min)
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
    /// Where the answers change: the lower bounds of the intervals of the container's width.
    pub bounds: Vec<u32>,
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
    root: f64,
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
        let at = self.bounds.iter().rposition(|b| f64::from(*b) <= width);
        at.unwrap_or(0)
    }

    pub fn within(&self, size: usize) -> Option<Within> {
        (size > 0).then(|| Within {
            min: self.bounds[size],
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
        } else {
            query.holds(f64::from(self.bounds[size]), self.root)
        }
    }

    /// The same element in another capture of the page, in the sizes it is looked at here. `None`
    /// when its rules ask for others there.
    pub fn in_sizes_of(mut self, other: &Queried) -> Option<Queried> {
        let known = self.bounds.iter().all(|b| other.bounds.contains(b));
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
#[derive(Debug, Clone)]
enum Kind {
    No,
    Named(Vec<String>),
    /// It says so by a variable.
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
}

impl Containers {
    fn kind(&mut self, page: Page<'_>, width: usize, node: usize) -> Kind {
        let found = self.known.entry((width, node));
        let found = found.or_insert_with(|| kind_of(&page.cascades[width], page.snap, node));
        found.clone()
    }

    /// The nearest container of a name; `Err` when it is not known which one that is.
    fn around(
        &mut self,
        page: Page<'_>,
        width: usize,
        node: usize,
        name: Option<&str>,
    ) -> Result<Option<usize>, ()> {
        let mut at = page.snap.parent(node);
        while let Some(node) = at {
            match self.kind(page, width, node) {
                Kind::Named(names) if name.is_none_or(|n| names.iter().any(|x| x == n)) => {
                    return Ok(Some(node));
                }
                Kind::Unsure => return Err(()),
                _ => at = page.snap.parent(node),
            }
        }
        Ok(None)
    }

    /// What the container queries over an element ask, in every state its page can be in; `None`
    /// without any. `captured` is the width interval of the capture.
    pub fn queried(
        &mut self,
        page: Page<'_>,
        node: usize,
        looks: &[&Overrides],
        captured: usize,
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
            let meant = meant.map(|width| self.around(page, *width, node, name));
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
        let root = page.snap.root_font_size_px().unwrap_or(16.0);
        queries.retain(|q| names.contains(&q.name));
        let changes: BTreeSet<u32> = queries.iter().flat_map(|q| q.thresholds(root)).collect();
        let answers = |width: u32| -> Vec<Tri> {
            let all = queries.iter();
            all.map(|q| q.holds(f64::from(width), root)).collect()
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
        let own = widths().any(|w| !matches!(self.kind(page, w, node), Kind::No));
        Some(Queried {
            bounds,
            name,
            names,
            nowhere,
            there: of.iter().map(Option::is_some).collect(),
            own,
            captured: of[captured].and_then(|c| content_width(page.snap, c)),
            root,
        })
    }
}

fn kind_of(cascade: &Cascade, snap: &Snapshot, node: usize) -> Kind {
    let resolved = cascade.resolve(snap, node, None);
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
    Kind::Named(names.map(str::to_owned).collect())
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
