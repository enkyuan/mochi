//! Controls that open, select or press: what the original changes in the DOM when one is
//! operated, and the run-time attribute the rebuilt control carries instead.
//!
//! A capture shows every control in one state. The look of the other state is in the
//! stylesheets, behind classes and attributes the original's script sets
//! (`.faq-item[data-open] .faq-content`, `.tab--active`). For every control the project rebuilds
//! ([`Switch`]) this module finds those changes ([`Edit`]) from the captured markup and from the
//! selectors of the stylesheets, so the cascade can be resolved with the control on and off, and
//! names the condition the rebuilt control satisfies ([`Gate`]): `data-open:` on the part itself,
//! `group-data-open/<name>:` on anything inside it.
//!
//! Every edit says what a slot (a class token, an attribute, an inline declaration) holds in both
//! states, so either state can be written over whichever one the capture shows. An edit needs
//! evidence: the captured value of a state attribute, a member of the same control captured in the
//! other state, or a stylesheet rule that starts (or stops) matching inside the control when the
//! token is set. A state the script reaches in another way (inline sizes it measures, children it
//! renders) is not found here; `run` then only removes what would keep the content hidden.

use super::super::capture::Snapshot;
use super::super::cascade::Cascade;
use super::super::container::Query;
use super::super::css::{self, Component, Declaration, Tok};
use super::super::eval::{self, Expansion};
use super::super::inventory::{looks_like_utility, semantic_class};
use super::super::selector::{
    AttrOp, Combinator, Complex, Compound, Dom, SelectorList, Simple, Tri, complex_match,
};
use super::super::value::{self, Color};
use super::par;
use crate::evidence::operated::Changed;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchKind {
    /// Shows something: accordion items, collapsibles, dialogs, `<details>`.
    Open,
    /// Is chosen or pressed: tabs, toggles, switches.
    Select,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Holds the control and what it shows (an accordion item).
    Root,
    /// What the visitor operates (a trigger, a tab, a toggle).
    Control,
    /// What is shown (a panel, a dialog's popup, the graphic a toggle selects).
    Content,
}

/// A part of the rebuilt control that carries a run-time attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub node: usize,
    pub role: Role,
    /// The attribute the component library (or the browser) puts on the part: `data-open`, `open`.
    pub attr: &'static str,
    /// The attribute is there while the switch is *off* (`data-hidden` on a tab panel).
    pub inverted: bool,
    /// The part is rendered elsewhere in the page (a dialog's popup): no ancestor of the captured
    /// place is its ancestor at run time.
    pub portal: bool,
    /// What to call the part when no class names it.
    pub noun: &'static str,
}

/// One control, or one member of a control (an accordion item, a tab): off or on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switch {
    /// For reports: ``Tabs `install` ``.
    pub label: String,
    pub kind: SwitchKind,
    /// Members of one control share a number.
    pub control: usize,
    /// The word that tells this member from the others; a class that contains it is identity.
    pub key: Option<String>,
    /// The capture shows it on.
    pub on: bool,
    pub holders: Vec<Holder>,
    /// What operating it did (a state of [`Snapshot::recorded`]): it shows the switch the way the
    /// capture does not.
    pub state: Option<usize>,
    /// How anything outside the control can tell that this one is on: an element of the control
    /// and the attribute it carries then (`data-value=tiles`). The attribute of what the visitor
    /// operates when it is `None`.
    pub sign: Option<(usize, String)>,
    /// What the project calls the control: a class of this name on that element tells it from
    /// others that carry the same attribute.
    pub called: Option<String>,
}

impl Switch {
    fn sign(&self) -> Option<(usize, String)> {
        let operated = || {
            let control = self.holders.iter().find(|h| h.role == Role::Control)?;
            (!control.inverted).then(|| (control.node, control.attr.to_string()))
        };
        self.sign.clone().or_else(operated)
    }
}

/// What the project makes of the controls of a page.
#[derive(Debug, Clone, Default)]
pub struct Controls {
    pub switches: Vec<Switch>,
    /// Attributes that the components also write, by element: what opens a menu carries
    /// `data-pressed` as a button does. A look that asks for one must not take it for the other.
    pub carried: Vec<(usize, &'static str)>,
    /// What stands at the end of the page at run time, wherever the capture has it.
    pub portaled: BTreeSet<usize>,
}

impl Controls {
    /// Give every control that has no name yet one that nothing else goes by. `taken`: what means
    /// something on the other pages.
    pub fn name(&mut self, snap: &Snapshot, taken: &BTreeSet<String>) {
        let classes = snap.elements().filter_map(|n| snap.attr(n, "class"));
        let mut taken: HashSet<String> = classes
            .flat_map(|c| c.split_ascii_whitespace().map(str::to_string))
            .chain(taken.iter().cloned())
            .chain(self.switches.iter().filter_map(|s| s.called.clone()))
            .collect();
        let mut names: HashMap<usize, String> = HashMap::new();
        for s in self.switches.iter_mut().filter(|s| s.called.is_none()) {
            let Some(part) = s.holders.first() else {
                continue;
            };
            let name = names.entry(s.control).or_insert_with(|| {
                let base = match own_name(snap, part.node) {
                    Some(name) => format!("{name}-{}", part.noun),
                    None => part.noun.to_string(),
                };
                let numbered = (2..).map(|n| format!("{base}-{n}"));
                let mut names = std::iter::once(base.clone()).chain(numbered);
                let free = names.find(|name| taken.insert(name.clone()));
                free.unwrap_or(base)
            });
            s.called = Some(name.clone());
        }
    }
}

impl From<Vec<Switch>> for Controls {
    fn from(switches: Vec<Switch>) -> Controls {
        Controls {
            switches,
            ..Default::default()
        }
    }
}

/// The run-time condition of a look: an attribute on the element itself, on the part it sits in,
/// or on something inside one of these.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Gate {
    /// Name of the marker class on the part (`group/<name>`); `None` = the element is the part.
    pub group: Option<String>,
    /// Something inside the element, or the part, carries the attribute.
    pub has: bool,
    /// `data-open`, `open` or, for one value of it, `data-value=tiles`.
    pub attr: String,
    /// The class of the only element inside that counts, when others carry the attribute too.
    pub of: Option<String>,
    /// Only while the member that the element belongs to is off itself: the other questions of a
    /// list go grey when one is opened, the open one does not.
    pub unless: Option<Own>,
}

/// The part of an element's own member, as in [`Gate::group`], and the attribute it carries while
/// the member is on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Own {
    pub group: Option<String>,
    pub attr: String,
}

impl Own {
    fn variant(&self) -> String {
        let attr = asked(&self.attr);
        match &self.group {
            None => format!("not-{attr}"),
            Some(name) => format!("group-not-{attr}/{name}"),
        }
    }

    /// `not-data-open`, `group-not-data-open/faq-item`: a variant of its own beside the gate's.
    pub fn parse(variant: &str) -> Option<Own> {
        let within = variant.strip_prefix("group-");
        let gate = match within {
            Some(rest) => format!("group-{}", rest.strip_prefix("not-")?),
            None => variant.strip_prefix("not-")?.to_string(),
        };
        let gate = Gate::parse(&gate).filter(|g| !g.has)?;
        Some(Own {
            group: gate.group,
            attr: gate.attr,
        })
    }

    /// The selector of `own` while this does not hold.
    pub fn selector(&self, own: &str) -> String {
        let off = format!(":not({})", selected(&self.attr));
        match &self.group {
            None => format!("{own}{off}"),
            Some(name) => format!(":where(.group\\/{name}){off} {own}"),
        }
    }
}

/// An attribute, or one value of it, as a variant asks for it: `data-open`, `data-[value=tiles]`,
/// `aria-expanded` where that is true.
fn asked(attr: &str) -> String {
    match attr.split_once('=') {
        Some((name, "true")) if name.starts_with("aria-") => name.to_string(),
        Some((name, value)) => format!("data-[{}={value}]", name.trim_start_matches("data-")),
        None => attr.to_string(),
    }
}

/// The same as a selector.
fn selected(attr: &str) -> String {
    match attr.split_once('=') {
        Some((name, value)) => format!("[{name}=\"{value}\"]"),
        None => format!("[{attr}]"),
    }
}

impl Gate {
    /// The Tailwind variant: `data-open`, `group-data-open/faq-item`, `open`, `group-open/details`,
    /// `has-data-popup-open`, `group-has-data-[value=tiles]/articles`,
    /// `group-has-[:where(.search-dialog)[data-popup-open]]/page`; or two:
    /// `group-has-data-open/faq-list:group-not-data-open/faq-item`.
    pub fn variant(&self) -> String {
        let has = if self.has { "has-" } else { "" };
        let attr = match (&self.of, self.attr.split_once('=')) {
            (Some(of), Some((name, value))) => format!("[:where(.{of})[{name}='{value}']]"),
            (Some(of), None) => format!("[:where(.{of})[{}]]", self.attr),
            (None, _) => asked(&self.attr),
        };
        let gate = match &self.group {
            None => format!("{has}{attr}"),
            Some(name) => format!("group-{has}{attr}/{name}"),
        };
        match &self.unless {
            None => gate,
            Some(own) => format!("{gate}:{}", own.variant()),
        }
    }

    /// How many conditions it adds to the specificity of a rule.
    pub fn conditions(&self) -> u32 {
        1 + u32::from(self.unless.is_some())
    }

    /// Of one variant; what stands in [`Gate::unless`] is a second one.
    pub fn parse(variant: &str) -> Option<Gate> {
        let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c == '-');
        let (rest, group) = match variant.strip_prefix("group-") {
            Some(rest) => {
                let (rest, name) = rest.rsplit_once('/').filter(|(_, name)| !name.is_empty())?;
                (rest, Some(name.to_string()))
            }
            None => (variant, None),
        };
        let (attr, has) = match rest.strip_prefix("has-") {
            Some(attr) => (attr, true),
            None => (rest, false),
        };
        let one_value = |attr: &str| {
            let (name, value) =
                (attr.strip_prefix("data-[")?.strip_suffix(']')?).split_once('=')?;
            let known = word(name) && gate_value(value);
            known.then(|| format!("data-{name}={value}"))
        };
        let of_one = |attr: &str| {
            let inside = attr.strip_prefix("[:where(.")?.strip_suffix("]]")?;
            let (of, attr) = inside.split_once(")[").filter(|(of, _)| gate_value(of))?;
            let attr = match attr.split_once('=') {
                Some((name, value)) => {
                    let value = value.strip_prefix('\'')?.strip_suffix('\'')?;
                    (word(name) && gate_value(value)).then(|| format!("{name}={value}"))?
                }
                None => Some(attr.to_string()).filter(|a| word(a))?,
            };
            Some((of.to_string(), attr))
        };
        if let Some((of, attr)) = of_one(attr).filter(|_| has) {
            let of = Some(of);
            return Some(Gate {
                group,
                has,
                attr,
                of,
                unless: None,
            });
        }
        let attr = match attr {
            "open" => attr.to_string(),
            _ if attr.strip_prefix("data-").is_some_and(word) => attr.to_string(),
            _ if attr.strip_prefix("aria-").is_some_and(word) => format!("{attr}=true"),
            _ => one_value(attr)?,
        };
        Some(Gate {
            group,
            has,
            attr,
            of: None,
            unless: None,
        })
    }

    /// The condition as a selector for the element, or the part, that has to meet it.
    pub fn condition(&self) -> String {
        let attr = selected(&self.attr);
        match (self.has, &self.of) {
            (true, Some(of)) => format!(":has(:where(.{of}){attr})"),
            (true, None) => format!(":has({attr})"),
            (false, _) => attr,
        }
    }

    /// The selector of `own` under this condition, with the specificity of one more attribute, or
    /// two ([`Gate::conditions`]).
    pub fn selector(&self, own: &str) -> String {
        let own = match &self.unless {
            None => own.to_string(),
            Some(member) => member.selector(own),
        };
        match &self.group {
            None => format!("{own}{}", self.condition()),
            Some(name) => format!(":where(.group\\/{name}){} {own}", self.condition()),
        }
    }
}

/// Can a gate ask for this value of an attribute? It becomes a part of class names.
pub fn gate_value(value: &str) -> bool {
    !value.is_empty() && (value.chars()).all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Where an edit writes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    Class(String),
    Attr(String),
    Style(String),
}

/// What a slot holds while the switch is on and while it is off (`None` = absent; a class token
/// that is there holds the empty string).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub node: usize,
    pub slot: Slot,
    pub on: Option<String>,
    pub off: Option<String>,
}

/// Attribute values that replace the captured ones, by node (`None` = the attribute is absent).
type Values = HashMap<usize, BTreeMap<String, Option<String>>>;

/// What one state of a page changes in its markup. A list of many items is resolved in as many
/// states, and in each of them all but one or two items are closed: what those hold is kept once.
#[derive(Debug, Default)]
pub struct Overrides {
    /// With every member off.
    off: Arc<Values>,
    /// The nodes of the members that are on.
    on: Values,
    /// The elements that then stand in a node something was added to or taken from, and whether
    /// it is empty.
    children: HashMap<usize, (Vec<usize>, bool)>,
}

impl Overrides {
    fn get(&self, node: usize) -> Option<&BTreeMap<String, Option<String>>> {
        self.on.get(&node).or_else(|| self.off.get(&node))
    }
}

/// A DOM with some attributes replaced.
pub struct EditedDom<'a, D: Dom + ?Sized> {
    pub inner: &'a D,
    pub overrides: &'a Overrides,
}

impl<D: Dom + ?Sized> Dom for EditedDom<'_, D> {
    fn tag(&self, node: usize) -> &str {
        self.inner.tag(node)
    }
    fn attr(&self, node: usize, name: &str) -> Option<&str> {
        match self.overrides.get(node).and_then(|m| m.get(name)) {
            Some(value) => value.as_deref(),
            None => self.inner.attr(node, name),
        }
    }
    fn parent(&self, node: usize) -> Option<usize> {
        self.inner.parent(node)
    }
    fn element_children(&self, node: usize) -> &[usize] {
        match self.overrides.children.get(&node) {
            Some((children, _)) => children,
            None => self.inner.element_children(node),
        }
    }
    fn is_empty(&self, node: usize) -> bool {
        match self.overrides.children.get(&node) {
            Some((_, empty)) => *empty,
            None => self.inner.is_empty(node),
        }
    }
    fn state(&self, node: usize, name: &str) -> Tri {
        let Some(own) = self.overrides.get(node) else {
            return self.inner.state(node, name);
        };
        // `:popover-open` and `:checked`, which no attribute stands for.
        if let Some(holds) = own.get(&format!(":{name}")) {
            return holds.is_some().into();
        }
        let attribute = match name {
            "open" => "open",
            "disabled" | "enabled" => "disabled",
            "required" | "optional" => "required",
            _ => return self.inner.state(node, name),
        };
        let Some(there) = own.get(attribute).map(Option::is_some) else {
            return self.inner.state(node, name);
        };
        let of_it = match attribute {
            "open" => matches!(self.tag(node), "details" | "dialog"),
            _ => matches!(self.tag(node), "input" | "select" | "textarea" | "button"),
        };
        (of_it && there == (attribute == name)).into()
    }
    fn container(&self, node: usize, of_pseudo: bool, query: &Query) -> Tri {
        self.inner.container(node, of_pseudo, query)
    }
}

/// A gate of one element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeGate {
    pub gate: Gate,
    pub switch: usize,
    /// The look behind the gate is the *off* one.
    pub inverted: bool,
}

/// One look of an element: which of the switches it belongs to are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// No gate holds: what the unconditional classes give.
    Resting,
    /// Only this one of the element's gates holds.
    Gated(usize),
}

impl Look {
    /// Position in [`SwitchPlan::looks`].
    pub fn index(self) -> usize {
        match self {
            Look::Resting => 0,
            Look::Gated(at) => at + 1,
        }
    }
}

/// Every switch of a page with its edits, and what they mean for each element.
#[derive(Debug, Default)]
pub struct SwitchPlan {
    pub switches: Vec<Switch>,
    pub edits: Vec<Vec<Edit>>,
    gates: HashMap<usize, Vec<NodeGate>>,
    /// Elements that exist only in a state, with the switches that have to be on for it. `None`
    /// when no control of the project shows them.
    within: HashMap<usize, Option<Vec<usize>>>,
    /// Marker name of each part (`group/<name>` is written on it when something reads it).
    pub markers: HashMap<usize, String>,
    /// By control: elements around it and what it changes elsewhere, which carry a marker for it.
    around: HashMap<usize, BTreeSet<usize>>,
    /// Classes that tell what a visitor operates from others that carry the same attribute.
    called: HashMap<usize, String>,
    /// Controls that change something elsewhere on the page that is not written, and why.
    pub left_out: Vec<(String, &'static str)>,
    /// Elements whose only purpose is to hold what a switch shows (the panel, wrappers around it,
    /// the only child inside it): node -> index of the switch's gate in [`SwitchPlan::gates`].
    pub shown_by: HashMap<usize, usize>,
}

// ----- words ---------------------------------------------------------------------------------

/// Best evidence first.
const OPEN: &[&str] = &[
    "open", "opened", "expanded", "unfolded", "shown", "show", "visible", "active", "on", "entered",
];
/// So many of [`OPEN`] can only mean that something is open. The others mark the current page of
/// a menu or a pressed button as well.
const ONLY_OPEN: usize = 4;
const SELECTED: &[&str] = &[
    "active", "selected", "current", "pressed", "checked", "on", "shown", "show", "visible",
    "open", "opened",
];
const OFF: &[&str] = &[
    "closed",
    "close",
    "collapsed",
    "inactive",
    "hidden",
    "hide",
    "unselected",
    "unchecked",
    "invisible",
    "off",
];

/// Words for off that say a state on a panel only. Nobody can operate a trigger that is hidden:
/// such a class is about the width of the screen. And `close` says what a button does.
const PANEL_WORDS: &[&str] = &["hidden", "hide", "invisible", "close"];

/// Utilities that hide the element that carries them.
const HIDING_UTILITIES: &[&str] = &[
    "hidden",
    "invisible",
    "collapse",
    "opacity-0",
    "h-0",
    "max-h-0",
    "scale-0",
    "scale-y-0",
    "grid-rows-[0fr]",
    "pointer-events-none",
];

/// Values of a state attribute that come in pairs, on first.
const PAIRS: &[(&str, &str)] = &[
    ("open", "closed"),
    ("active", "inactive"),
    ("selected", "unselected"),
    ("checked", "unchecked"),
    ("expanded", "collapsed"),
    ("visible", "hidden"),
    ("on", "off"),
    ("true", "false"),
];

/// Do these two words name both sides of one thing (`open` and `close`)?
fn opposites(a: &str, b: &str) -> bool {
    PAIRS
        .iter()
        .chain(&[("open", "close"), ("show", "hide")])
        .any(|&pair| pair == (a, b) || pair == (b, a))
}

fn pair_of(value: &str) -> Option<(&'static str, &'static str)> {
    PAIRS
        .iter()
        .find(|(on, off)| value == *on || value == *off)
        .copied()
}

/// The words of a token: `is-open`, `isOpen`, `faq__item--open`.
fn words(token: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut lower = false;
    for (i, c) in token.char_indices() {
        if !c.is_ascii_alphanumeric() {
            if let Some(s) = start.take() {
                out.push((s, &token[s..i]));
            }
        } else if let Some(s) = start.filter(|_| c.is_ascii_uppercase() && lower) {
            out.push((s, &token[s..i]));
            start = Some(i);
        } else if start.is_none() {
            start = Some(i);
        }
        lower = c.is_ascii_lowercase();
    }
    if let Some(s) = start {
        out.push((s, &token[s..]));
    }
    out
}

fn rank_of(word: &str, list: &[&str]) -> Option<usize> {
    list.iter().position(|w| word.eq_ignore_ascii_case(w))
}

/// `Accordion_itemOpen__x3F2a` -> (`Accordion`, `itemOpen`): a class of a CSS module.
fn css_module(token: &str) -> Option<(&str, &str)> {
    let (head, hash) = token.rsplit_once("__")?;
    let (module, local) = head.split_once('_')?;
    (hash.len() >= 4
        && hash
            .chars()
            .any(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        && !module.is_empty()
        && !local.is_empty())
    .then_some((module, local))
}

/// A class token that says a state: what it modifies (`faq-item` in `faq-item--open`, nothing in
/// `is-open`) and how good the word is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StateClass {
    module: Option<String>,
    stem: Option<String>,
    rank: usize,
}

fn state_class(token: &str, list: &[&str]) -> Option<StateClass> {
    // A utility with a variant or an arbitrary value says how, not whether.
    if token.contains([':', '[', ']', '/', '(', ')', '.', '%', '!', '@', '#', '&']) {
        return None;
    }
    let (module, local) = match css_module(token) {
        Some((m, l)) => (Some(m.to_string()), l),
        None => (None, token),
    };
    let (at, last) = *words(local).last()?;
    let rank = rank_of(last, list)?;
    // The button that opens the menu is an element of the block, which `__` says.
    if local[..at].ends_with("__") && matches!(last, "open" | "show" | "close" | "hide") {
        return None;
    }
    let head = local[..at].trim_end_matches(['-', '_']);
    let generic = matches!(
        head.to_ascii_lowercase().as_str(),
        "" | "is" | "has" | "js" | "w" | "u" | "state" | "s"
    );
    Some(StateClass {
        module,
        stem: (!generic).then(|| head.to_string()),
        rank,
    })
}

/// Does the class say a state (`is-open`, `tab--active`, `hidden`), not what the element is?
pub fn says_state(token: &str) -> bool {
    HIDING_UTILITIES.contains(&token)
        || [OPEN, SELECTED, OFF]
            .iter()
            .any(|list| state_class(token, list).is_some())
}

/// Attributes whose value names a state.
fn names_state(attr: &str) -> bool {
    matches!(
        attr,
        "data-state" | "data-status" | "data-headlessui-state" | "data-visibility"
    )
}

/// A `data-*` condition that says a state, and the value that satisfies it.
fn state_attr(name: &str, op: AttrOp, value: &str, list: &[&str]) -> Option<(usize, String)> {
    if names_state(name) {
        return matches!(op, AttrOp::Equals | AttrOp::Includes)
            .then(|| rank_of(value, list).map(|r| (r, value.to_string())))
            .flatten();
    }
    let data = name.strip_prefix("data-")?;
    let (_, last) = *words(data).last()?;
    let rank = rank_of(last, list)?;
    match op {
        AttrOp::Exists => Some((rank, String::new())),
        AttrOp::Equals if value.is_empty() || value == "true" => Some((rank, value.to_string())),
        _ => None,
    }
}

// ----- evidence in the stylesheets -----------------------------------------------------------

/// A token a selector asks for beside something that names the element.
#[derive(Debug, Clone)]
struct Token {
    slot: Slot,
    value: String,
    class: Option<StateClass>,
}

/// One compound of a rule's selector that asks for a state.
struct StateCompound {
    rule: usize,
    /// The compound without the state.
    bare: Compound,
    /// The selector up to this compound, without the state.
    names: Complex,
    /// Answer of [`Finder::about_opening`], which several members ask for.
    opening: std::cell::OnceCell<bool>,
    tokens: Vec<Token>,
    rank: usize,
    /// Other compounds of the selector name something.
    placed: bool,
}

fn pointer_state(name: &str) -> bool {
    matches!(
        name,
        "hover" | "active" | "focus" | "focus-visible" | "focus-within"
    )
}

fn token_of(simple: &Simple, list: &[&str]) -> Option<(usize, Token)> {
    match simple {
        Simple::Class(name) => state_class(name, list).map(|class| {
            (
                class.rank,
                Token {
                    slot: Slot::Class(name.clone()),
                    value: String::new(),
                    class: Some(class),
                },
            )
        }),
        Simple::Attr {
            name, op, value, ..
        } => state_attr(name, *op, value, list).map(|(rank, value)| {
            (
                rank,
                Token {
                    slot: Slot::Attr(name.clone()),
                    value,
                    class: None,
                },
            )
        }),
        _ => None,
    }
}

fn state_compounds(cascade: &Cascade, list: &[&str]) -> Vec<StateCompound> {
    fn visit(
        compound: &Compound,
        // The selector before the compound.
        before: &Complex,
        rule: usize,
        placed: bool,
        list: &[&str],
        out: &mut Vec<StateCompound>,
    ) {
        let mut bare = Compound::default();
        let mut tokens: Vec<(usize, Token)> = Vec::new();
        let mut absent: Vec<(usize, Token)> = Vec::new();
        for simple in &compound.simples {
            if let Some(token) = token_of(simple, list) {
                tokens.push(token);
                continue;
            }
            match simple {
                Simple::Pseudo(name) if pointer_state(name) => continue,
                Simple::PseudoElement { .. } => continue,
                Simple::Not(l) => {
                    let found: Vec<(usize, Token)> =
                        l.0.iter()
                            .filter(|c| c.compounds.len() == 1)
                            .flat_map(|c| c.compounds[0].simples.iter())
                            .filter_map(|s| token_of(s, list))
                            .collect();
                    if !found.is_empty() {
                        absent.extend(found);
                        continue;
                    }
                }
                Simple::Is(l) | Simple::Where(l) => {
                    for complex in &l.0 {
                        let placed = placed || complex.compounds.len() > 1;
                        for inner in &complex.compounds {
                            visit(inner, &Complex::default(), rule, placed, list, out);
                        }
                    }
                }
                _ => {}
            }
            bare.simples.push(simple.clone());
        }
        let mut names = before.clone();
        names.compounds.push(bare.clone());
        // `:not(.is-open)` is evidence too: a rule that stops matching.
        let absent = absent.into_iter().map(|t| vec![t]);
        for tokens in std::iter::once(tokens).chain(absent) {
            if let Some(rank) = tokens.iter().map(|(r, _)| *r).min() {
                out.push(StateCompound {
                    rule,
                    bare: bare.clone(),
                    names: names.clone(),
                    opening: Default::default(),
                    tokens: tokens.into_iter().map(|(_, t)| t).collect(),
                    rank,
                    placed,
                });
            }
        }
    }
    let mut out = Vec::new();
    for (i, rule) in cascade.rules.iter().enumerate() {
        let compounds = &rule.complex.compounds;
        for (k, compound) in compounds.iter().enumerate() {
            let placed = compounds
                .iter()
                .enumerate()
                .any(|(j, c)| j != k && !c.simples.is_empty());
            let before = Complex {
                leading: rule.complex.leading,
                compounds: compounds[..k].to_vec(),
                combinators: rule.complex.combinators[..k].to_vec(),
            };
            visit(compound, &before, i, placed, list, &mut out);
        }
    }
    out
}

/// The selector without pointer states and pseudo-elements: `.item.is-open:hover::after` is
/// evidence for `is-open` whatever the pointer does.
fn relaxed(complex: &Complex) -> Complex {
    fn list(l: &SelectorList) -> SelectorList {
        SelectorList(l.0.iter().map(relaxed).collect())
    }
    Complex {
        leading: complex.leading,
        compounds: complex
            .compounds
            .iter()
            .map(|c| Compound {
                simples: c
                    .simples
                    .iter()
                    .filter(|s| match s {
                        Simple::Pseudo(name) => !pointer_state(name),
                        Simple::PseudoElement { .. } => false,
                        _ => true,
                    })
                    .map(|s| match s {
                        Simple::Is(l) => Simple::Is(list(l)),
                        Simple::Where(l) => Simple::Where(list(l)),
                        other => other.clone(),
                    })
                    .collect(),
            })
            .collect(),
        combinators: complex.combinators.clone(),
    }
}

/// Every class a compound names, also inside `:is()` and `:not()`.
fn classes_in(compound: &Compound) -> Vec<&str> {
    let simples = compound.simples.iter();
    simples
        .flat_map(|simple| match simple {
            Simple::Class(name) => vec![name.as_str()],
            Simple::Is(l) | Simple::Where(l) | Simple::Not(l) => {
                let inner = l.0.iter().flat_map(|c| &c.compounds);
                inner.flat_map(classes_in).collect()
            }
            _ => Vec::new(),
        })
        .collect()
}

/// The sides of a box in the names of properties.
const SIDES: &[&str] = &["top", "right", "bottom", "left"];

/// A declaration as longhands with their values. A shorthand that is not taken apart gives its
/// whole value to each.
fn longhands(d: &Declaration) -> Vec<(String, String)> {
    let whole = || css::to_css(&css::trim(&d.value));
    match eval::expand(&d.name, &d.value) {
        Expansion::Longhands(list) => (list.into_iter())
            .map(|(name, value)| (name, css::to_css(&css::trim(&value))))
            .collect(),
        Expansion::Opaque(list) => (list.into_iter())
            .map(|name| (name.to_string(), whole()))
            .collect(),
        Expansion::Not => vec![(d.name.clone(), whole())],
    }
}

/// The hue in degrees of a color that has one: not of white, gray or a faint tint. Hues of
/// `oklch()` and of sRGB (`true`) are not on the same scale.
fn hue(value: &str) -> Option<(bool, f64)> {
    let parsed = css::trim(&css::parse_components(value));
    let [color] = parsed.as_slice() else {
        return None;
    };
    if let Component::Func(name, inner) = color
        && name == "oklch"
    {
        let numbers = inner.iter().filter_map(|c| match c {
            Component::Tok(Tok::Number { value, .. }) => Some(f64::from(*value)),
            _ => None,
        });
        return match numbers.collect::<Vec<_>>().as_slice() {
            [_, chroma, hue, ..] if *chroma >= 0.07 => Some((false, *hue)),
            _ => None,
        };
    }
    let [r, g, b] = match (color.ident(), value::parse_color(color)) {
        (_, Some(Color::Srgb([r, g, b, alpha]))) if alpha > 0 => [r, g, b],
        (Some(name), _) => cssparser::color::parse_named_color(name).ok()?.into(),
        _ => return None,
    };
    let [r, g, b] = [r, g, b].map(f64::from);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let sector = match max - min {
        c if c < 64.0 => return None,
        c if max == r => (g - b) / c,
        c if max == g => (b - r) / c + 2.0,
        c => (r - g) / c + 4.0,
    };
    Some((true, sector * 60.0))
}

/// Two colors that share no hue, or two pictures. A state changes the shade of a color, or
/// brings one in place of gray; two of a kind belong to the things that have them.
fn two_of_a_kind(a: &str, b: &str) -> bool {
    if let (Some((x, p)), Some((y, q))) = (hue(a), hue(b)) {
        let apart = (p - q).rem_euclid(360.0);
        return x == y && apart.min(360.0 - apart) > 30.0;
    }
    let picture = |v: &str| v.contains("url(") || v.contains("gradient(");
    a != b && picture(a) && picture(b)
}

/// Does an inline declaration with these two values belong to the member that has it? Its color
/// or picture, its number, its place, its measured width.
fn of_a_member(prop: &str, a: &str, b: &str) -> bool {
    let nothing =
        |v: &str| v.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%') == "0";
    match prop {
        "order" | "left" | "right" | "top" | "bottom" | "inset" => true,
        "transition-delay" | "animation-delay" => true,
        "width" | "min-width" | "max-width" | "flex-basis" => !nothing(a) && !nothing(b),
        _ => prop.starts_with("--") || two_of_a_kind(a, b),
    }
}

fn single(compound: &Compound) -> Complex {
    Complex {
        leading: None,
        compounds: vec![compound.clone()],
        combinators: Vec::new(),
    }
}

// ----- the page's switches -------------------------------------------------------------------

/// Every `<details>` of the page: the browser sets `open` on it without any script.
pub fn native_details(snap: &Snapshot, first_control: usize) -> Vec<Switch> {
    snap.elements()
        .filter(|&n| snap.tag(n) == "details")
        .enumerate()
        .map(|(i, node)| Switch {
            label: "details".into(),
            kind: SwitchKind::Open,
            control: first_control + i,
            key: None,
            on: snap.attr(node, "open").is_some(),
            holders: vec![Holder {
                node,
                role: Role::Root,
                attr: "open",
                inverted: false,
                portal: false,
                noun: "details",
            }],
            state: None,
            sign: None,
            called: None,
        })
        .collect()
}

/// Where an element of a switch stands: what a word on it can mean depends on that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The panel, or a wrapper around it that does not hold the trigger.
    Panel,
    /// The item, the trigger, or a wrapper between the two.
    Part,
    /// Inside the trigger.
    Label,
    /// The only element inside the panel, and the only one inside that. It is shown with the
    /// panel, but its words are the content's own.
    Inner,
}

/// What a difference between members captured on and off counts for, by where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// The part itself, its only child, or inside the trigger: everything.
    Near,
    /// Elsewhere in the item: what says a state.
    Far,
    /// The only element inside a panel: what hides or shows it. The rest of a panel is its
    /// content, and two panels differ there whatever their state.
    Inner,
}

/// The members of a control as they are compared, part by part.
struct Row<'a> {
    role: Role,
    keys: Vec<&'a str>,
    /// They stand side by side, or below each other. `None` for panels, which have no order.
    beside: Option<bool>,
}

/// A part of a switch an element sits in (or is).
#[derive(Debug, Clone, Copy)]
struct Seat {
    switch: usize,
    holder: usize,
    /// The element is the part.
    own: bool,
    /// Depth of the outermost part of the switch that contains the element.
    depth: usize,
}

struct Finder<'a> {
    snap: &'a Snapshot,
    cascade: &'a Cascade,
    switches: &'a [Switch],
    seats: HashMap<usize, Vec<Seat>>,
    /// Elements below the parts of each switch, parts included.
    regions: Vec<Vec<usize>>,
    /// The rules that name a class, and which compound of the selector does.
    named: HashMap<&'a str, Vec<(usize, usize)>>,
}

fn depth(snap: &Snapshot, node: usize) -> usize {
    std::iter::successors(snap.parent(node), |&p| snap.parent(p)).count()
}

/// The declarations of an element's `style` attribute.
fn inline(snap: &Snapshot, node: usize) -> BTreeMap<String, String> {
    snap.attr(node, "style")
        .map(css::parse_declarations)
        .unwrap_or_default()
        .into_iter()
        .map(|d| (d.name.clone(), css::to_css(&css::trim(&d.value))))
        .collect()
}

fn ancestors(snap: &Snapshot, node: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(snap.parent(node), |&p| snap.parent(p))
}

impl<'a> Finder<'a> {
    fn new(
        snap: &'a Snapshot,
        cascade: &'a Cascade,
        switches: &'a [Switch],
        portaled: &BTreeSet<usize>,
    ) -> Finder<'a> {
        let holders = switches.iter().flat_map(|s| s.holders.iter());
        let portals: HashSet<usize> = holders
            .filter(|h| h.portal)
            .map(|h| h.node)
            .chain(portaled.iter().copied())
            .collect();
        let mut seats: HashMap<usize, Vec<Seat>> = HashMap::new();
        let mut regions = Vec::new();
        for (switch, s) in switches.iter().enumerate() {
            let part_at: HashMap<usize, usize> = s
                .holders
                .iter()
                .enumerate()
                .map(|(i, h)| (h.node, i))
                .collect();
            let mut region = Vec::new();
            for (outer, h) in s.holders.iter().enumerate() {
                let nested = !h.portal
                    && ancestors(snap, h.node)
                        .take_while(|a| !portals.contains(a))
                        .any(|a| part_at.contains_key(&a));
                if nested || part_at[&h.node] != outer {
                    continue;
                }
                let depth = depth(snap, h.node);
                let mut stack = vec![h.node];
                while let Some(n) = stack.pop() {
                    if n != h.node && portals.contains(&n) {
                        continue;
                    }
                    let own = part_at.get(&n).copied();
                    seats.entry(n).or_default().push(Seat {
                        switch,
                        holder: own.unwrap_or(outer),
                        own: own.is_some(),
                        depth,
                    });
                    region.push(n);
                    stack.extend(snap.element_children(n));
                }
            }
            regions.push(region);
        }
        for list in seats.values_mut() {
            list.sort_by_key(|s| (s.depth, s.own, s.switch));
        }
        let mut named: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        for (i, rule) in cascade.rules.iter().enumerate() {
            for (k, compound) in rule.complex.compounds.iter().enumerate() {
                for class in classes_in(compound) {
                    named.entry(class).or_default().push((i, k));
                }
            }
        }
        Finder {
            snap,
            cascade,
            switches,
            seats,
            regions,
            named,
        }
    }

    /// The innermost switch an element belongs to: a state word found on it is that one's.
    fn owner(&self, node: usize) -> Option<usize> {
        self.seats.get(&node)?.last().map(|s| s.switch)
    }

    fn parts(&self, switch: usize, role: Role) -> impl Iterator<Item = usize> + '_ {
        self.switches[switch]
            .holders
            .iter()
            .filter(move |h| h.role == role)
            .map(|h| h.node)
    }

    /// Wrappers between the root of a switch and one of its parts.
    fn wrappers(&self, switch: usize, part: usize) -> Vec<usize> {
        let Some(root) = self.parts(switch, Role::Root).next() else {
            return Vec::new();
        };
        let up: Vec<usize> = ancestors(self.snap, part)
            .take_while(|a| *a != root)
            .collect();
        // The part is not inside the root: nothing lies between them.
        if up.last().and_then(|l| self.snap.parent(*l)) != Some(root) {
            return Vec::new();
        }
        up
    }

    /// The only element below a part, and the only one below that.
    fn only_children(&self, part: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut at = part;
        while let [child] = self.snap.element_children(at)
            && !self.snap.has_own_text(at)
        {
            out.push(*child);
            at = *child;
        }
        out
    }

    /// What exists only to show the content: the parts themselves, wrappers around them that do
    /// not hold the control, and the only child inside them.
    fn showing(&self, switch: usize) -> Vec<(usize, Place)> {
        let controls: Vec<usize> = self.parts(switch, Role::Control).collect();
        let mut out = Vec::new();
        for content in self.parts(switch, Role::Content) {
            out.push((content, Place::Panel));
            let around = self.wrappers(switch, content).into_iter().filter(|w| {
                !controls
                    .iter()
                    .any(|c| c == w || ancestors(self.snap, *c).any(|a| a == *w))
            });
            out.extend(around.map(|w| (w, Place::Panel)));
            let inside = self.only_children(content).into_iter();
            out.extend(inside.map(|n| (n, Place::Inner)));
        }
        out.retain(|(n, _)| self.owner(*n) == Some(switch));
        out.dedup();
        out
    }

    /// Elements a state token may sit on, best place first.
    fn candidates(&self, switch: usize) -> Vec<(usize, Place)> {
        let holders = self.switches[switch].holders.iter();
        let mut out: Vec<(usize, Place)> = holders
            .map(|h| match h.role {
                Role::Content => (h.node, Place::Panel),
                Role::Root | Role::Control => (h.node, Place::Part),
            })
            .collect();
        let mut more = self.showing(switch);
        for control in self.parts(switch, Role::Control) {
            let around = self.wrappers(switch, control).into_iter();
            more.extend(around.map(|n| (n, Place::Part)));
            let mut stack: Vec<usize> = self.snap.element_children(control).to_vec();
            while let Some(n) = stack.pop() {
                more.push((n, Place::Label));
                stack.extend(self.snap.element_children(n));
            }
        }
        more.retain(|(n, _)| self.owner(*n) == Some(switch));
        out.extend(more);
        let mut seen = HashSet::new();
        out.retain(|(n, _)| seen.insert(*n));
        out
    }

    /// Does a class of an element say the state its switch was captured in? The word alone does
    /// not: `visually-hidden` and `overflow-hidden` say what an element is, `icon-close` which
    /// picture it holds. The class has to be nothing but the state (`collapsed`, `is-open`), a
    /// variant of another class of the element (`tab tab--inactive`), or, on a panel, what puts
    /// it out of sight or into view.
    fn tells(&self, switch: usize, at: (usize, Place), token: &str) -> bool {
        let s = &self.switches[switch];
        let (node, place) = at;
        if place == Place::Inner {
            return false;
        }
        let (list, other) = match s.on {
            true => (word_list(s.kind), OFF),
            false => (OFF, word_list(s.kind)),
        };
        if place == Place::Panel && !s.on && HIDING_UTILITIES.contains(&token) {
            return true;
        }
        let Some(class) = state_class(token, list) else {
            return false;
        };
        let word = list[class.rank];
        if place != Place::Panel && PANEL_WORDS.contains(&word) {
            return false;
        }
        let mut classes = self.tokens(node).into_iter().filter(|c| *c != token);
        let own = match (&class.module, &class.stem) {
            (_, None) => true,
            (None, Some(stem)) => classes.any(|c| {
                c == stem
                    || !looks_like_utility(token)
                        && c.strip_prefix(stem.as_str())
                            .is_some_and(|rest| rest.starts_with(['-', '_']))
            }),
            (Some(module), Some(stem)) => classes
                .filter_map(css_module)
                .any(|(m, local)| m == module && local == stem),
        };
        if !own {
            return place == Place::Panel && self.shows_or_hides(token, s.on);
        }
        // `icon-open` beside `icon-closed`: two pictures, each with a name of its own.
        place != Place::Label
            || !self.candidates(switch).iter().any(|&(n, p)| {
                p == Place::Label
                    && n != node
                    && self.tokens(n).into_iter().any(|t| {
                        state_class(t, other).is_some_and(|o| {
                            (&o.module, &o.stem) == (&class.module, &class.stem)
                                && opposites(word, other[o.rank])
                        })
                    })
            })
    }

    /// What the rules of a class declare for the element that carries it.
    fn declared(&self, token: &str) -> impl Iterator<Item = &'a Declaration> {
        let named = |c: &Compound| {
            let mut simples = c.simples.iter();
            simples.any(|s| matches!(s, Simple::Class(c) if c == token))
                && c.pseudo_element().is_none()
        };
        let rules = self.named.get(token).into_iter().flatten();
        rules
            .map(|&(rule, _)| &self.cascade.rules[rule])
            .filter(|r| r.complex.compounds.last().is_some_and(named))
            .flat_map(|r| r.decls.iter())
            .collect::<Vec<_>>()
            .into_iter()
    }

    /// Do the rules of a class put its element into view, or out of sight?
    fn shows_or_hides(&self, token: &str, shows: bool) -> bool {
        self.declared(token).any(|d| {
            let value = css::to_css(&css::trim(&d.value));
            match shows {
                true => shown_value(&d.name).is_some() && !hides(&d.name, &value),
                false => hides(&d.name, &value) || clips(&d.name, &value),
            }
        })
    }

    /// What the rules of a class are about: properties without their sides, and where they are
    /// set (on the element, on its `::before`, on something inside).
    fn sets(&self, token: &str) -> BTreeSet<(String, String)> {
        let mut out = BTreeSet::new();
        for &(rule, at) in self.named.get(token).into_iter().flatten() {
            let rule = &self.cascade.rules[rule];
            let compounds = &rule.complex.compounds;
            let place = match compounds[at + 1..].last() {
                Some(inside) => inside.clone(),
                None => Compound {
                    simples: (compounds[at].simples.iter())
                        .filter(|s| matches!(s, Simple::Pseudo(_) | Simple::PseudoElement { .. }))
                        .cloned()
                        .collect(),
                },
            };
            let place = single(&place).to_css();
            for (name, _) in rule.decls.iter().flat_map(longhands) {
                let kind: Vec<&str> = name.split('-').filter(|w| !SIDES.contains(w)).collect();
                out.insert((place.clone(), kind.join("-")));
            }
        }
        out
    }

    /// Are these members alike in what a class is about: in what its rules set, and in the classes
    /// that are named like it? Where each has something of its own (`icon-cog`, `icon-user`), the
    /// class (`icon-rocket`) is another member's own.
    fn alike(&self, token: &str, members: &[usize]) -> bool {
        let looks: BTreeSet<&str> = (members.iter())
            .map(|n| self.snap.attr(*n, "class").unwrap_or(""))
            .collect();
        if looks.len() < 2 {
            return true;
        }
        let sets = self.sets(token);
        let family = |t: &str| {
            let (stem, _) = t
                .rsplit_once(['-', '_'])
                .filter(|_| !looks_like_utility(t))?;
            Some(stem.to_string())
        };
        let own = family(token);
        let about: BTreeSet<Vec<&str>> = (looks.iter())
            .map(|classes| {
                classes
                    .split_ascii_whitespace()
                    .filter(|t| {
                        own.is_some() && family(t) == own || !self.sets(t).is_disjoint(&sets)
                    })
                    .collect()
            })
            .collect();
        about.len() == 1
    }

    /// Does a class only say where in the row a member stands? The first one has no margin before
    /// it, the last one round corners after it, whichever of them is on.
    fn of_place(&self, token: &str, row: &Row<'_>, with: &[usize], without: &[usize]) -> bool {
        let Some(beside) = row.beside else {
            return false;
        };
        // The only one that has the class, or the only one that lacks it, stands at an end.
        let alone = |n: Option<&usize>| n.is_some_and(|n| with == [*n] || without == [*n]);
        let first = alone(with.iter().chain(without).min());
        let last = alone(with.iter().chain(without).max());
        match words(token).last() {
            Some((_, "first")) if first => return true,
            Some((_, "last")) if last => return true,
            _ => {}
        }
        let (start, end) = match beside {
            true => ("left", "right"),
            false => ("top", "bottom"),
        };
        let mut at_start: BTreeMap<String, String> = BTreeMap::new();
        let mut at_end = BTreeMap::new();
        for (name, value) in self.declared(token).flat_map(longhands) {
            if name.starts_with("--") {
                continue;
            }
            let words: Vec<&str> = name.split('-').collect();
            if !words.iter().any(|w| SIDES.contains(w)) {
                return false;
            }
            let rest = |side: &str| words.iter().filter(|w| **w != side).copied().collect();
            if words.contains(&start) {
                at_start.insert(rest(start), value);
            } else if words.contains(&end) {
                at_end.insert(rest(end), value);
            }
        }
        let differs = |a: &BTreeMap<String, String>, b: &BTreeMap<String, String>| {
            a.iter().any(|(k, v)| b.get(k) != Some(v))
        };
        first && differs(&at_start, &at_end) || last && differs(&at_end, &at_start)
    }

    /// Is a class that all of `with` carry and none of the others a matter of their state? What
    /// tells one member from all others, whatever their state, is not.
    fn of_state(&self, token: &str, row: &Row<'_>, with: &[usize], without: &[usize]) -> bool {
        // As whole words: the size `m` is not named by `bg-muted`.
        let spelled = |t: &str| {
            let words: Vec<&str> = words(t).into_iter().map(|(_, w)| w).collect();
            format!("-{}-", words.join("-").to_ascii_lowercase())
        };
        let mut keys = row.keys.iter().map(|k| spelled(k)).filter(|k| k != "--");
        if keys.any(|k| spelled(token).contains(&k)) || self.of_place(token, row, with, without) {
            return false;
        }
        match (with, without) {
            // One against one: a class that says how, not who, and gives them no two colours.
            ([one], [other]) => {
                let value = |n: usize, p: &str| self.snap.computed(n).and_then(|c| c.get(p));
                looks_like_utility(token)
                    && !self.declared(token).flat_map(longhands).any(|(p, _)| {
                        match (value(*one, &p), value(*other, &p)) {
                            (Some(a), Some(b)) => two_of_a_kind(a, b),
                            _ => false,
                        }
                    })
            }
            ([_], others) => self.alike(token, others),
            _ => true,
        }
    }

    /// Do the members of a control stand side by side? Their boxes say so. Without boxes, items
    /// that open are taken to stand below each other.
    fn beside(&self, members: &[usize], kind: SwitchKind) -> bool {
        let boxes: Vec<[f64; 4]> = (members.iter())
            .filter_map(|n| self.snap.element(*n)?.bounds)
            .collect();
        for pair in boxes.windows(2) {
            // Neighbours may share a border.
            let apart = |at: usize| {
                let end = |b: &[f64; 4]| b[at] + b[at + 2] - 2.0;
                end(&pair[0]) <= pair[1][at] || end(&pair[1]) <= pair[0][at]
            };
            match (apart(0), apart(1)) {
                (true, false) => return true,
                (false, true) => return false,
                _ => {}
            }
        }
        kind == SwitchKind::Select
    }

    fn tokens(&self, node: usize) -> Vec<&'a str> {
        self.snap
            .attr(node, "class")
            .unwrap_or("")
            .split_ascii_whitespace()
            .collect()
    }

    /// State attributes the parts carry in the capture, with the value of either state.
    fn attribute_edits(&self, switch: usize, siblings: &[usize], out: &mut Vec<Edit>) {
        let s = &self.switches[switch];
        let text = |v: &str| Some(v.to_string());
        for (node, place) in self.candidates(switch) {
            let Some(element) = self.snap.element(node).filter(|_| place != Place::Inner) else {
                continue;
            };
            // The thumb of a switch says the state too. What is not a part of the control may
            // have a state of its own, so there it has to be the one the capture shows.
            let part = s.holders.iter().any(|h| h.node == node);
            for (name, value) in &element.attributes {
                let states = |name: &str| {
                    let last = name.strip_prefix("data-").and_then(|d| words(d).pop());
                    names_state(name)
                        || last.is_some_and(|(_, w)| {
                            rank_of(w, OPEN).is_some() || rank_of(w, SELECTED).is_some()
                        })
                };
                if let Some((on, off)) = pair_of(value)
                    && states(name)
                    && (part || value == if s.on { on } else { off })
                {
                    out.push(Edit {
                        node,
                        slot: Slot::Attr(name.clone()),
                        on: text(on),
                        off: text(off),
                    });
                }
            }
            // `data-closed` while off, `data-open` while on (Base UI, Headless UI).
            for (on, off) in PAIRS.iter().filter(|(on, _)| *on != "true") {
                let (on, off) = (format!("data-{on}"), format!("data-{off}"));
                let shown = self.snap.attr(node, if s.on { &on } else { &off });
                if shown != Some("") {
                    continue;
                }
                for (name, on, off) in [(on, text(""), None), (off, None, text(""))] {
                    out.push(Edit {
                        node,
                        slot: Slot::Attr(name),
                        on,
                        off,
                    });
                }
            }
        }
        for h in &s.holders {
            let get = |name: &str| self.snap.attr(h.node, name);
            for name in [
                "aria-expanded",
                "aria-selected",
                "aria-pressed",
                "aria-checked",
            ] {
                if get(name).is_some() {
                    out.push(Edit {
                        node: h.node,
                        slot: Slot::Attr(name.into()),
                        on: text("true"),
                        off: text("false"),
                    });
                }
            }
            if h.attr == "open" {
                out.push(Edit {
                    node: h.node,
                    slot: Slot::Attr("open".into()),
                    on: text(""),
                    off: None,
                });
            }
            if h.role != Role::Content {
                continue;
            }
            if get("aria-hidden").is_some() {
                out.push(Edit {
                    node: h.node,
                    slot: Slot::Attr("aria-hidden".into()),
                    on: text("false"),
                    off: text("true"),
                });
            }
            for name in ["inert", "hidden"] {
                // A panel captured open is closed the way a closed one of the same control is.
                let elsewhere = siblings.iter().find_map(|&o| {
                    self.parts(o, Role::Content)
                        .find_map(|n| self.snap.attr(n, name))
                });
                let off = if s.on { elsewhere } else { get(name) };
                if let Some(off) = off {
                    out.push(Edit {
                        node: h.node,
                        slot: Slot::Attr(name.into()),
                        on: None,
                        off: text(off),
                    });
                }
            }
        }
    }

    /// Tokens that say "off" and inline declarations that hide, on the parts of a switch captured
    /// off: both go away when it turns on.
    fn hidden_edits(&self, switch: usize, siblings: &[usize], out: &mut Vec<Edit>) {
        let s = &self.switches[switch];
        if s.on {
            return;
        }
        for at in self.candidates(switch) {
            let (node, place) = at;
            // What the same part of a member captured on has as well does not say "off".
            let part = s.holders.iter().position(|h| h.node == node);
            let kept = |token: &str| {
                siblings
                    .iter()
                    .map(|m| &self.switches[*m])
                    .filter(|m| m.on)
                    .filter_map(|m| m.holders.get(part?))
                    .any(|h| self.tokens(h.node).contains(&token))
            };
            for token in self.tokens(node) {
                if self.tells(switch, at, token) && !kept(token) {
                    out.push(Edit {
                        node,
                        slot: Slot::Class(token.into()),
                        on: None,
                        off: Some(String::new()),
                    });
                }
            }
            if !matches!(place, Place::Panel | Place::Inner) {
                continue;
            }
            for name in ["inert", "hidden"] {
                if let Some(value) = self.snap.attr(node, name) {
                    out.push(Edit {
                        node,
                        slot: Slot::Attr(name.into()),
                        on: None,
                        off: Some(value.to_string()),
                    });
                }
            }
            for (prop, value) in inline(self.snap, node) {
                if hides(&prop, &value) {
                    out.push(Edit {
                        node,
                        slot: Slot::Style(prop),
                        on: None,
                        off: Some(value),
                    });
                }
            }
        }
    }

    /// State tokens on the parts of a switch captured on, when no other member shows what off
    /// looks like: without them.
    fn shown_edits(&self, switch: usize, out: &mut Vec<Edit>) {
        let s = &self.switches[switch];
        if !s.on {
            return;
        }
        let list = word_list(s.kind);
        for at in self.candidates(switch) {
            let (node, place) = at;
            for token in self.tokens(node) {
                if self.tells(switch, at, token) {
                    out.push(Edit {
                        node,
                        slot: Slot::Class(token.into()),
                        on: Some(String::new()),
                        off: None,
                    });
                }
            }
            let Some(element) = self.snap.element(node).filter(|_| place != Place::Inner) else {
                continue;
            };
            for (name, value) in &element.attributes {
                if value.is_empty() && state_attr(name, AttrOp::Exists, "", list).is_some() {
                    out.push(Edit {
                        node,
                        slot: Slot::Attr(name.clone()),
                        on: Some(String::new()),
                        off: None,
                    });
                }
            }
        }
    }

    /// Differences between members captured on and off, at the same place of each part.
    fn member_edits(&self, members: &[usize], out: &mut HashMap<usize, Vec<Edit>>) -> bool {
        let (on, off): (Vec<usize>, Vec<usize>) =
            members.iter().partition(|m| self.switches[**m].on);
        let (Some(first), false) = (on.first(), off.is_empty()) else {
            return false;
        };
        let mut found = false;
        for (i, h) in self.switches[*first].holders.iter().enumerate() {
            let same = |m: &usize| {
                self.switches[*m]
                    .holders
                    .get(i)
                    .filter(|x| x.role == h.role)
                    .map(|x| x.node)
            };
            let (Some(ons), Some(offs)): (Option<Vec<usize>>, Option<Vec<usize>>) = (
                on.iter().map(same).collect(),
                off.iter().map(same).collect(),
            ) else {
                continue;
            };
            let all: Vec<usize> = members.iter().filter_map(same).collect();
            let row = Row {
                role: h.role,
                keys: (members.iter())
                    .filter_map(|m| self.switches[*m].key.as_deref())
                    .collect(),
                beside: (h.role != Role::Content)
                    .then(|| self.beside(&all, self.switches[*first].kind)),
            };
            let mut path = Vec::new();
            let mut differences = Vec::new();
            self.compare(&ons, &offs, &row, Reach::Near, &mut path, &mut differences);
            found |= !differences.is_empty();
            for m in members {
                let Some(part) = same(m) else { continue };
                for (path, slot, on, off) in &differences {
                    let node = path
                        .iter()
                        .try_fold(part, |n, i| self.snap.element_children(n).get(*i).copied());
                    // The same place inside a nested switch belongs to that one.
                    if let Some(node) = node.filter(|n| *n == part || self.owner(*n) == Some(*m)) {
                        out.entry(*m).or_default().push(Edit {
                            node,
                            slot: slot.clone(),
                            on: on.clone(),
                            off: off.clone(),
                        });
                    }
                }
            }
        }
        found
    }

    #[allow(clippy::type_complexity)]
    fn compare(
        &self,
        on: &[usize],
        off: &[usize],
        row: &Row<'_>,
        reach: Reach,
        path: &mut Vec<usize>,
        out: &mut Vec<(Vec<usize>, Slot, Option<String>, Option<String>)>,
    ) {
        let agreed = |nodes: &[usize], get: &dyn Fn(usize) -> Option<String>| {
            let first = get(nodes[0]);
            nodes[1..].iter().all(|n| get(*n) == first).then_some(first)
        };
        // Classes.
        let has = |n: usize, t: &str| self.tokens(n).contains(&t);
        let union: BTreeSet<&str> = on.iter().chain(off).flat_map(|n| self.tokens(*n)).collect();
        for token in union {
            let (in_on, in_off) = (
                on.iter().filter(|n| has(**n, token)).count(),
                off.iter().filter(|n| has(**n, token)).count(),
            );
            let decided = (in_on == on.len() && in_off == 0) || (in_on == 0 && in_off == off.len());
            let stateful = [OPEN, SELECTED, OFF]
                .iter()
                .any(|l| state_class(token, l).is_some());
            let (with, without) = if in_on > 0 { (on, off) } else { (off, on) };
            let counts = || match reach {
                Reach::Near => stateful || self.of_state(token, row, with, without),
                Reach::Far => stateful,
                Reach::Inner => {
                    self.shows_or_hides(token, in_on > 0)
                        || in_off > 0 && HIDING_UTILITIES.contains(&token)
                }
            };
            if decided && counts() {
                let present = |yes: bool| yes.then(String::new);
                out.push((
                    path.clone(),
                    Slot::Class(token.to_string()),
                    present(in_on > 0),
                    present(in_off > 0),
                ));
            }
        }
        // Attributes that say a state.
        let names: BTreeSet<&str> = on
            .iter()
            .chain(off)
            .filter_map(|n| self.snap.element(*n))
            .flat_map(|e| e.attributes.iter().map(|(k, _)| k.as_str()))
            .filter(|k| {
                if reach == Reach::Inner {
                    return matches!(*k, "hidden" | "inert");
                }
                names_state(k)
                    || matches!(*k, "aria-hidden" | "aria-current" | "hidden" | "inert")
                    || k.strip_prefix("data-").is_some_and(|d| {
                        words(d).last().is_some_and(|(_, w)| {
                            [OPEN, SELECTED, OFF]
                                .iter()
                                .any(|l| rank_of(w, l).is_some())
                        })
                    })
            })
            .collect();
        for name in names {
            let get = |n: usize| self.snap.attr(n, name).map(str::to_string);
            if let (Some(a), Some(b)) = (agreed(on, &get), agreed(off, &get))
                && a != b
            {
                out.push((path.clone(), Slot::Attr(name.to_string()), a, b));
            }
        }
        // Inline declarations.
        let props: BTreeSet<String> = on
            .iter()
            .chain(off)
            .flat_map(|n| inline(self.snap, *n).into_keys())
            .filter(|p| match reach {
                Reach::Near => true,
                Reach::Far => matches!(p.as_str(), "display" | "visibility" | "opacity"),
                Reach::Inner => shown_value(p).is_some(),
            })
            .collect();
        for prop in props {
            let get = |n: usize| inline(self.snap, n).get(&prop).cloned();
            if let (Some(a), Some(b)) = (agreed(on, &get), agreed(off, &get))
                && a != b
            {
                // One against one: what a script writes for each of them says nothing.
                let own = |a: &String| b.as_ref().is_some_and(|b| of_a_member(&prop, a, b));
                if on.len() + off.len() == 2 && a.as_ref().is_some_and(own) {
                    continue;
                }
                out.push((path.clone(), Slot::Style(prop.clone()), a, b));
            }
        }
        // The same place one level down, while the members have the same structure.
        let kids = |n: usize| self.snap.element_children(n);
        let width = kids(on[0]).len();
        if on.iter().chain(off).any(|n| kids(*n).len() != width) || path.len() > 12 {
            return;
        }
        let reach = match row.role {
            Role::Control => Reach::Near,
            Role::Root if width == 1 => reach,
            Role::Root => Reach::Far,
            Role::Content if width == 1 => Reach::Inner,
            Role::Content => return,
        };
        for i in 0..width {
            let tag = self.snap.tag(kids(on[0])[i]);
            let below =
                |nodes: &[usize]| -> Vec<usize> { nodes.iter().map(|n| kids(*n)[i]).collect() };
            let (on, off) = (below(on), below(off));
            // The trigger and the panel of an item are compared on their own.
            let own = |n: &usize| self.seats.get(n).is_some_and(|l| l.iter().any(|s| s.own));
            if (on.iter().chain(&off)).any(|n| self.snap.tag(*n) != tag || own(n)) {
                continue;
            }
            path.push(i);
            self.compare(&on, &off, row, reach, path, out);
            path.pop();
        }
    }

    /// Is a rule for `active` or `show` about what opens? It is when nothing else on the page
    /// fits its selector. `.nav-link.active` marks the current page in the menu the trigger
    /// stands in, and a look that `:active` shares belongs to the pressed button.
    fn about_opening(&self, asks: &StateCompound) -> bool {
        let opens = |node: usize| {
            let seats = self.seats.get(&node).into_iter().flatten();
            seats.map(|s| s.switch).any(|s| {
                self.switches[s].kind == SwitchKind::Open
                    && (self.candidates(s).iter())
                        .any(|&(n, place)| n == node && matches!(place, Place::Part | Place::Label))
            })
        };
        let rule = &self.cascade.rules[asks.rule];
        let presses = |c: &Complex| {
            let mut simples = c.compounds.iter().flat_map(|c| &c.simples);
            simples.any(|s| matches!(s, Simple::Pseudo(name) if name == "active"))
        };
        !(self.cascade.rules.iter())
            .any(|r| Rc::ptr_eq(&r.decls, &rule.decls) && presses(&r.complex))
            && (self.snap.elements())
                .filter(|n| complex_match(&asks.names, self.snap, *n) != Tri::No)
                .all(opens)
    }

    /// State tokens the stylesheets ask for on the parts of a switch, for the state the capture
    /// does not show: `.faq-item[data-open]` of a closed item, `.faq-button:not(.collapsed)` of
    /// an open one.
    fn css_edits(&self, switch: usize, asked: &[StateCompound], out: &mut Vec<Edit>) {
        let s = &self.switches[switch];
        let edit = |node: usize, t: &Token| {
            let there = Some(t.value.clone());
            // An attribute may be there with a value that says nothing or "off".
            let captured = match &t.slot {
                Slot::Attr(name) => self.snap.attr(node, name).map(str::to_string),
                _ => None,
            };
            let (on, off) = match s.on {
                true => (captured, there),
                false => (there, captured),
            };
            Edit {
                node,
                slot: t.slot.clone(),
                on,
                off,
            }
        };
        // Everything that fits the elements of the control, whatever it does.
        let mut fitting: Vec<(usize, &StateCompound)> = Vec::new();
        let candidates = self.candidates(switch);
        for &(node, place) in &candidates {
            if place == Place::Inner {
                continue;
            }
            let part = s.holders.iter().any(|h| h.node == node);
            let classes = self.tokens(node);
            for asks in asked {
                if s.on && !says_off(s.kind, OFF[asks.rank], place) {
                    continue;
                }
                let present = |t: &Token| match &t.slot {
                    Slot::Class(c) => classes.contains(&c.as_str()),
                    Slot::Attr(a) => (self.snap.attr(node, a))
                        .is_some_and(|v| v == t.value || v.split(' ').any(|w| w == t.value)),
                    Slot::Style(_) => false,
                };
                if asks.tokens.iter().any(present) {
                    continue;
                }
                let names = !asks.bare.simples.is_empty();
                let modifies = asks.tokens.iter().any(|t| {
                    t.class
                        .as_ref()
                        .is_some_and(|c| match (&c.module, &c.stem) {
                            (None, Some(stem)) => classes.contains(&stem.as_str()),
                            (Some(module), stem) => classes
                                .iter()
                                .filter_map(|k| css_module(k))
                                .any(|(m, local)| {
                                    m == module && stem.as_deref().map_or(part, |s| s == local)
                                }),
                            (None, None) => false,
                        })
                });
                let fits = if names {
                    complex_match(&single(&asks.bare), self.snap, node) != Tri::No
                } else {
                    // Nothing but the state (`.tabs .active`): only a part can be meant.
                    modifies
                        || (part
                            && !s.on
                            && asks.placed
                            && asks.tokens.iter().all(|t| {
                                t.class
                                    .as_ref()
                                    .is_none_or(|c| c.stem.is_none() && c.module.is_none())
                            }))
                };
                if fits {
                    fitting.push((node, asks));
                }
            }
        }
        if fitting.is_empty() {
            return;
        }
        // With all of them set at once, which ones make a rule start (or stop) matching inside
        // the control?
        let mut all: Vec<Edit> = out.clone();
        for (node, asks) in &fitting {
            all.extend(asks.tokens.iter().map(|t| edit(*node, t)));
        }
        let page = |edits: &[Edit]| Overrides {
            on: write(self.snap, &[(edits, !s.on)], Some),
            ..Default::default()
        };
        let with = page(&all);
        let panel: Vec<usize> = (candidates.iter())
            .filter(|(_, place)| matches!(place, Place::Panel | Place::Inner))
            .map(|(n, _)| *n)
            .collect();
        let mut counted: HashMap<usize, Vec<(usize, &StateCompound)>> = HashMap::new();
        for (node, asks) in &fitting {
            let without_it: Vec<Edit> = all
                .iter()
                .filter(|e| e.node != *node || !asks.tokens.iter().any(|t| t.slot == e.slot))
                .cloned()
                .collect();
            let without = page(&without_it);
            let rule = relaxed(&self.cascade.rules[asks.rule].complex);
            let matches = |overrides: &Overrides, n: usize| {
                complex_match(
                    &rule,
                    &EditedDom {
                        inner: self.snap,
                        overrides,
                    },
                    n,
                ) == Tri::Yes
            };
            let mut changed = (self.regions[switch].iter().copied())
                .filter(|&n| matches(&with, n) != matches(&without, n))
                .peekable();
            // On the panel itself any word for shown will do. Elsewhere `active` has to be about
            // opening, or to bring the panel into view.
            let clear = s.on
                || s.kind == SwitchKind::Select
                || asks.rank < ONLY_OPEN
                || candidates.contains(&(*node, Place::Panel));
            let shows = (self.cascade.rules[asks.rule].decls.iter())
                .any(|d| shown_value(&d.name).is_some() && !hides(&d.name, &css::to_css(&d.value)));
            let counts = changed.peek().is_some()
                && (clear
                    || shows && changed.any(|n| panel.contains(&n))
                    || *asks.opening.get_or_init(|| self.about_opening(asks)));
            if counts {
                counted.entry(*node).or_default().push((asks.rank, asks));
            }
        }
        for (node, _) in candidates {
            let Some(list) = counted.get(&node) else {
                continue;
            };
            let best = list.iter().map(|(r, _)| *r).min().unwrap_or(0);
            for (_, asks) in list.iter().filter(|(r, _)| *r == best) {
                out.extend(asks.tokens.iter().map(|t| edit(node, t)));
            }
        }
    }

    /// What operating the members of a control did to the markup, by the member it belongs to.
    /// Nothing for one that was not operated and that no other one changed.
    fn recorded_edits(&self, members: &[usize]) -> HashMap<usize, Vec<Edit>> {
        let mut out: HashMap<usize, Vec<Edit>> = HashMap::new();
        for &m in members {
            let s = &self.switches[m];
            let Some(state) = s.state.and_then(|i| self.snap.recorded.states.get(i)) else {
                continue;
            };
            out.entry(m).or_default();
            let ticked = state.checked.iter().map(|c| {
                let there = |yes: bool| yes.then(String::new);
                Changed {
                    node: c.node,
                    attribute: ":checked".into(),
                    before: there(!c.value),
                    after: there(c.value),
                }
            });
            for change in state.changed.iter().cloned().chain(ticked) {
                let seats = self.seats.get(&change.node).into_iter().flatten();
                let mut within = seats.map(|s| s.switch).filter(|s| members.contains(s));
                // Selecting one tab changes the one the capture shows selected as well.
                let (owner, now_on) = match within.next_back() {
                    Some(other) if other != m => (other, false),
                    _ => (m, !s.on),
                };
                if owner != m && (s.on || !self.switches[owner].on) {
                    continue;
                }
                let edits = out.entry(owner).or_default();
                for (slot, before, mut after) in slots(&change) {
                    if let (Slot::Style(prop), Some(value)) = (&slot, &after)
                        && let Some(fits) = self.fitted(s.state, change.node, prop, value)
                    {
                        after = Some(fits.to_string());
                    }
                    let (on, off) = match now_on {
                        true => (after, before),
                        false => (before, after),
                    };
                    edits.push(Edit {
                        node: change.node,
                        slot,
                        on,
                        off,
                    });
                }
            }
        }
        out
    }

    /// A script that opens something measures it first. The height in pixels it then writes is
    /// that of the content at one width of the page: the value that fits at every width.
    fn fitted(
        &self,
        state: Option<usize>,
        node: usize,
        prop: &str,
        value: &str,
    ) -> Option<&'static str> {
        let fits = match prop {
            "height" => "auto",
            "max-height" => "none",
            _ => return None,
        };
        let px = |value: &str| value.strip_suffix("px")?.parse::<f64>().ok();
        let height = px(value).filter(|h| *h > 0.0)?;
        let then = standing(self.snap, state.into_iter());
        let (children, empty) = match then.get(&node) {
            Some((children, empty)) => (children.as_slice(), *empty),
            None => (self.snap.element_children(node), self.snap.is_empty(node)),
        };
        // The bar of a chart: there is nothing in it to measure.
        if empty {
            return None;
        }
        let boxes = children
            .iter()
            .filter_map(|c| self.snap.element(*c)?.bounds);
        let (top, bottom) = boxes.fold((f64::MAX, f64::MIN), |(top, bottom), [_, y, _, h]| {
            (top.min(y), bottom.max(y + h))
        });
        let computed = self.snap.computed(node);
        let around = [
            "padding-top",
            "padding-bottom",
            "border-top-width",
            "border-bottom-width",
        ];
        let around: f64 = (around.iter()).filter_map(|p| px(computed?.get(*p)?)).sum();
        // Text alone, or what has no box while it is closed, was measured all the same.
        let inside = bottom - top;
        (inside <= 0.0 || (inside - 1.0..=inside + around + 1.0).contains(&height)).then_some(fits)
    }

    fn edits(&self) -> Vec<Vec<Edit>> {
        let mut controls: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, s) in self.switches.iter().enumerate() {
            controls.entry(s.control).or_default().push(i);
        }
        // By kind of control and state it was captured in.
        let mut asked: HashMap<(bool, bool), Vec<StateCompound>> = HashMap::new();
        let mut out: Vec<Vec<Edit>> = vec![Vec::new(); self.switches.len()];
        for members in controls.values() {
            let mut seen_edits = self.recorded_edits(members);
            let mut from_members: HashMap<usize, Vec<Edit>> = HashMap::new();
            let compared = self.member_edits(members, &mut from_members);
            for &m in members {
                let s = &self.switches[m];
                // What was seen is not guessed at.
                let mut edits = seen_edits.remove(&m).unwrap_or_default();
                if s.state.is_some() {
                    out[m] = distinct(edits);
                    continue;
                }
                self.attribute_edits(m, members, &mut edits);
                edits.extend(from_members.remove(&m).unwrap_or_default());
                // `<details>` needs no script: its `open` is all there is.
                let scripted = s.holders.iter().any(|h| h.attr != "open");
                if scripted {
                    self.hidden_edits(m, members, &mut edits);
                }
                if scripted && !compared {
                    self.shown_edits(m, &mut edits);
                    let list = if s.on { OFF } else { word_list(s.kind) };
                    let asked = asked
                        .entry((s.kind == SwitchKind::Open, s.on))
                        .or_insert_with(|| state_compounds(self.cascade, list));
                    self.css_edits(m, asked, &mut edits);
                }
                out[m] = distinct(edits);
            }
        }
        out
    }
}

/// What a switch does to an element outside its control.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Change {
    /// A rule holds from then on, or no longer.
    Rule(usize, Tri),
    /// A script writes a property.
    Style(String, Option<String>),
}

type Elsewhere = BTreeMap<usize, BTreeSet<Change>>;

/// What a rule asks for, as far as controls can change it.
struct Asking {
    rule: usize,
    complex: Complex,
    /// The classes and attributes.
    names: Vec<String>,
    /// Whose fit changes with one of these on an element, and with the nodes in a parent.
    named: Fits,
    placed: Fits,
}

/// What operating a control changes outside of it.
struct Outside<'a> {
    snap: &'a Snapshot,
    switches: &'a [Switch],
    seats: &'a HashMap<usize, Vec<Seat>>,
    edits: &'a [Vec<Edit>],
    rules: Vec<Asking>,
    /// The children of the elements that any state adds some to.
    added: HashMap<usize, Vec<usize>>,
}

impl<'a> Outside<'a> {
    fn new(finder: &'a Finder<'a>, edits: &'a [Vec<Edit>]) -> Outside<'a> {
        let snap = finder.snap;
        let mut added: HashMap<usize, Vec<usize>> = HashMap::new();
        let all = snap.recorded.states.iter().flat_map(|s| &s.added);
        for node in all.map(|a| a.node).filter(|n| snap.element(*n).is_some()) {
            if let Some(parent) = snap.parent(node) {
                added.entry(parent).or_default().push(node);
            }
        }
        let rules = finder
            .cascade
            .rules
            .iter()
            .enumerate()
            .map(|(rule, r)| Asking {
                rule,
                complex: relaxed(&r.complex),
                names: asks_for(&r.complex).collect(),
                named: follows_names(&r.complex),
                placed: follows_place(&r.complex),
            });
        Outside {
            snap: finder.snap,
            switches: finder.switches,
            seats: &finder.seats,
            edits,
            rules: rules
                .filter(|r| !r.names.is_empty() || r.placed != Fits::Same)
                .collect(),
            added,
        }
    }

    /// The elements outside a member for which another rule holds while its switch is on, or on
    /// which its script then writes a style, each with what changes. The other members of its
    /// control are off: what one does is then the same whichever the capture shows on.
    fn of(&self, switch: usize) -> Elsewhere {
        let snap = self.snap;
        let s = &self.switches[switch];
        // A control in what another one shows is only operated while that is there.
        let around: Vec<usize> = s.state.map_or(Vec::new(), |state| {
            let mut chain = snap.recorded.chain(state);
            chain.pop();
            chain
        });
        // What the control itself adds looks as it was seen.
        let own = self.switches.iter().filter(|o| o.control == s.control);
        let own: Vec<usize> = own.filter_map(|o| o.state).collect();
        let outside = |node: usize| {
            let seats = self.seats.get(&node).into_iter().flatten();
            let its = |state| {
                let chain = snap.recorded.chain(state);
                chain.iter().any(|state| own.contains(state))
            };
            !snap.added_by(node).is_some_and(its)
                && !seats.map(|seat| seat.switch).any(|at| at == switch)
        };
        let mut out = Elsewhere::new();
        for e in self.edits[switch].iter().filter(|e| outside(e.node)) {
            if let Slot::Style(property) = &e.slot {
                let change = Change::Style(property.clone(), e.on.clone());
                out.entry(e.node).or_default().insert(change);
            }
        }
        let others: Vec<usize> = (0..self.switches.len())
            .filter(|&o| {
                let other = &self.switches[o];
                o != switch && other.control == s.control && other.on
            })
            .collect();
        let page = |on: bool| {
            let off = others.iter().map(|o| (self.edits[*o].as_slice(), false));
            let own = (self.edits[switch].as_slice(), on);
            let lists: Vec<(&[Edit], bool)> = off.chain([own]).collect();
            let turned = others.iter().filter_map(|o| self.switches[*o].state);
            let turned = turned.chain(s.state.filter(|_| on != s.on));
            Overrides {
                on: write(snap, &lists, Some),
                children: standing(snap, turned.chain(around.iter().copied())),
                ..Default::default()
            }
        };
        let (off, on) = (page(false), page(true));
        let names: HashSet<String> = (self.edits[switch].iter())
            .filter_map(|e| match &e.slot {
                Slot::Class(token) => Some(format!(".{token}")),
                Slot::Attr(name) => Some(format!("[{name}")),
                Slot::Style(_) => None,
            })
            .collect();
        let written: BTreeSet<usize> = self.edits[switch].iter().map(|e| e.node).collect();
        let parents = off.children.keys().chain(on.children.keys());
        let parents: BTreeSet<usize> = parents
            .filter(|p| off.children.get(p) != on.children.get(p))
            .copied()
            .collect();
        let [off, on] = [&off, &on].map(|overrides| EditedDom {
            inner: snap,
            overrides,
        });
        let below = |roots: &mut dyn Iterator<Item = usize>| {
            let mut found: BTreeSet<usize> = BTreeSet::new();
            let mut stack: Vec<usize> = roots.collect();
            while let Some(node) = stack.pop() {
                if found.insert(node) {
                    stack.extend(off.element_children(node));
                    stack.extend(on.element_children(node));
                    stack.extend(self.added.get(&node).into_iter().flatten());
                }
            }
            found
        };
        let reached = |at: &BTreeSet<usize>, fits: Fits| -> Vec<usize> {
            let mut each = at.iter().copied();
            let found: BTreeSet<usize> = match fits {
                Fits::Same => BTreeSet::new(),
                Fits::Children => at
                    .iter()
                    .flat_map(|n| {
                        off.element_children(*n)
                            .iter()
                            .chain(on.element_children(*n))
                    })
                    .chain(at)
                    .copied()
                    .collect(),
                Fits::Inside => below(&mut each),
                Fits::Beside => below(&mut each.map(|n| snap.parent(n).unwrap_or(n))),
                Fits::Around => {
                    let above = at.iter().flat_map(|n| ancestors(snap, *n));
                    above.chain(below(&mut each)).collect()
                }
                Fits::Any => snap.elements().collect(),
            };
            found.into_iter().filter(|n| outside(*n)).collect()
        };
        let mut known: HashMap<(bool, Fits), Vec<usize>> = HashMap::new();
        for asking in &self.rules {
            let named = asking.names.iter().any(|name| names.contains(name));
            for (applies, by_name, at, fits) in [
                (named, true, &written, asking.named),
                (!parents.is_empty(), false, &parents, asking.placed),
            ] {
                if !applies || fits == Fits::Same {
                    continue;
                }
                let nodes = known.entry((by_name, fits));
                for &node in nodes.or_insert_with(|| reached(at, fits)).iter() {
                    let holds = complex_match(&asking.complex, &on, node);
                    if holds != complex_match(&asking.complex, &off, node) {
                        let change = Change::Rule(asking.rule, holds);
                        out.entry(node).or_default().insert(change);
                    }
                }
            }
        }
        out
    }
}

/// Every element that carries an attribute at some time, with the switch that says when, as far
/// as one does.
fn signs_like(snap: &Snapshot, controls: &Controls, attr: &str) -> Vec<(usize, Option<usize>)> {
    let mut out: Vec<(usize, Option<usize>)> = Vec::new();
    for (at, s) in controls.switches.iter().enumerate() {
        let holders = s.holders.iter().filter(|h| h.attr == attr);
        out.extend(holders.map(|h| (h.node, Some(at))));
        let sign = s.sign.iter().filter(|(_, a)| a == attr);
        out.extend(sign.map(|(node, _)| (*node, Some(at))));
    }
    let known: BTreeSet<usize> = out.iter().map(|(node, _)| *node).collect();
    let carried = controls.carried.iter().filter(|(_, a)| *a == attr);
    let (name, value) = match attr.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (attr, None),
    };
    // Of the page itself, and what Tailwind takes for `open`.
    let own = snap.elements().filter(|&n| {
        let has = snap.attr(n, name);
        has.is_some_and(|has| value.is_none_or(|v| v == has))
            || attr == "open"
                && (snap.attr(n, "popover").is_some()
                    || matches!(snap.tag(n), "details" | "dialog" | "select"))
    });
    let more: BTreeSet<usize> = carried.map(|(node, _)| *node).chain(own).collect();
    out.extend(more.difference(&known).map(|n| (*n, None)));
    out
}

/// The first edit of each slot.
fn distinct(mut edits: Vec<Edit>) -> Vec<Edit> {
    let mut seen = HashSet::new();
    edits.retain(|e| seen.insert((e.node, e.slot.clone())));
    edits
}

/// The slots of an attribute a script wrote, before and after.
fn slots(change: &Changed) -> Vec<(Slot, Option<String>, Option<String>)> {
    let (before, after) = (change.before.as_deref(), change.after.as_deref());
    match change.attribute.as_str() {
        "class" => {
            let tokens = |v: Option<&str>| -> BTreeSet<String> {
                let tokens = v.unwrap_or("").split_ascii_whitespace();
                tokens.map(str::to_string).collect()
            };
            let (before, after) = (tokens(before), tokens(after));
            let there = |yes: bool| yes.then(String::new);
            (before.symmetric_difference(&after))
                .map(|token| {
                    let slot = Slot::Class(token.clone());
                    (
                        slot,
                        there(before.contains(token)),
                        there(after.contains(token)),
                    )
                })
                .collect()
        }
        "style" => {
            let declared = |v: Option<&str>| -> BTreeMap<String, String> {
                let list = v.map(css::parse_declarations).unwrap_or_default();
                list.into_iter()
                    .map(|d| {
                        let bang = if d.important { " !important" } else { "" };
                        (
                            d.name,
                            format!("{}{bang}", css::to_css(&css::trim(&d.value))),
                        )
                    })
                    .collect()
            };
            let (before, after) = (declared(before), declared(after));
            let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
            names
                .into_iter()
                .filter(|name| before.get(*name) != after.get(*name))
                .map(|name| {
                    let slot = Slot::Style(name.clone());
                    (slot, before.get(name).cloned(), after.get(name).cloned())
                })
                .collect()
        }
        // `:popover-open` among them, a pseudo-class that no attribute stands for.
        name => vec![(
            Slot::Attr(name.to_ascii_lowercase()),
            change.before.clone(),
            change.after.clone(),
        )],
    }
}

/// The element children of every node that these states add something to or take something from,
/// and whether the node is empty then.
fn standing(
    snap: &Snapshot,
    states: impl Iterator<Item = usize>,
) -> HashMap<usize, (Vec<usize>, bool)> {
    let recorded = &snap.recorded;
    // Another capture of the page knows nothing of them.
    let states = states.filter(|s| *s < recorded.states.len());
    let states: BTreeSet<usize> = states.flat_map(|s| recorded.chain(s)).collect();
    let states: Vec<usize> = states.into_iter().collect();
    (recorded.children(&states).into_iter())
        .map(|(parent, mut children)| {
            let empty = children.is_empty();
            children.retain(|child| snap.element(*child).is_some());
            (parent, (children, empty))
        })
        .collect()
}

/// The classes (`.name`) and attributes (`[name`) a selector asks for, wherever it does.
fn asks_for(complex: &Complex) -> impl Iterator<Item = String> + '_ {
    fn within(simple: &Simple) -> Vec<String> {
        match simple {
            Simple::Class(name) => vec![format!(".{name}")],
            Simple::Attr { name, .. } => vec![format!("[{}", name.to_ascii_lowercase())],
            Simple::Pseudo(name) => match name.as_str() {
                "open" | "disabled" | "required" => vec![format!("[{name}")],
                "enabled" => vec!["[disabled".to_string()],
                "optional" => vec!["[required".to_string()],
                // Several of these are recorded under their own name.
                _ => vec![format!("[:{name}")],
            },
            Simple::Is(l) | Simple::Where(l) | Simple::Not(l) | Simple::Has(l) => {
                l.0.iter().flat_map(asks_for).collect()
            }
            Simple::Nth { of: Some(l), .. } => l.0.iter().flat_map(asks_for).collect(),
            _ => Vec::new(),
        }
    }
    (complex.compounds.iter()).flat_map(|c| c.simples.iter().flat_map(within))
}

/// Which elements a selector can start or stop to fit when something changes at a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Fits {
    /// None: it does not ask for that.
    Same,
    /// It and the elements right in it.
    Children,
    /// It and everything in it.
    Inside,
    /// What stands beside it, too.
    Beside,
    /// Everything in it and around it.
    Around,
    Any,
}

fn is_beside(combinator: &Combinator) -> bool {
    matches!(
        combinator,
        Combinator::NextSibling | Combinator::LaterSibling
    )
}

/// … when the node gets another class or attribute.
fn follows_names(complex: &Complex) -> Fits {
    let of = |simple: &Simple| match simple {
        Simple::Has(_) => Fits::Any,
        Simple::Nth { of: Some(_), .. } => Fits::Beside,
        Simple::Is(l) | Simple::Where(l) | Simple::Not(l) => {
            let each = l.0.iter().map(follows_names);
            each.max().unwrap_or(Fits::Inside)
        }
        _ => Fits::Inside,
    };
    let beside = complex.combinators.iter().any(is_beside);
    let simples = complex.compounds.iter().flat_map(|c| &c.simples);
    let most = simples.map(of).max().unwrap_or(Fits::Inside);
    most.max(if beside { Fits::Beside } else { Fits::Inside })
}

/// … when others are added to the node or taken from it.
fn follows_place(complex: &Complex) -> Fits {
    let of = |simple: &Simple| match simple {
        Simple::Has(l) => match l.0.iter().any(|c| c.combinators.iter().any(is_beside)) {
            true => Fits::Any,
            false => Fits::Around,
        },
        Simple::Nth { .. } => Fits::Children,
        Simple::Pseudo(name) => {
            match name == "empty" || name.ends_with("-child") || name.ends_with("-of-type") {
                true => Fits::Children,
                false => Fits::Same,
            }
        }
        Simple::Is(l) | Simple::Where(l) | Simple::Not(l) => {
            l.0.iter().map(follows_place).max().unwrap_or(Fits::Same)
        }
        _ => Fits::Same,
    };
    let asked = |c: &Compound| c.simples.iter().map(of).max().unwrap_or(Fits::Same);
    let Some((last, before)) = complex.compounds.split_last() else {
        return Fits::Same;
    };
    // What a compound further up asks for is about everything in the element it stands for;
    // `.nav:has(.menu) + main` is about what is nowhere near the menu.
    let before = before.iter().map(|c| match asked(c) {
        Fits::Same => Fits::Same,
        Fits::Children | Fits::Inside => Fits::Inside,
        _ => Fits::Any,
    });
    let beside = match complex.combinators.split_last() {
        Some((_, before)) if before.iter().any(is_beside) => Fits::Inside,
        Some((last, _)) if is_beside(last) => Fits::Children,
        _ => Fits::Same,
    };
    before.fold(asked(last).max(beside), Fits::max)
}

fn word_list(kind: SwitchKind) -> &'static [&'static str] {
    match kind {
        SwitchKind::Open => OPEN,
        SwitchKind::Select => SELECTED,
    }
}

/// Does a rule for this word describe the off state of such a control? `.button.inactive` is no
/// closed trigger, and what hides a trigger is not its state (see [`PANEL_WORDS`]).
fn says_off(kind: SwitchKind, word: &str, place: Place) -> bool {
    match kind {
        _ if PANEL_WORDS.contains(&word) => place == Place::Panel,
        SwitchKind::Open => matches!(word, "closed" | "collapsed"),
        SwitchKind::Select => !matches!(word, "closed" | "collapsed"),
    }
}

/// Does this declaration keep its element from being seen?
pub fn hides(prop: &str, value: &str) -> bool {
    let v = value.trim();
    let zero = || {
        let digits = v.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
        digits.parse::<f64>() == Ok(0.0)
    };
    match prop {
        "display" => v == "none",
        "visibility" => matches!(v, "hidden" | "collapse"),
        "opacity" => super::super::cascade::opacity_is_zero(v),
        "height" | "max-height" | "block-size" | "max-block-size" => zero(),
        "grid-template-rows" => v == "0fr" || v == "minmax(0, 0fr)",
        "content-visibility" => v == "hidden",
        _ => false,
    }
}

/// Does this declaration cut its element away (`.visually-hidden`)?
pub fn clips(prop: &str, value: &str) -> bool {
    let v = value.trim();
    match prop {
        "clip" => v.starts_with("rect(0") || v.starts_with("rect(1px"),
        "clip-path" => v == "inset(50%)" || v == "inset(100%)" || v == "circle(0)",
        _ => false,
    }
}

/// What a hiding declaration becomes when nothing in the capture says what replaces it.
pub fn shown_value(prop: &str) -> Option<&'static str> {
    Some(match prop {
        "display" => super::layers::REVERT,
        "visibility" => "visible",
        "opacity" => "1",
        "height" | "block-size" => "auto",
        "max-height" | "max-block-size" => "none",
        "grid-template-rows" => "1fr",
        "content-visibility" => "visible",
        _ => return None,
    })
}

/// Apply edits to a snapshot's attributes, in order, each list in its on or off state. `place`
/// maps a node of the edits to a node of `snap` (another capture of the same page).
fn write(
    snap: &Snapshot,
    lists: &[(&[Edit], bool)],
    place: impl Fn(usize) -> Option<usize>,
) -> Values {
    let mut classes: HashMap<usize, Vec<String>> = HashMap::new();
    let mut styles: HashMap<usize, Vec<(String, String)>> = HashMap::new();
    let mut out = Values::new();
    for (edits, on) in lists {
        for e in *edits {
            let Some(node) = place(e.node) else { continue };
            let value = if *on { &e.on } else { &e.off };
            match &e.slot {
                Slot::Class(token) => {
                    let list = classes.entry(node).or_insert_with(|| {
                        snap.attr(node, "class")
                            .unwrap_or("")
                            .split_ascii_whitespace()
                            .map(str::to_string)
                            .collect()
                    });
                    match value {
                        Some(_) if !list.contains(token) => list.push(token.clone()),
                        None => list.retain(|t| t != token),
                        _ => {}
                    }
                }
                Slot::Style(prop) => {
                    let list = styles.entry(node).or_insert_with(|| {
                        snap.attr(node, "style")
                            .map(css::parse_declarations)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|d| {
                                let bang = if d.important { " !important" } else { "" };
                                let value = css::to_css(&css::trim(&d.value));
                                (d.name, format!("{value}{bang}"))
                            })
                            .collect()
                    });
                    list.retain(|(p, _)| p != prop);
                    if let Some(v) = value {
                        list.push((prop.clone(), v.clone()));
                    }
                }
                Slot::Attr(name) => {
                    out.entry(node)
                        .or_default()
                        .insert(name.clone(), value.clone());
                }
            }
        }
    }
    for (node, list) in classes {
        out.entry(node)
            .or_default()
            .insert("class".into(), Some(list.join(" ")));
    }
    for (node, list) in styles {
        let text: Vec<String> = list.iter().map(|(p, v)| format!("{p}: {v}")).collect();
        out.entry(node)
            .or_default()
            .insert("style".into(), Some(text.join("; ")));
    }
    out
}

/// The original's page in every state its elements are resolved in: the controls an element is
/// part of are in the state of its look, all others stay as the capture shows them.
#[derive(Default)]
pub struct Pages {
    /// By the controls, and the switches of them that are on.
    of: HashMap<(Vec<usize>, Vec<usize>), Overrides>,
    captured: Overrides,
}

impl Pages {
    /// The page for one of the [`SwitchPlan::looks`] of an element.
    pub fn at(&self, plan: &SwitchPlan, node: usize, on: &[usize]) -> &Overrides {
        let state = (plan.controls(node), on.to_vec());
        self.of.get(&state).unwrap_or(&self.captured)
    }
}

impl SwitchPlan {
    pub fn new(snap: &Snapshot, cascade: &Cascade, controls: Controls) -> SwitchPlan {
        let switches = &controls.switches;
        let finder = Finder::new(snap, cascade, switches, &controls.portaled);
        let edits = finder.edits();
        let mut markers = markers(snap, switches);
        let mut gates: HashMap<usize, Vec<NodeGate>> = HashMap::new();
        for (node, seats) in &finder.seats {
            let mut list: Vec<NodeGate> = Vec::new();
            for seat in seats {
                let h = &switches[seat.switch].holders[seat.holder];
                let gate = Gate {
                    group: (!seat.own).then(|| markers[&h.node].clone()),
                    has: false,
                    attr: h.attr.to_string(),
                    of: None,
                    unless: None,
                };
                // Two controls on one part cannot be told apart by one attribute.
                if list.iter().all(|g| g.gate != gate) {
                    list.push(NodeGate {
                        gate,
                        switch: seat.switch,
                        inverted: h.inverted,
                    });
                }
            }
            gates.insert(*node, list);
        }
        let mut shown_by = HashMap::new();
        for (i, s) in switches.iter().enumerate() {
            if s.holders.iter().all(|h| h.role != Role::Content) {
                continue;
            }
            for (node, _) in finder.showing(i) {
                if let Some(at) = gates[&node].iter().position(|g| g.switch == i) {
                    shown_by.insert(node, at);
                }
            }
        }
        // What the controls change outside themselves, as far as it was seen.
        let mut around: HashMap<usize, BTreeSet<usize>> = HashMap::new();
        let mut called: HashMap<usize, String> = HashMap::new();
        let mut left_out: Vec<(String, &'static str)> = Vec::new();
        let operated: Vec<usize> = (0..switches.len())
            .filter(|&i| switches[i].state.is_some())
            .collect();
        let outside = Outside::new(&finder, &edits);
        let found = par::map_with(&operated, || (), |(), &s| outside.of(s));
        let elsewhere: HashMap<usize, Elsewhere> = operated.iter().copied().zip(found).collect();
        let mut by_control: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in operated {
            by_control.entry(switches[i].control).or_default().push(i);
        }
        // Where things stand at run time.
        let body = snap.elements().find(|&n| snap.tag(n) == "body");
        let parent = |node: usize| match controls.portaled.contains(&node) {
            true => body,
            false => snap.parent(node),
        };
        let above = |node: usize, inner: usize| {
            let mut around = std::iter::successors(parent(inner), |&p| parent(p));
            around.any(|a| a == node)
        };
        let mut carriers: HashMap<String, Vec<(usize, Option<usize>)>> = HashMap::new();
        for (control, members) in by_control {
            let mut leave = |switch: usize, why: &'static str| {
                let label = switches[switch].label.clone();
                if !left_out.iter().any(|(l, w)| *l == label && *w == why) {
                    left_out.push((label, why));
                }
            };
            // Whatever asks for the attribute of what the visitor operates finds it on every
            // member of which one is always on.
            let one_of_many = members.iter().any(|&m| {
                let s = &switches[m];
                let of_control = switches.iter().filter(|o| o.control == s.control);
                s.kind == SwitchKind::Select && s.sign.is_none() && of_control.count() > 1
            });
            if one_of_many {
                if members.iter().any(|m| !elsewhere[m].is_empty()) {
                    leave(
                        members[0],
                        "nothing on the page says which of its members is on",
                    );
                }
                continue;
            }
            let mut far: Vec<(usize, (usize, String), &Elsewhere)> = (members.iter())
                .filter_map(|&m| Some((m, switches[m].sign()?, &elsewhere[&m])))
                .collect();
            // One stands for all that do the same to an element: the one that the capture shows.
            far.sort_by_key(|(m, ..)| !switches[*m].on);
            if far.iter().any(|(_, _, nodes)| nodes.len() > MAX_ELSEWHERE) {
                leave(members[0], "it changes too much of the page");
                continue;
            }
            // Around the signs of all members, so that a node asks the same part about each.
            let signs: Vec<usize> = far.iter().map(|(_, (sign, _), _)| *sign).collect();
            let common =
                |node: usize| common_ancestor(&parent, signs.iter().copied().chain([node]));
            for (switch, (sign, attr), nodes) in &far {
                let alike = carriers.entry(attr.clone());
                let alike = alike.or_insert_with(|| signs_like(snap, &controls, attr));
                for (&node, change) in *nodes {
                    let (part, has) = match node {
                        _ if node == *sign => (None, false),
                        _ if above(node, *sign) => (None, true),
                        _ if above(*sign, node) => (Some(*sign), false),
                        _ => (common(node), true),
                    };
                    // Others carry the attribute as well, and do not do the same to this element.
                    let scope = part.unwrap_or(node);
                    // A member that nobody operated is taken to do what the others do.
                    let member = |other: &usize| switches[*other].control == control;
                    let others: Vec<Option<usize>> = (alike.iter())
                        .filter(|(n, _)| has && n != sign && above(scope, *n))
                        .map(|(_, other)| *other)
                        .filter(|other| {
                            let Some(other) = other else { return true };
                            match elsewhere.get(other) {
                                Some(does) => does.get(&node) != Some(change),
                                None => !member(other) || gates_of(&gates, node, *other).is_some(),
                            }
                        })
                        .collect();
                    // The member that the element belongs to has a look of its own while it is on.
                    let unless = match others[..] {
                        [Some(other)] if member(&other) => gates_of(&gates, node, other),
                        _ => None,
                    };
                    let mut of = None;
                    if !others.is_empty() && unless.is_none() {
                        of = switches[*switch].called.clone();
                        let same = others.iter().flatten();
                        let mut same = same.filter(|o| switches[**o].called == of);
                        // One that nobody operated is taken to do what the others of its
                        // component do.
                        if of.is_none() || same.any(|o| elsewhere.contains_key(o)) {
                            leave(*switch, "nothing tells it from another control of its kind");
                            continue;
                        }
                        called.extend(of.iter().map(|of| (*sign, of.clone())));
                    }
                    if let Some(part) = part {
                        name_part(snap, part, &mut markers);
                        around.entry(control).or_default().insert(part);
                    }
                    let gate = Gate {
                        group: part.map(|part| markers[&part].clone()),
                        has,
                        attr: attr.clone(),
                        of,
                        unless,
                    };
                    let list = gates.entry(node).or_default();
                    if list.iter().all(|g| g.gate != gate) {
                        list.push(NodeGate {
                            gate,
                            switch: *switch,
                            inverted: false,
                        });
                    }
                }
            }
        }
        // The elements that a state adds, and the switches it takes.
        let by_state: HashMap<usize, usize> = (switches.iter().enumerate())
            .filter_map(|(i, s)| Some((s.state?, i)))
            .collect();
        let of_state = |state: usize| -> Option<Vec<usize>> {
            let chain = snap.recorded.chain(state).into_iter();
            let on: Option<Vec<usize>> = chain.map(|s| by_state.get(&s).copied()).collect();
            on
        };
        let within = (snap.elements().skip_while(|n| *n < snap.recorded.at_rest))
            .filter_map(|node| Some((node, of_state(snap.added_by(node)?))))
            .collect();
        SwitchPlan {
            edits,
            gates,
            within,
            markers,
            around,
            called,
            left_out,
            shown_by,
            switches: controls.switches,
        }
    }

    /// Is the element in the project? One that only shows while a control is operated is not
    /// when nothing in the project does what that control does.
    pub fn has(&self, node: usize) -> bool {
        self.within.get(&node).is_none_or(Option::is_some)
    }

    /// The switches it takes to see an element that is not there at rest.
    fn seen_with(&self, node: usize) -> &[usize] {
        self.within
            .get(&node)
            .and_then(Option::as_deref)
            .unwrap_or(&[])
    }

    /// The gates of an element, outermost switch first; empty outside every control.
    pub fn gates(&self, node: usize) -> &[NodeGate] {
        self.gates.get(&node).map_or(&[], Vec::as_slice)
    }

    /// The switches that are on in the element's unconditional look: those whose gate holds
    /// while they are off, and those it takes to see the element at all.
    pub fn resting(&self, node: usize) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .gates(node)
            .iter()
            .filter(|g| g.inverted)
            .map(|g| g.switch)
            .chain((self.seen_with(node).iter().copied()).filter(|s| !self.switches[*s].on))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The switches that are on while the element's gate `at` holds and no other does.
    pub fn gated(&self, node: usize, at: usize) -> Vec<usize> {
        let switch = self.gates(node)[at].switch;
        let mut out = self.resting(node);
        match out.iter().position(|s| *s == switch) {
            Some(i) => {
                out.remove(i);
            }
            None => {
                // A tab goes off when another one goes on: the panel that says so by an attribute
                // it carries while its tab is off is out of sight then.
                let control = self.switches[switch].control;
                let gates = self.gates(node).iter();
                let others: Vec<usize> = gates.filter(|g| g.inverted).map(|g| g.switch).collect();
                out.retain(|s| self.switches[*s].control != control || !others.contains(s));
                out.push(switch);
                out.sort_unstable();
            }
        }
        out
    }

    /// The switches the capture shows on.
    pub fn shown(&self) -> Vec<bool> {
        self.switches.iter().map(|s| s.on).collect()
    }

    /// The switches another capture of the page shows on: the state most of their slots hold there.
    pub fn shown_in(&self, snap: &Snapshot, place: impl Fn(usize) -> Option<usize>) -> Vec<bool> {
        let holds = |e: &Edit, node: usize, value: &Option<String>| match &e.slot {
            Slot::Class(token) => {
                let there = snap
                    .attr(node, "class")
                    .is_some_and(|c| c.split_ascii_whitespace().any(|t| t == token));
                there == value.is_some()
            }
            Slot::Attr(name) => match name.strip_prefix(':') {
                Some(state) => snap.state(node, state) == value.is_some().into(),
                None => snap.attr(node, name) == value.as_deref(),
            },
            Slot::Style(prop) => inline(snap, node).get(prop) == value.as_ref(),
        };
        self.switches
            .iter()
            .zip(&self.edits)
            .map(|(s, edits)| {
                let (mut on, mut off) = (0, 0);
                for e in edits.iter().filter(|e| e.on != e.off) {
                    if let Some(node) = place(e.node) {
                        on += usize::from(holds(e, node, &e.on));
                        off += usize::from(holds(e, node, &e.off));
                    }
                }
                if on == off { s.on } else { on > off }
            })
            .collect()
    }

    /// The switches of the element's gates among those a capture shows on.
    pub fn captured(&self, node: usize, shown: &[bool]) -> Vec<usize> {
        let seen_with = self.seen_with(node);
        let operated = |s: usize| {
            let control = self.switches[s].control;
            seen_with
                .iter()
                .any(|o| self.switches[*o].control == control)
        };
        let mut out: Vec<usize> = self
            .gates(node)
            .iter()
            .map(|g| g.switch)
            .filter(|s| shown[*s] && !operated(*s))
            .chain(seen_with.iter().copied().filter(|s| !self.switches[*s].on))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The looks of an element with the switches that are on in each: at rest, then behind each
    /// gate.
    pub fn looks(&self, node: usize) -> Vec<(Look, Vec<usize>)> {
        let mut out = vec![(Look::Resting, self.resting(node))];
        for at in 0..self.gates(node).len() {
            out.push((Look::Gated(at), self.gated(node, at)));
        }
        out
    }

    /// Which look a capture shows (see [`SwitchPlan::shown`]). Inside two controls that are both
    /// on it is none of them: a part that is there to be shown looks as its own switch says then,
    /// for anything else the answer is `None`.
    pub fn captured_look(&self, node: usize, shown: &[bool]) -> Option<Look> {
        let captured = self.captured(node, shown);
        self.looks(node)
            .into_iter()
            .find(|(_, on)| *on == captured)
            .map(|(look, _)| look)
            .or_else(|| {
                let at = *self.shown_by.get(&node)?;
                let g = &self.gates(node)[at];
                Some(if shown[g.switch] == g.inverted {
                    Look::Resting
                } else {
                    Look::Gated(at)
                })
            })
    }

    /// The controls an element is part of.
    fn controls(&self, node: usize) -> Vec<usize> {
        let gates = self.gates(node).iter().map(|g| g.switch);
        let of = |s: usize| self.switches[s].control;
        let mut out: Vec<usize> = gates
            .chain(self.seen_with(node).iter().copied())
            .map(of)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The parts whose marker class is read, given the gates the elements use: the same part of
    /// every member of the control, so that they keep one class string.
    pub fn marked(&self, used: &[(usize, usize)]) -> BTreeSet<usize> {
        let read: HashSet<(usize, &str)> = used
            .iter()
            .flat_map(|&(node, at)| {
                let g = &self.gates(node)[at];
                let own = g.gate.unless.as_ref().and_then(|own| own.group.as_deref());
                let parts = g.gate.group.as_deref().into_iter().chain(own);
                parts.map(|part| (self.switches[g.switch].control, part))
            })
            .collect();
        let around = self.around.iter();
        let around = around.flat_map(|(control, nodes)| nodes.iter().map(|n| (*control, *n)));
        self.switches
            .iter()
            .flat_map(|s| s.holders.iter().map(move |h| (s.control, h.node)))
            .chain(around)
            .filter(|(control, node)| read.contains(&(*control, self.markers[node].as_str())))
            .map(|(_, node)| node)
            .collect()
    }

    /// The switches that change something another capture of the page does not have, given which
    /// of its elements stands for each of this one: a layer that a script adds, for example.
    pub fn partly(&self, snap: &Snapshot, place: impl Fn(usize) -> Option<usize>) -> Vec<bool> {
        let recorded = &snap.recorded;
        let switches = self.switches.iter().zip(&self.edits);
        let partly = switches.map(|(s, edits)| {
            let state = s.state.map(|s| &recorded.states[s]);
            state.is_some_and(|s| !s.added.is_empty() || !s.removed.is_empty())
                || edits.iter().any(|e| place(e.node).is_none())
        });
        partly.collect()
    }

    /// The elements whose word on which member of a control is on the gates of `used` ask for.
    pub fn signs(&self, used: &[(usize, usize)]) -> BTreeSet<usize> {
        let signs = used.iter().filter_map(|&(node, at)| {
            let g = &self.gates(node)[at];
            let (sign, attr) = self.switches[g.switch].sign.as_ref()?;
            (*attr == g.gate.attr).then_some(*sign)
        });
        signs.collect()
    }

    /// The class each element carries by which the gates of `used` ask for it.
    pub fn called(&self, used: &[(usize, usize)]) -> BTreeMap<usize, String> {
        let asked = used
            .iter()
            .filter_map(|&(node, at)| self.gates(node)[at].gate.of.as_ref());
        let asked: HashSet<&String> = asked.collect();
        let called = self.called.iter().filter(|(_, name)| asked.contains(name));
        called.map(|(node, name)| (*node, name.clone())).collect()
    }

    /// The original's page with the switches of `on` on and the other `members` off. Everything
    /// else stays as the capture, which shows the switches of `shown` on, has it.
    fn values(
        &self,
        snap: &Snapshot,
        shown: &[bool],
        (members, on): (&[usize], &[usize]),
        place: impl Fn(usize) -> Option<usize>,
    ) -> Values {
        let operated = |state: bool| {
            let which = move |s: &&usize| shown[**s] != state && on.contains(s) == state;
            let edits = move |&s: &usize| (self.edits[s].as_slice(), state);
            members.iter().filter(which).map(edits)
        };
        let lists: Vec<(&[Edit], bool)> = operated(false).chain(operated(true)).collect();
        write(snap, &lists, place)
    }

    /// The same, given the page with all `members` off.
    fn page(
        &self,
        snap: &Snapshot,
        shown: &[bool],
        (members, on): (&[usize], &[usize]),
        off: &Arc<Values>,
        place: impl Fn(usize) -> Option<usize>,
    ) -> Overrides {
        let edits = on.iter().flat_map(|&s| &self.edits[s]);
        let nodes: HashSet<usize> = edits.map(|e| e.node).collect();
        let own = |n: usize| nodes.contains(&n).then(|| place(n)).flatten();
        let mut values = self.values(snap, shown, (members, on), own);
        for node in nodes.iter().filter_map(|&n| place(n)) {
            // As captured: an empty entry keeps what `off` says away.
            values.entry(node).or_default();
        }
        // What the states add and take away. Another capture of the page has none of them.
        let operated = |s: &&usize| on.contains(s) != self.switches[**s].on;
        let states = members.iter().filter(operated);
        let children = standing(snap, states.filter_map(|s| self.switches[*s].state));
        Overrides {
            off: off.clone(),
            on: values,
            children,
        }
    }

    /// The pages the looks of the elements are resolved on.
    pub fn pages(
        &self,
        snap: &Snapshot,
        shown: &[bool],
        place: impl Fn(usize) -> Option<usize>,
    ) -> Pages {
        let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, s) in self.switches.iter().enumerate() {
            members.entry(s.control).or_default().push(i);
        }
        let mut out = Pages::default();
        let mut all_off: HashMap<Vec<usize>, Arc<Values>> = HashMap::new();
        let seen = self.within.iter().filter(|(_, on)| on.is_some());
        for &node in self.gates.keys().chain(seen.map(|(node, _)| node)) {
            let controls = self.controls(node);
            let around: Vec<usize> = (controls.iter())
                .flat_map(|c| members[c].iter().copied())
                .collect();
            let off = all_off
                .entry(controls.clone())
                .or_insert_with(|| self.values(snap, shown, (&around, &[]), &place).into());
            for (_, on) in self.looks(node) {
                (out.of.entry((controls.clone(), on))).or_insert_with_key(|(_, on)| {
                    self.page(snap, shown, (&around, on), off, &place)
                });
            }
        }
        out
    }

    /// Per set of switches that are on around an element in the capture: the page with only those
    /// on.
    pub fn alone(&self, snap: &Snapshot, shown: &[bool]) -> HashMap<Vec<usize>, Overrides> {
        let all: Vec<usize> = (0..self.switches.len()).collect();
        let around = self.gates.keys().map(|&n| self.captured(n, shown));
        let sets: BTreeSet<Vec<usize>> = around.chain([Vec::new()]).collect();
        let off = self.values(snap, shown, (&all, &[]), Some).into();
        sets.into_iter()
            .map(|on| {
                let page = self.page(snap, shown, (&all, &on), &off, Some);
                (on, page)
            })
            .collect()
    }

    /// Per set of switches: the rebuilt page's DOM with exactly those on, the parts' own
    /// attributes.
    pub fn rebuilt<'a>(
        &self,
        snap: &Snapshot,
        sets: BTreeSet<&'a [usize]>,
    ) -> HashMap<&'a [usize], Overrides> {
        let values = |on: &[usize], of: &dyn Fn(usize) -> bool| {
            let mut out = Values::new();
            for (i, s) in self.switches.iter().enumerate() {
                for h in s.holders.iter().filter(|h| of(h.node)) {
                    let there = on.contains(&i) != h.inverted;
                    out.entry(h.node)
                        .or_default()
                        .insert(h.attr.to_string(), there.then(String::new));
                }
                // One element carries the value of whichever member is on.
                if let Some((node, attr)) = s.sign.as_ref().filter(|(node, _)| of(*node)) {
                    let (name, value) = attr.split_once('=').unwrap_or((attr, ""));
                    let slot = out.entry(*node).or_default().entry(name.to_string());
                    let slot = slot.or_default();
                    if on.contains(&i) {
                        *slot = Some(value.to_string());
                    }
                }
            }
            out
        };
        let off = Arc::new(values(&[], &|_| true));
        sets.into_iter()
            .map(|set| {
                let switches = set.iter().map(|&s| &self.switches[s]);
                let nodes: HashSet<usize> = switches
                    .flat_map(|s| {
                        let holders = s.holders.iter().map(|h| h.node);
                        holders.chain(s.sign.as_ref().map(|(node, _)| *node))
                    })
                    .collect();
                let all = self.switches.iter().enumerate();
                let operated = all.filter(|(i, s)| set.contains(i) != s.on);
                let page = Overrides {
                    off: off.clone(),
                    on: values(set, &|n| nodes.contains(&n)),
                    children: standing(snap, operated.filter_map(|(_, s)| s.state)),
                };
                (set, page)
            })
            .collect()
    }
}

/// The part of a member that an element belongs to, by what it carries while the member is on.
fn gates_of(gates: &HashMap<usize, Vec<NodeGate>>, node: usize, member: usize) -> Option<Own> {
    let mut own = gates.get(&node)?.iter();
    let gate = &own
        .find(|g| g.switch == member && !g.inverted && !g.gate.has)?
        .gate;
    Some(Own {
        group: gate.group.clone(),
        attr: gate.attr.clone(),
    })
}

/// More elements than this are not written behind a gate for one control: a class on `<html>`
/// that says which theme the whole page has is no matter of single elements.
const MAX_ELSEWHERE: usize = 400;

fn common_ancestor(
    parent: &impl Fn(usize) -> Option<usize>,
    nodes: impl Iterator<Item = usize>,
) -> Option<usize> {
    let path = |node: usize| {
        let mut path: Vec<usize> = std::iter::successors(parent(node), |&p| parent(p)).collect();
        path.reverse();
        path
    };
    let mut paths = nodes.map(path);
    let mut common = paths.next()?;
    for path in paths {
        let same = common.iter().zip(&path).take_while(|(a, b)| a == b).count();
        common.truncate(same);
    }
    common.pop()
}

/// The name an element goes by as a part: after a class of its own that says what it is.
fn own_name(snap: &Snapshot, node: usize) -> Option<String> {
    let class = snap.attr(node, "class")?;
    let tokens: Vec<&str> = class
        .split_ascii_whitespace()
        .filter(|t| {
            !matches!(*t, "group" | "peer")
                // Hashed names (`css-1x2y3z`) say nothing; a module's do.
                && (css_module(t).is_some() || !crate::semantic::components::is_utility_class(t))
                && [OPEN, SELECTED, OFF]
                    .iter()
                    .all(|l| state_class(t, l).is_none())
        })
        .collect();
    let name = semantic_class(&tokens)?;
    let name = match css_module(&name) {
        Some((module, local)) => format!("{module}-{local}").to_ascii_lowercase(),
        None => name,
    };
    // Tailwind reads no `group-data-open/_entry:`.
    let name = name.trim_start_matches(['_', '-']);
    (!name.is_empty()).then(|| name.to_string())
}

/// Give an element that is no part of a control a name to mark it with, unlike those of the
/// parts it stands in and of the parts inside it.
fn name_part(snap: &Snapshot, node: usize, markers: &mut HashMap<usize, String>) {
    if markers.contains_key(&node) {
        return;
    }
    let base = own_name(snap, node).unwrap_or_else(|| match snap.tag(node) {
        tag @ ("main" | "header" | "footer" | "nav" | "aside" | "section" | "article") => {
            tag.to_string()
        }
        "html" | "body" => "page".to_string(),
        _ => "part".to_string(),
    });
    let taken: HashSet<&str> = (markers.iter())
        .filter(|(other, _)| {
            ancestors(snap, node).any(|a| a == **other)
                || ancestors(snap, **other).any(|a| a == node)
        })
        .map(|(_, name)| name.as_str())
        .collect();
    let numbered = (2..).map(|n| format!("{base}-{n}"));
    let name = std::iter::once(base.clone())
        .chain(numbered)
        .find(|name| !taken.contains(name.as_str()));
    markers.insert(node, name.unwrap_or(base));
}

/// A name for every part, the same on the members of one control and different from the names of
/// the parts around it: `group-data-open/item:` would otherwise also answer for an outer item.
fn markers(snap: &Snapshot, switches: &[Switch]) -> HashMap<usize, String> {
    let mut controls: BTreeMap<usize, Vec<&Switch>> = BTreeMap::new();
    for s in switches {
        controls.entry(s.control).or_default().push(s);
    }
    let mut order: Vec<(usize, &Vec<&Switch>)> = controls
        .values()
        .map(|members| {
            let top = members
                .iter()
                .flat_map(|s| s.holders.iter())
                .map(|h| depth(snap, h.node))
                .min()
                .unwrap_or(0);
            (top, members)
        })
        .collect();
    order.sort_by_key(|(top, _)| *top);
    let mut out: HashMap<usize, String> = HashMap::new();
    for (_, members) in order {
        let places = members.iter().map(|s| s.holders.len()).max().unwrap_or(0);
        for i in 0..places {
            let parts: Vec<&Holder> = members.iter().filter_map(|s| s.holders.get(i)).collect();
            let base = parts
                .iter()
                .find_map(|h| own_name(snap, h.node))
                .unwrap_or_else(|| parts[0].noun.to_string());
            let around: HashSet<String> = parts
                .iter()
                .flat_map(|h| ancestors(snap, h.node))
                .filter_map(|a| out.get(&a).cloned())
                .collect();
            let mut name = base.clone();
            let mut n = 2;
            while around.contains(&name) {
                name = format!("{base}-{n}");
                n += 1;
            }
            for h in parts {
                out.insert(h.node, name.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_words_are_read_from_class_tokens() {
        let class = |t: &str| state_class(t, OPEN).map(|c| (c.module, c.stem));
        assert_eq!(
            class("faq-item--open"),
            Some((None, Some("faq-item".into())))
        );
        assert_eq!(class("is-open"), Some((None, None)));
        assert_eq!(class("isOpen"), Some((None, None)));
        assert_eq!(class("w--open"), Some((None, None)));
        assert_eq!(class("menuOpen"), Some((None, Some("menu".into()))));
        assert_eq!(
            class("Accordion_itemOpen__x3F2a"),
            Some((Some("Accordion".into()), Some("item".into())))
        );
        for no in [
            "opening",
            "open-sans",
            "data-[open]:block",
            "openers",
            "group-open:flex",
            "menu__open",
        ] {
            assert_eq!(class(no), None, "{no}");
        }
        assert!(state_class("tab--inactive", OFF).is_some());
        assert!(state_class("tab--inactive", SELECTED).is_none());
    }

    #[test]
    fn state_attributes_need_a_state_word_and_a_plain_value() {
        let attr = |n: &str, op, v: &str| state_attr(n, op, v, OPEN).map(|(_, v)| v);
        assert_eq!(attr("data-open", AttrOp::Exists, ""), Some(String::new()));
        assert_eq!(
            attr("data-panel-open", AttrOp::Exists, ""),
            Some(String::new())
        );
        assert_eq!(
            attr("data-state", AttrOp::Equals, "open"),
            Some("open".into())
        );
        assert_eq!(
            attr("data-open", AttrOp::Equals, "true"),
            Some("true".into())
        );
        assert_eq!(attr("data-open", AttrOp::Equals, "false"), None);
        assert_eq!(attr("data-state", AttrOp::Equals, "closed"), None);
        assert_eq!(attr("data-theme", AttrOp::Exists, ""), None);
        assert_eq!(attr("open", AttrOp::Exists, ""), None);
    }

    #[test]
    fn gates_read_back_from_their_variants() {
        for variant in [
            "data-open",
            "open",
            "group-data-open/faq-item",
            "group-open/details",
            "data-[value=tiles]",
            "has-data-popup-open",
            "group-has-data-popup-open/nav",
            "group-has-data-[value=tiles]/articles",
            "has-[:where(.search-dialog)[data-popup-open]]",
            "group-has-[:where(.search-dialog)[data-popup-open]]/page",
            "group-has-[:where(.view)[data-value='2']]/articles",
        ] {
            assert_eq!(Gate::parse(variant).unwrap().variant(), variant);
        }
        for no in [
            "hover",
            "md",
            "group-hover",
            "data-[value=a b]",
            "data-[open]",
            "has-hover",
            "group-data-open",
        ] {
            assert_eq!(Gate::parse(no), None, "{no}");
        }
        let own = Gate::parse("data-open").unwrap();
        assert_eq!(own.selector(".a"), ".a[data-open]");
        let inside = Gate::parse("group-data-open/x").unwrap();
        assert_eq!(inside.selector(".a"), ":where(.group\\/x)[data-open] .a");
        let beside = Gate::parse("group-has-data-[value=b]/x").unwrap();
        assert_eq!(
            beside.selector(".a"),
            ":where(.group\\/x):has([data-value=\"b\"]) .a"
        );
        let of_one = Gate::parse("has-[:where(.menu)[data-popup-open]]").unwrap();
        assert_eq!(
            of_one.selector(".a"),
            ".a:has(:where(.menu)[data-popup-open])"
        );
    }

    /// A list of items is resolved with each of them open, so it has as many states as items. The
    /// closed items are the same in all of them.
    #[test]
    fn what_the_states_of_a_list_hold_grows_with_its_items_not_with_their_square() {
        use super::super::super::capture::Corpus;
        use super::super::super::verify::environment;
        use serde_json::json;
        let holder = |node, role, attr| Holder {
            node,
            role,
            attr,
            inverted: false,
            portal: false,
            noun: "part",
        };
        let kept = |items: usize, on: bool| -> usize {
            let el = |parent: Option<usize>, tag: &str, attrs: &[(&str, &str)]| {
                let attrs: Vec<_> = (attrs.iter())
                    .map(|(name, value)| json!({"name": name, "value": value}))
                    .collect();
                json!({"parent": parent, "kind": "element", "tag": tag, "bounds": null,
                       "attributes": attrs, "style": 0, "pseudo": {}})
            };
            let mut nodes = vec![el(None, "html", &[]), el(Some(0), "body", &[])];
            let mut switches = Vec::new();
            for control in 0..items {
                let root = nodes.len();
                let hidden: &[_] = if on { &[] } else { &[("hidden", "")] };
                nodes.extend([
                    el(Some(1), "div", &[]),
                    el(Some(root), "button", &[("aria-expanded", &on.to_string())]),
                    el(Some(root), "div", hidden),
                ]);
                switches.push(Switch {
                    label: String::new(),
                    kind: SwitchKind::Open,
                    control: 0,
                    key: Some(control.to_string()),
                    on,
                    holders: vec![
                        holder(root, Role::Root, "data-open"),
                        holder(root + 1, Role::Control, "data-panel-open"),
                        holder(root + 2, Role::Content, "data-open"),
                    ],
                    state: None,
                    sign: None,
                    called: None,
                });
            }
            let page = json!({
                "url": "https://t.test/", "color_scheme": "light",
                "viewport": {"width": 1000, "height": 800}, "nodes": nodes,
                "styles": {"strings": ["font-size", "16px"], "maps": [[[0, 1]]]},
                "stylesheets": [],
            });
            let dir = tempfile::tempdir().unwrap();
            let pages = dir.path().join("reconstruction/pages");
            std::fs::create_dir_all(&pages).unwrap();
            std::fs::write(pages.join("page-00000-1000x800.json"), page.to_string()).unwrap();
            let corpus = Corpus::load(dir.path()).unwrap();
            let snap = &corpus.snapshots[0];
            let cascade = Cascade::build(&[], &environment(snap));
            let plan = SwitchPlan::new(snap, &cascade, switches.into());
            let shown = plan.shown();
            let looks: Vec<Vec<usize>> = (plan.gates.keys())
                .flat_map(|&n| plan.looks(n))
                .map(|(_, set)| set)
                .collect();
            let rebuilt = plan.rebuilt(snap, looks.iter().map(Vec::as_slice).collect());
            let pages = plan.pages(snap, &shown, Some);
            let alone = plan.alone(snap, &shown);
            let states = (rebuilt.values()).chain(pages.of.values());
            let mut seen = HashSet::new();
            (states.chain(alone.values()))
                .map(|o| {
                    let first = seen.insert(Arc::as_ptr(&o.off));
                    o.on.len() + if first { o.off.len() } else { 0 }
                })
                .sum()
        };
        for on in [false, true] {
            let (few, many) = (kept(20, on), kept(40, on));
            assert!(few > 20 && many <= 2 * few, "{on}: {few}, {many}");
        }
    }

    #[test]
    fn hiding_declarations_and_their_replacements() {
        for (p, v) in [
            ("display", "none"),
            ("opacity", ".0"),
            ("max-height", "0px"),
            ("height", "0"),
            ("grid-template-rows", "0fr"),
            ("visibility", "hidden"),
        ] {
            assert!(hides(p, v), "{p}: {v}");
            assert!(shown_value(p).is_some_and(|s| !hides(p, s)), "{p}");
        }
        assert!(!hides("max-height", "40px"));
        assert!(!hides("height", "auto"));
        assert!(!hides("color", "0"));
    }
}
