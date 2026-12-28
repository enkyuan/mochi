//! Custom properties that an element says again although one around it hands down the same: a rule
//! such as `[class*="Search"] { --search-text: var(--text) }` gives them to every element whose
//! class it matches. Written once, on the outermost of them, they hold for all of it.
use super::layers::{Layer, State};
use super::switches::SwitchPlan;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The custom properties not to write, by element.
pub type Inherited = HashMap<usize, BTreeSet<String>>;

/// The layers of an element in every look: at rest and in every forced state.
pub type InLooks = Vec<(Vec<Layer>, BTreeMap<State, Vec<Layer>>)>;

/// What an element says of one custom property.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Said {
    /// By width.
    at_rest: Vec<Option<String>>,
    /// The switch of each gate that changes it, whether its look is the *off* one, and what the
    /// element says then.
    gates: BTreeSet<(usize, bool, Vec<Option<String>>)>,
}

/// How to look at the elements of a page.
pub struct Page<'a> {
    pub parent: &'a dyn Fn(usize) -> Option<usize>,
    /// The element at the size of the capture in every look: what it says at all.
    pub captured: &'a dyn Fn(usize) -> Vec<Layer>,
    pub looks: &'a dyn Fn(usize) -> InLooks,
    /// What the element has without any class.
    pub floor: &'a dyn Fn(usize) -> Vec<Layer>,
    /// The properties of its `style` attribute.
    pub inline: &'a dyn Fn(usize) -> BTreeSet<String>,
    pub switches: &'a SwitchPlan,
    /// `@property`, `@keyframes`: what they name is not simply handed down.
    pub at_rules: &'a str,
}

/// Every `--name` in a text.
fn names(text: &str) -> BTreeSet<&str> {
    let is_name = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let words = text.split(|c: char| !is_name(c));
    words
        .filter(|w| w.starts_with("--") && w.len() > 2)
        .collect()
}

/// What the element says of its custom properties, without those that a forced state changes or
/// that depend on something the capture cannot tell.
fn said(page: &Page<'_>, node: usize) -> BTreeMap<String, Option<Said>> {
    let looks = (page.looks)(node);
    let layers = || {
        let all = looks.iter();
        all.flat_map(|(rest, states)| rest.iter().chain(states.values().flatten()))
    };
    let all: BTreeSet<&String> = layers()
        .flat_map(|l| l.decls.keys().chain(&l.uncertain))
        .filter(|p| p.starts_with("--"))
        .collect();
    let gates = page.switches.gates(node);
    let one = |prop: &String| -> Option<Said> {
        let value = |l: &Layer| l.decls.get(prop).cloned();
        if layers().any(|l| l.uncertain.contains(prop)) {
            return None;
        }
        let mut values = Vec::new();
        for (rest, states) in &looks {
            let own: Vec<Option<String>> = rest.iter().map(value).collect();
            let steady = |layers: &Vec<Layer>| layers.iter().map(value).eq(own.iter().cloned());
            if !states.values().all(steady) {
                return None;
            }
            values.push(own);
        }
        let at_rest = values.first()?.clone();
        let changed = gates.iter().zip(values.into_iter().skip(1));
        let gates = changed
            .filter(|(_, v)| *v != at_rest)
            .map(|(g, v)| (g.switch, g.inverted, v))
            .collect();
        Some(Said { at_rest, gates })
    };
    let all = all.into_iter().map(|p| (p.clone(), one(p)));
    all.collect()
}

/// The custom properties that each of these elements gets from around it anyway.
pub fn inherited(page: &Page<'_>, nodes: &[usize]) -> Inherited {
    let own = names(page.at_rules);
    let custom = |node: usize| -> BTreeSet<String> {
        let layers = (page.captured)(node).into_iter();
        let all = layers.flat_map(|l| l.decls.into_keys());
        all.filter(|p| p.starts_with("--") && !own.contains(p.as_str()))
            .collect()
    };
    let first: HashMap<usize, BTreeSet<String>> = nodes.iter().map(|n| (*n, custom(*n))).collect();
    let around = |node: usize| std::iter::successors((page.parent)(node), |n| (page.parent)(*n));
    let mut known: HashMap<usize, BTreeMap<String, Option<Said>>> = HashMap::new();
    let mut out = Inherited::new();
    for &node in nodes {
        let handed: BTreeSet<&String> = around(node)
            .filter_map(|a| first.get(&a))
            .flatten()
            .collect();
        let mut again = first[&node].clone();
        again.retain(|p| handed.contains(p));
        // What it has without a class cannot be left out, and its own `style` stays as it is.
        if !again.is_empty() {
            for layer in (page.floor)(node) {
                again.retain(|p| !layer.decls.contains_key(p));
            }
            let inline = (page.inline)(node);
            again.retain(|p| !inline.contains(p));
        }
        if again.is_empty() {
            continue;
        }
        for n in std::iter::once(node).chain(around(node)) {
            known.entry(n).or_insert_with(|| said(page, n));
        }
        let mine = &known[&node];
        // The next element around it that says it has to say the same. `var(--x)` in a value
        // that is handed down has the `--x` of the element that says it: nothing on the way may
        // have one of its own.
        let handed_down = |p: &String| {
            let Some(said) = &mine[p] else {
                return false;
            };
            let all = said.at_rest.iter();
            let all = all.chain(said.gates.iter().flat_map(|(.., v)| v));
            let used: BTreeSet<&str> = all.flatten().flat_map(|v| names(v)).collect();
            for a in around(node) {
                if let Some(theirs) = known[&a].get(p) {
                    return theirs.as_ref() == Some(said);
                }
                if used.iter().any(|n| known[&a].contains_key(*n)) {
                    return false;
                }
            }
            false
        };
        again.retain(handed_down);
        loop {
            let other = |value: &Option<String>| {
                let value = value.as_deref().unwrap_or_default();
                let mut used = names(value).into_iter();
                used.any(|n| mine.contains_key(n) && !again.contains(n))
            };
            let differs = |p: &&String| {
                mine[*p].as_ref().is_none_or(|said| {
                    let gated = said.gates.iter().flat_map(|(.., v)| v);
                    said.at_rest.iter().chain(gated).any(other)
                })
            };
            let found: Vec<String> = again.iter().filter(differs).cloned().collect();
            if found.is_empty() {
                break;
            }
            again.retain(|p| !found.contains(p));
        }
        if !again.is_empty() {
            out.insert(node, again);
        }
    }
    out
}

impl Layer {
    /// Without these properties.
    pub fn leave_out(&mut self, props: &BTreeSet<String>) {
        self.decls.retain(|p, _| !props.contains(p));
        self.order.retain(|p| !props.contains(p));
        self.conflicts
            .retain(|(a, b)| !props.contains(a) && !props.contains(b));
        self.empty.retain(|p| !props.contains(p));
    }
}
