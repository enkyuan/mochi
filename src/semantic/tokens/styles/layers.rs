//! Per-element style layers: the cascade resolved for each width interval and each forced
//! pointer/focus state, turned into mobile-first deltas (`base`, `min-[Wpx]:`, `hover:` ...).
//!
//! Only declarations the author cascade actually produces are translated, so the output
//! never contains UA defaults. Layers are computed from the cascade engine itself (media
//! conditions evaluated at a representative width of every interval between the media
//! thresholds found in the stylesheets); nothing is read back from computed style.

use super::super::cascade::{Cascade, Toggles, Winner, winner_cmp};
use super::super::container::Query;
use super::super::css::{self, Component, Item, Node, Sheet, Tok};
use super::super::eval;
use super::super::eval::Metrics;
use super::super::selector::{Dom, Tri};
use super::super::verify::signature;
use super::base::Floor;
use super::contained::When;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    FocusWithin,
    Hover,
    Focus,
    FocusVisible,
    Active,
    /// Not an element state: `@media (prefers-reduced-motion: reduce)` (Tailwind's `motion-reduce:`).
    ReducedMotion,
}

impl State {
    /// Tailwind's output order for these variants (later wins at equal specificity).
    pub const ALL: [State; 6] = [
        State::FocusWithin,
        State::Hover,
        State::Focus,
        State::FocusVisible,
        State::Active,
        State::ReducedMotion,
    ];

    /// The state this one builds on: `:focus` implies `:focus-within`, `:focus-visible` implies `:focus`.
    pub fn parent(self) -> Option<State> {
        match self {
            State::Focus => Some(State::FocusWithin),
            State::FocusVisible => Some(State::Focus),
            _ => None,
        }
    }

    pub fn variant(self) -> &'static str {
        match self {
            State::Hover => "hover",
            State::FocusWithin => "focus-within",
            State::Focus => "focus",
            State::FocusVisible => "focus-visible",
            State::Active => "active",
            State::ReducedMotion => "motion-reduce",
        }
    }

    /// Pseudo-class names that are true for the subject while this state is forced.
    fn forces(self, name: &str) -> bool {
        match self {
            State::Hover => name == "hover",
            State::FocusWithin => name == "focus-within",
            State::Focus => matches!(name, "focus" | "focus-within"),
            State::FocusVisible => matches!(name, "focus" | "focus-within" | "focus-visible"),
            State::Active => name == "active",
            State::ReducedMotion => false,
        }
    }
}

/// A DOM view in which one state is forced on one element, optionally with other class names.
pub struct ForcedDom<'a, D: Dom + ?Sized> {
    pub inner: &'a D,
    pub forced: Option<(usize, State)>,
    pub classes: Option<&'a HashMap<usize, String>>,
    /// The inline styles that go with those classes.
    pub styles: Option<&'a HashMap<usize, String>>,
}

impl<D: Dom + ?Sized> Dom for ForcedDom<'_, D> {
    fn tag(&self, node: usize) -> &str {
        self.inner.tag(node)
    }
    fn attr(&self, node: usize, name: &str) -> Option<&str> {
        if let Some(map) = self.classes {
            if name == "class" {
                return map.get(&node).map(String::as_str);
            }
            if name == "style" {
                return self.styles?.get(&node).map(String::as_str);
            }
        }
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
        if let Some((subject, state)) = self.forced
            && matches!(
                name,
                "hover" | "active" | "focus" | "focus-visible" | "focus-within"
            )
        {
            return (node == subject && state.forces(name)).into();
        }
        self.inner.state(node, name)
    }
    fn container(&self, node: usize, of_pseudo: bool, query: &Query) -> Tri {
        self.inner.container(node, of_pseudo, query)
    }
}

/// Width (CSS px) at which some media query in the sheets can change its answer.
pub fn width_breakpoints(sheets: &[&Sheet]) -> BTreeSet<u32> {
    fn thresholds(c: &Component, out: &mut BTreeSet<u32>) {
        match c {
            Component::Paren(inner) => {
                if inner.iter().any(|x| {
                    x.ident()
                        .is_some_and(|i| i.to_ascii_lowercase().contains("width"))
                }) {
                    for x in inner {
                        if let Component::Tok(Tok::Dimension { value, unit, .. }) = x {
                            let v = f64::from(*value);
                            let px = match unit.to_ascii_lowercase().as_str() {
                                "px" => v,
                                "em" | "rem" => v * 16.0,
                                "pt" => v * 96.0 / 72.0,
                                "pc" => v * 16.0,
                                "in" => v * 96.0,
                                "cm" => v * 96.0 / 2.54,
                                "mm" => v * 96.0 / 25.4,
                                "q" => v * 96.0 / 101.6,
                                _ => continue,
                            };
                            // `<= t` flips just after t, `>= t` at t: keep both neighbours.
                            for p in [px.floor(), px.floor() + 1.0, px.ceil()] {
                                if (1.0..=100_000.0).contains(&p) {
                                    out.insert(p as u32);
                                }
                            }
                        }
                    }
                }
                for x in inner {
                    thresholds(x, out);
                }
            }
            Component::Func(_, inner) => {
                for x in inner {
                    thresholds(x, out);
                }
            }
            _ => {}
        }
    }
    fn walk_items(items: &[Item], out: &mut BTreeSet<u32>) {
        for item in items {
            if let Item::Rule(node) = item {
                walk(node, out);
            }
        }
    }
    fn walk(node: &Node, out: &mut BTreeSet<u32>) {
        match node {
            Node::Style(r) => walk_items(&r.items, out),
            Node::At(at) => {
                if at.name == "media" {
                    for c in &at.prelude {
                        thresholds(c, out);
                    }
                }
                if let Some(items) = &at.items {
                    walk_items(items, out);
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    for sheet in sheets {
        for node in &sheet.nodes {
            walk(node, &mut out);
        }
    }
    out
}

/// One resolved declaration of a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decl {
    pub prop: String,
    pub value: String,
}

/// The author declarations of one element in one environment, in a normal form where the box
/// shorthands are expanded (so deltas between layers compare like with like).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layer {
    pub decls: BTreeMap<String, String>,
    /// The same properties in ascending cascade precedence (a later entry beats an earlier one
    /// when they overlap); plain-CSS recipes write declarations in this order.
    pub order: Vec<String>,
    /// Exact winners that write to the same longhand (`padding` and `padding-top`).
    pub conflicts: Vec<(String, String)>,
    /// Properties that depend on a condition the capture cannot decide. `decls` has what holds
    /// without the rules behind it, `undecided` what they say.
    pub uncertain: BTreeSet<String>,
    pub undecided: Vec<(String, String)>,
    /// Count of `!important` winners flattened to plain declarations.
    pub important: usize,
    /// Properties whose winner is `!important`.
    pub forced: BTreeSet<String>,
    /// Declarations the capture serialized with an empty value (Chrome does this for some
    /// shorthands that contain `var()`); they cannot be recovered and are skipped.
    pub empty: Vec<String>,
    /// Empty-valued declarations replaced by the captured computed value.
    pub recovered: Vec<String>,
    /// Declarations replaced by the captured end state (see [`settle_plan`]).
    pub settled: Vec<String>,
}

/// An author declaration whose captured computed value says the element ended up elsewhere:
/// the original's script (GSAP, WAAPI, an observer) revealed it after load, so the stylesheet's
/// `opacity: 0` / `translate: 0 12px` is only the pre-reveal state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settle {
    pub prop: String,
    /// The author value (text of the resolved declaration) this replaces.
    pub author: String,
    pub value: String,
}

fn identity(prop: &str, computed: &str) -> bool {
    let c = computed.trim();
    match prop {
        "transform" => {
            if c == "none" {
                return true;
            }
            // `matrix(a, b, c, d, e, f)` close to the identity (animation rounding noise).
            let nums = |inner: &str| -> Vec<f64> {
                inner
                    .split(',')
                    .filter_map(|x| x.trim().parse::<f64>().ok())
                    .collect()
            };
            if let Some(inner) = c.strip_prefix("matrix(").and_then(|r| r.strip_suffix(')')) {
                let n = nums(inner);
                return n.len() == 6
                    && (n[0] - 1.0).abs() < 1e-3
                    && (n[3] - 1.0).abs() < 1e-3
                    && n[1].abs() < 1e-3
                    && n[2].abs() < 1e-3
                    && n[4].abs() < 0.5
                    && n[5].abs() < 0.5;
            }
            if let Some(inner) = c
                .strip_prefix("matrix3d(")
                .and_then(|r| r.strip_suffix(')'))
            {
                let n = nums(inner);
                let want = [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ];
                return n.len() == 16 && n.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3);
            }
            false
        }
        "translate" => matches!(c, "none" | "0px" | "0px 0px" | "0px 0px 0px"),
        "scale" => matches!(c, "none" | "1" | "1 1" | "1 1 1"),
        "rotate" => matches!(c, "none" | "0deg"),
        _ => false,
    }
}

/// What the element's captured end state says about its resting-width author declarations:
/// opacity and visibility that differ, and transform-like properties that settled to identity.
/// `displayed`: it has a box. The browser gives no other element a `transform`, whatever its
/// rules say.
pub fn settle_plan(
    rest: &Layer,
    computed: &BTreeMap<String, String>,
    animated: bool,
    displayed: bool,
) -> Vec<Settle> {
    let mut out = Vec::new();
    for prop in [
        "opacity",
        "visibility",
        "transform",
        "translate",
        "scale",
        "rotate",
    ] {
        let (Some(author), Some(value)) = (rest.decls.get(prop), computed.get(prop)) else {
            continue;
        };
        let (a, c) = (author.trim(), value.trim());
        let differs = match prop {
            "opacity" => match (a.parse::<f64>(), c.parse::<f64>()) {
                // An element captured with an animation listed (`animation_states`) may be
                // mid-flight: only a clean end value (fully shown) is taken.
                (Ok(x), Ok(y)) => (x - y).abs() > 1e-3 && (!animated || (y - 1.0).abs() < 1e-9),
                _ => false,
            },
            "visibility" => {
                matches!(a, "hidden" | "visible" | "collapse")
                    && matches!(c, "hidden" | "visible" | "collapse")
                    && a != c
                    // An element with a listed animation: only the shown end state is taken.
                    && (!animated || c == "visible")
            }
            "transform" if !displayed => false,
            _ => a != "none" && identity(prop, c) && offsets_at_rest(a, computed),
        };
        if differs {
            let settled = if prop == "opacity" || prop == "visibility" {
                c.to_string()
            } else {
                "none".to_string()
            };
            out.push(Settle {
                prop: prop.to_string(),
                author: author.clone(),
                value: settled,
            });
        }
    }
    out
}

/// Does the author's transform-like value, with its custom properties read from the captured
/// computed style, move the element? False when it is identity only because a variable is 0 at
/// rest (`translateY(var(--y, 0px))`): that is not a reveal, and hover/media rules that change
/// only the variable must keep working. Unresolvable variables count as "no".
fn offsets_at_rest(author: &str, computed: &BTreeMap<String, String>) -> bool {
    let components = css::parse_components(author);
    let text = if eval::needs_substitution(&components) {
        let lookup = |name: &str| -> Option<Vec<Component>> {
            computed.get(name).map(|v| css::parse_components(v))
        };
        let Some(resolved) = eval::substitute_vars(&components, &lookup, 0) else {
            return false;
        };
        css::to_css(&resolved)
    } else {
        author.to_string()
    };
    // Any non-zero number (or percentage/length) means the value moves the element.
    let mut number = String::new();
    let mut found = false;
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() || c == '.' {
            number.push(c);
        } else {
            if number.chars().any(|d| d.is_ascii_digit())
                && number.parse::<f64>().is_ok_and(|n| n != 0.0)
            {
                found = true;
            }
            number.clear();
        }
    }
    found
}

/// The end state measured after scrolling the whole page in a real browser
/// (`scripts/tokens/collect-scrolled-state.js`): for every property that differs between load
/// and the end, written over `rest`'s declaration of it (like [`settle_plan`], so a state layer
/// that declares its own value, `:hover { opacity: .5 }`, keeps it), provided the captured
/// computed value is the load value the collector saw (same page, same state). Only changes that
/// show the element are taken: opacity to exactly 1, visibility hidden to visible, display none to
/// something else, offsets and scales back to identity, clip-path to none; mid-animation values
/// and changes that hide it again are not. Returns the plan and how many properties disagreed with
/// the snapshot.
pub fn scrolled_plan(
    rest: &Layer,
    scrolled: &[(String, String, String)],
    computed: &BTreeMap<String, String>,
) -> (Vec<Settle>, usize) {
    let mut out = Vec::new();
    let mut stale = 0;
    for (prop, at_load, at_end) in scrolled {
        let (load, end) = (at_load.trim(), at_end.trim());
        // Only changes that show the element: hiding it again after the visitor has scrolled past
        // (the hero, a pinned step) is not what a page should start in.
        let value = match prop.as_str() {
            "opacity" => match (load.parse::<f64>(), end.parse::<f64>()) {
                (Ok(a), Ok(b)) if a < 1.0 && (b - 1.0).abs() < 1e-6 => "1",
                _ => continue,
            },
            "visibility" if load == "hidden" && end == "visible" => "visible",
            "display" if load == "none" && end != "none" => end,
            "clip-path" if end == "none" && load != "none" => "none",
            "transform" | "translate" | "scale" | "rotate"
                if identity(prop, end) && !identity(prop, load) =>
            {
                "none"
            }
            _ => continue,
        };
        if computed.get(prop).map(|v| v.trim()) != Some(load) {
            stale += 1;
            continue;
        }
        // Nothing to write where no rule declares it (a keyframe or a timeline owns the value).
        let Some(author) = rest.decls.get(prop) else {
            continue;
        };
        out.push(Settle {
            prop: prop.clone(),
            author: author.clone(),
            value: value.to_string(),
        });
    }
    (out, stale)
}

/// One element at one width: at rest and in each forced state.
pub type AtWidth = (Layer, BTreeMap<State, Layer>);

/// What another captured viewport says about the elements of the primary snapshot: for every
/// paired element, its own author layer at that viewport's width, valid for the widths
/// `lo..hi` (the run of width intervals that activate the same rules as the captured width).
#[derive(Debug, Clone)]
pub struct Overlay {
    pub label: String,
    pub width: u32,
    pub lo: u32,
    pub hi: u32,
    /// The elements that only the primary snapshot has: they do not show at these widths.
    pub gone: BTreeSet<usize>,
    /// Primary-snapshot node -> the paired element's layer.
    pub layers: HashMap<usize, Layer>,
    /// The same elements in each forced state and under reduced motion, resolved on the other
    /// capture's own DOM.
    pub states: HashMap<usize, BTreeMap<State, Layer>>,
    /// The same two for the element's other looks.
    pub others: HashMap<usize, Vec<AtWidth>>,
}

impl Overlay {
    /// The element's layer in one of its looks (0 = at rest, in the narrowest container) and one
    /// forced state (`None` = at rest).
    pub fn layer(&self, node: usize, look: usize, state: Option<State>) -> Option<&Layer> {
        let (rest, states) = match look.checked_sub(1) {
            None => (self.layers.get(&node)?, self.states.get(&node)),
            Some(at) => {
                let (rest, states) = self.others.get(&node)?.get(at)?;
                (rest, Some(states))
            }
        };
        Some(
            state
                .and_then(|s| states.and_then(|m| m.get(&s)))
                .unwrap_or(rest),
        )
    }
}

/// A duration (or a list of them) of at most a millisecond: `0s`, `0ms`, `.01ms`, `1e-05s`.
fn instantaneous(v: &str) -> bool {
    let mut any = false;
    for token in v
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
    {
        let seconds = if let Some(ms) = token.strip_suffix("ms") {
            ms.parse::<f64>().map(|n| n / 1000.0)
        } else if let Some(s) = token.strip_suffix('s') {
            s.parse::<f64>()
        } else {
            continue;
        };
        match seconds {
            Ok(n) if n <= 0.001 => any = true,
            _ => return false,
        }
    }
    any
}

/// Does the element look like one a script reveals once (fade/slide in on load or scroll) rather
/// than one hidden until something happens to it (a popover, a hover arrow, an inactive slide)?
/// It is at opacity 0, visible and displayed, does not swallow pointer events, and no rule in
/// the sheets shows it by a hover/focus/open/active/selected toggle (`toggles.other`, which also
/// sees ancestor and sibling states). Evidence that it is a reveal: a once-only reveal rule
/// exists (`.is-revealed`, `[data-revealed]`, `.in-view`), or its own `opacity` is 1 under
/// `prefers-reduced-motion`, or it carries a `reveal` / `in-view` attribute or class token.
/// The end state comes from the reveal rule's declared values, else from the reduced-motion
/// layer; offsets are only cleared when one of them says so.
pub fn reveal_plan(
    attributes: &[(String, String)],
    rest: &Layer,
    states: &BTreeMap<State, &Layer>,
    computed: &BTreeMap<String, String>,
    toggles: &Toggles,
) -> Vec<Settle> {
    let get = |p: &str| computed.get(p).map(|v| v.trim());
    // `0`, `0.0`, `.0`, `0%`: all zero.
    let zero = super::super::cascade::opacity_is_zero;
    let Some(author_opacity) = rest.decls.get("opacity").filter(|v| zero(v)).cloned() else {
        return Vec::new();
    };
    if !get("opacity").is_some_and(zero) {
        return Vec::new();
    }
    let declared = |p: &str, v: &str| rest.decls.get(p).is_some_and(|x| x.trim() == v);
    if get("visibility") == Some("hidden")
        || get("display") == Some("none")
        || declared("visibility", "hidden")
        || declared("display", "none")
        || declared("pointer-events", "none")
        || get("pointer-events") == Some("none")
    {
        return Vec::new();
    }
    // A toggle (hover/focus/open/active, on the element or on an ancestor or sibling) is not a reveal.
    if toggles.other {
        return Vec::new();
    }
    for (state, layer) in states {
        if *state != State::ReducedMotion && layer.decls.get("opacity") != rest.decls.get("opacity")
        {
            return Vec::new();
        }
    }
    const OTHER: &[&str] = &["hover", "focus", "active", "open", "toggle", "select"];
    let named = attributes.iter().any(|(k, v)| {
        let tokens = |t: &str| -> Vec<String> {
            t.to_ascii_lowercase()
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .collect()
        };
        let mut all = tokens(k);
        let kt = tokens(k);
        let animation_attr = kt
            .iter()
            .any(|t| matches!(t.as_str(), "aos" | "animate" | "reveal"));
        if k == "class" || k == "data-state" || animation_attr {
            all.extend(tokens(v));
        }
        if animation_attr && all.iter().any(|t| t == "fade") {
            all.push("reveal".into());
        }
        let hit = all
            .iter()
            .any(|t| matches!(t.as_str(), "reveal" | "inview" | "appear" | "fadein"))
            || all
                .windows(2)
                .any(|w| (w[0] == "in" && w[1] == "view") || (w[0] == "fade" && w[1] == "in"));
        hit && !all.iter().any(|t| OTHER.contains(&t.as_str()))
    });
    let reduced = states.get(&State::ReducedMotion).copied();
    // Shown at once under reduced motion, with the motion the element has switched off: every
    // family of motion declared on it (transition, animation) must be disabled there, and it must
    // have at least one. (Disabling an animation it does not have, or a mere `opacity: 1`, could
    // be any toggled panel.)
    let disables = |l: &Layer, family: &str| {
        l.decls
            .iter()
            .filter(|(k, _)| k.starts_with(family))
            .any(|(_, v)| {
                let v = v.trim();
                v.contains("none") || instantaneous(v)
            })
    };
    let declared_families: Vec<&str> = ["transition", "animation"]
        .into_iter()
        .filter(|f| rest.decls.keys().any(|k| k.starts_with(f)))
        .collect();
    let shown_when_reduced = reduced.is_some_and(|l| {
        l.decls.get("opacity").map(|v| v.trim()) == Some("1")
            && !declared_families.is_empty()
            && declared_families.iter().all(|f| disables(l, f))
    });
    if !(toggles.reveal || named || shown_when_reduced) {
        return Vec::new();
    }
    let end_of = |prop: &str| -> Option<String> {
        toggles
            .end
            .get(prop)
            .cloned()
            .or_else(|| reduced.and_then(|l| l.decls.get(prop).cloned()))
    };
    let mut out = vec![Settle {
        prop: "opacity".into(),
        author: author_opacity,
        value: end_of("opacity")
            .filter(|v| !super::super::cascade::opacity_is_zero(v))
            .unwrap_or_else(|| "1".into()),
    }];
    for prop in ["translate", "transform", "scale", "rotate"] {
        if let (Some(author), Some(end)) = (rest.decls.get(prop), end_of(prop))
            && author.trim() != end.trim()
        {
            out.push(Settle {
                prop: prop.into(),
                author: author.clone(),
                value: end,
            });
        }
    }
    out
}

/// Which rules behind an undecidable condition (a container's height, `:lang()`) applied in the
/// capture: those whose value the element has while the decided declaration says another. A size
/// is captured as the length it came to, which `25%`, `auto` or `1fr` cannot be compared with; of
/// these a rule applied when the box has a size although it is 0 without the rule.
pub fn undecided_plan(
    at_capture: &Layer,
    computed: &BTreeMap<String, String>,
    metrics: &Metrics,
) -> Vec<Settle> {
    let lookup = |name: &str| computed.get(name).map(|v| css::parse_components(v));
    // The two ways a signature writes one length.
    let length = |s: &str| -> Option<f64> {
        let px = s.strip_prefix("g:px:");
        px.or_else(|| s.strip_prefix("c:")?.strip_suffix("px"))?
            .parse()
            .ok()
    };
    let mut out: Vec<Settle> = Vec::new();
    for (prop, value) in &at_capture.undecided {
        let (Some(author), Some(has)) = (at_capture.decls.get(prop), computed.get(prop)) else {
            continue;
        };
        let of = |text: &str| {
            let value = eval::substitute_vars(&css::parse_components(text), &lookup, 0)?;
            Some(signature(prop, &value, metrics))
        };
        let (Some(decided), Some(said), Some(has)) = (of(author), of(value), of(has)) else {
            continue;
        };
        let nothing = length(&decided) == Some(0.0) || matches!(&*decided, "g:0fr" | "g:0%");
        let opened = nothing && length(&has).is_some_and(|l| l > 0.0) && length(&said).is_none();
        if decided != has && (said == has || opened) {
            out.push(Settle {
                prop: prop.clone(),
                author: author.clone(),
                value: value.clone(),
            });
        }
    }
    out
}

impl Layer {
    /// The same element where it does not show.
    pub fn hide(&mut self) {
        self.declare(&[("display".to_owned(), "none".to_owned())]);
    }

    /// Take the values of [`undecided_plan`] where the same rule is in play over the same
    /// declaration.
    pub fn apply_undecided(&mut self, plan: &[Settle]) {
        for s in plan {
            let said = |(prop, value): &(String, String)| *prop == s.prop && *value == s.value;
            if self.undecided.iter().any(said) && self.decls.get(&s.prop) == Some(&s.author) {
                self.decls.insert(s.prop.clone(), s.value.clone());
            }
        }
    }

    /// Replace the declarations a [`Settle`] names, where they still carry the author value;
    /// `revert` takes the declaration away.
    pub fn apply_settle(&mut self, plan: &[Settle]) {
        for s in plan {
            if self.decls.get(&s.prop).is_some_and(|d| *d == s.author) {
                if s.value == REVERT {
                    self.decls.remove(&s.prop);
                    self.order.retain(|p| *p != s.prop);
                    self.conflicts.retain(|(a, b)| *a != s.prop && *b != s.prop);
                } else {
                    self.decls.insert(s.prop.clone(), s.value.clone());
                }
                self.settled.push(s.prop.clone());
            }
        }
    }

    /// This layer with what is different between two others.
    pub fn changed_as(&self, from: &Layer, to: &Layer) -> Layer {
        let mut out = self.clone();
        let same = |p: &String, other: &Layer| other.decls.get(p) == from.decls.get(p);
        let gone = |p: &String| !to.decls.contains_key(p) && from.decls.contains_key(p);
        let gone: Vec<String> = (out.decls.keys())
            .filter(|p| gone(p) && same(p, &out))
            .cloned()
            .collect();
        out.decls.retain(|p, _| !gone.contains(p));
        let changed: Vec<&String> = to.order.iter().filter(|p| !same(p, to)).collect();
        out.order
            .retain(|p| !gone.contains(p) && !changed.contains(&p));
        for prop in changed {
            out.decls.insert(prop.clone(), to.decls[prop].clone());
            out.order.push(prop.clone());
        }
        let pairs = out.order.iter().enumerate();
        let pairs = pairs.flat_map(|(i, a)| out.order[i + 1..].iter().map(move |b| (a, b)));
        out.conflicts = pairs
            .filter(|(a, b)| a != b && overlaps(a, b))
            .map(|(a, b)| (a.clone(), b.clone()))
            .collect();
        out
    }

    /// `revert` where there is nothing to take back is no declaration at all (`all: revert` comes
    /// as one for every property there is).
    fn drop_reverts(&mut self) {
        let idle: BTreeSet<String> = (self.order.iter().enumerate())
            .filter(|(_, p)| self.decls.get(*p).is_some_and(|v| v == REVERT))
            .filter(|(i, p)| {
                let mut weaker = self.order[..*i].iter();
                !weaker.any(|q| overlaps(q, p) && self.decls.get(q).is_some_and(|v| v != REVERT))
            })
            .map(|(_, p)| p.clone())
            .collect();
        if !idle.is_empty() {
            self.decls.retain(|p, _| !idle.contains(p));
            self.order.retain(|p| !idle.contains(p));
            self.conflicts
                .retain(|(a, b)| !idle.contains(a) && !idle.contains(b));
        }
    }

    /// Write declarations over what the layer says.
    pub fn declare(&mut self, decls: &[(String, String)]) {
        const AXES: [&str; 2] = ["overflow-x", "overflow-y"];
        for (prop, value) in decls {
            let mut gone = vec![prop.as_str()];
            if prop == "overflow" {
                gone.extend(AXES);
            } else if AXES.contains(&prop.as_str())
                && let Some(both) = self.decls.get("overflow").cloned()
            {
                gone.push("overflow");
                let mut values = both.split_whitespace();
                let x = values.next().unwrap_or_default().to_string();
                let y = values.next().map_or(x.clone(), str::to_string);
                for (axis, value) in AXES.into_iter().zip([x, y]) {
                    self.decls.insert(axis.into(), value);
                    self.order.push(axis.into());
                }
            }
            let gone = |p: &String| gone.contains(&p.as_str());
            self.decls.retain(|p, _| !gone(p));
            self.order.retain(|p| !gone(p));
            self.conflicts.retain(|(a, b)| !gone(a) && !gone(b));
            self.decls.insert(prop.clone(), value.clone());
            self.order.push(prop.clone());
            self.settled.push(prop.clone());
        }
    }
}

const EXPANDED: &[&str] = &[
    "margin",
    "padding",
    "inset",
    "gap",
    "border-radius",
    "border-width",
    "border-style",
    "border-color",
];

fn four(parts: &[String]) -> Option<[String; 4]> {
    Some(match parts.len() {
        1 => [
            parts[0].clone(),
            parts[0].clone(),
            parts[0].clone(),
            parts[0].clone(),
        ],
        2 => [
            parts[0].clone(),
            parts[1].clone(),
            parts[0].clone(),
            parts[1].clone(),
        ],
        3 => [
            parts[0].clone(),
            parts[1].clone(),
            parts[2].clone(),
            parts[1].clone(),
        ],
        4 => [
            parts[0].clone(),
            parts[1].clone(),
            parts[2].clone(),
            parts[3].clone(),
        ],
        _ => return None,
    })
}

/// Expand a box shorthand into longhands, or `None` to keep it as written. A bare `var()`
/// could hold several values, so it blocks the expansion (`calc(var(--spacing) * 4)` does not,
/// nor does the one length that is multiplied there).
pub fn expand_box(name: &str, value: &[Component]) -> Option<Vec<(String, String)>> {
    if !EXPANDED.contains(&name) {
        return None;
    }
    let trimmed = css::trim(value);
    let several = |c: &Component| match c {
        Component::Func(f, inner) if f == "var" => css::to_css(&css::trim(inner)) != "--spacing",
        Component::Func(f, _) => matches!(f.as_str(), "env" | "attr"),
        _ => false,
    };
    if trimmed.iter().any(several) {
        return None;
    }
    if trimmed
        .iter()
        .any(|c| matches!(c, Component::Tok(Tok::Delim('/'))))
    {
        return None;
    }
    let parts: Vec<String> = trimmed
        .iter()
        .filter(|c| !c.is_whitespace())
        .map(|c| css::to_css(std::slice::from_ref(c)))
        .collect();
    let sides = ["top", "right", "bottom", "left"];
    Some(match name {
        "margin" | "padding" => {
            let v = four(&parts)?;
            sides
                .iter()
                .zip(v)
                .map(|(s, v)| (format!("{name}-{s}"), v))
                .collect()
        }
        "inset" => {
            let v = four(&parts)?;
            sides
                .iter()
                .zip(v)
                .map(|(s, v)| ((*s).to_string(), v))
                .collect()
        }
        "border-width" | "border-style" | "border-color" => {
            let kind = &name["border-".len()..];
            let v = four(&parts)?;
            sides
                .iter()
                .zip(v)
                .map(|(s, v)| (format!("border-{s}-{kind}"), v))
                .collect()
        }
        "border-radius" => {
            let v = four(&parts)?;
            ["top-left", "top-right", "bottom-right", "bottom-left"]
                .iter()
                .zip(v)
                .map(|(c, v)| (format!("border-{c}-radius"), v))
                .collect()
        }
        "gap" => match parts.len() {
            1 => vec![
                ("row-gap".into(), parts[0].clone()),
                ("column-gap".into(), parts[0].clone()),
            ],
            2 => vec![
                ("row-gap".into(), parts[0].clone()),
                ("column-gap".into(), parts[1].clone()),
            ],
            _ => return None,
        },
        _ => return None,
    })
}

fn value_text(w: &Winner) -> String {
    css::to_css(&css::trim(&w.value))
}

/// Resolve one element in one environment into a [`Layer`]. `recover` is the element's
/// captured computed style: Chrome serializes a shorthand containing `var()` as longhands with
/// *empty* values, so the real value is gone from the stylesheet text; where the capture has the
/// computed value of such a longhand it is used instead (frozen at the captured value).
pub fn layer_of<D: Dom + ?Sized>(
    cascade: &Cascade,
    dom: &D,
    node: usize,
    recover: Option<&BTreeMap<String, String>>,
) -> Layer {
    layer_for(cascade, dom, node, None, recover)
}

/// Like [`layer_of`] for a pseudo-element (`before`, `after`) of the element.
pub fn layer_for<D: Dom + ?Sized>(
    cascade: &Cascade,
    dom: &D,
    node: usize,
    pseudo: Option<&str>,
    recover: Option<&BTreeMap<String, String>>,
) -> Layer {
    let resolved = cascade.resolve(dom, node, pseudo);
    let mut layer = Layer {
        uncertain: resolved.uncertain.clone(),
        ..Default::default()
    };
    for (name, value) in &resolved.undecided {
        let text = || vec![(name.clone(), css::to_css(&css::trim(value)))];
        layer
            .undecided
            .extend(expand_box(name, value).unwrap_or_else(text));
    }
    let mut ordered: Vec<(&String, &Winner)> = resolved.winners.iter().collect();
    ordered.sort_by(|a, b| winner_cmp(a.1, b.1).then(a.0.cmp(b.0)));
    for (i, (a, _)) in ordered.iter().enumerate() {
        for (b, _) in &ordered[i + 1..] {
            if overlaps(a, b) && a != b {
                layer.conflicts.push(((*a).clone(), (*b).clone()));
            }
        }
    }
    for (name, w) in ordered {
        let mut text = value_text(w);
        let mut value = w.value.clone();
        if text.is_empty() && !name.starts_with("--") {
            match recover
                .and_then(|c| c.get(name.as_str()))
                .filter(|v| !v.trim().is_empty())
            {
                Some(v) => {
                    text = v.trim().to_string();
                    value = css::parse_components(&text);
                    layer.recovered.push(name.clone());
                }
                None => {
                    layer.empty.push(name.clone());
                    continue;
                }
            }
        }
        if w.important {
            layer.important += 1;
        }
        match expand_box(name, &value) {
            Some(list) => {
                for (prop, value) in list {
                    if w.important {
                        layer.forced.insert(prop.clone());
                    }
                    layer.order.push(prop.clone());
                    layer.decls.insert(prop, value);
                }
            }
            None => {
                if w.important {
                    layer.forced.insert(name.clone());
                }
                layer.order.push(name.clone());
                layer.decls.insert(name.clone(), text);
            }
        }
    }
    layer.drop_reverts();
    layer
}

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

fn side_set(suffix: &str) -> Vec<&'static str> {
    // Logical sides are mapped to both physical ones of their axis: writing mode and direction
    // are not known, and over-approximating an overlap only costs a plain-CSS recipe.
    match suffix {
        "" => SIDES.to_vec(),
        "-top" => vec!["top"],
        "-right" => vec!["right"],
        "-bottom" => vec!["bottom"],
        "-left" => vec!["left"],
        s if s.starts_with("-inline") => vec!["left", "right"],
        s if s.starts_with("-block") => vec!["top", "bottom"],
        _ => SIDES.to_vec(),
    }
}

/// Atomic longhands a property writes (shorthands, logical aliases and axis aliases expanded).
/// Two properties conflict when their atom sets intersect.
pub fn atoms(prop: &str) -> BTreeSet<String> {
    let prop = match prop.strip_prefix("-webkit-") {
        Some(rest) if rest.starts_with("mask") => rest,
        _ => prop,
    };
    let mut out: BTreeSet<String> = BTreeSet::new();
    let mut add = |s: String| {
        out.insert(s);
    };
    let kinds = ["width", "style", "color"];
    match prop {
        "margin" | "padding" | "scroll-margin" | "scroll-padding" => {
            SIDES.iter().for_each(|s| add(format!("{prop}-{s}")))
        }
        p if ["margin", "padding", "scroll-margin", "scroll-padding"]
            .iter()
            .any(|b| p.starts_with(&format!("{b}-"))) =>
        {
            let base = ["scroll-margin", "scroll-padding", "margin", "padding"]
                .iter()
                .find(|b| p.starts_with(&format!("{b}-")))
                .copied()
                .unwrap_or("margin");
            for s in side_set(&p[base.len()..]) {
                add(format!("{base}-{s}"));
            }
        }
        "inset" => SIDES.iter().for_each(|s| add((*s).to_string())),
        "top" | "right" | "bottom" | "left" => add(prop.to_string()),
        p if p.starts_with("inset-") => side_set(&p["inset".len()..])
            .into_iter()
            .for_each(|s| add(s.to_string())),
        "border" => {
            for s in SIDES {
                for k in kinds {
                    add(format!("border-{s}-{k}"));
                }
            }
            for k in ["source", "slice", "width", "outset", "repeat"] {
                add(format!("border-image-{k}"));
            }
        }
        "border-image" => {
            for k in ["source", "slice", "width", "outset", "repeat"] {
                add(format!("border-image-{k}"));
            }
        }
        "border-radius" => {
            for c in ["top-left", "top-right", "bottom-right", "bottom-left"] {
                add(format!("border-{c}-radius"));
            }
        }
        "border-top-left-radius"
        | "border-top-right-radius"
        | "border-bottom-right-radius"
        | "border-bottom-left-radius" => add(prop.to_string()),
        // Logical corners (`border-start-end-radius`): any physical corner, writing mode unknown.
        p if p.starts_with("border-") && p.ends_with("-radius") => {
            for c in ["top-left", "top-right", "bottom-right", "bottom-left"] {
                add(format!("border-{c}-radius"));
            }
        }
        p if p.starts_with("border-") => {
            // border-width|style|color, border-<side>, border-<side>-<kind>, border-block|inline[-...]
            let rest = &p["border-".len()..];
            let (sides, kind): (Vec<&str>, Option<&str>) = if let Some(k) =
                kinds.iter().find(|k| rest == **k)
            {
                (SIDES.to_vec(), Some(*k))
            } else if let Some(side) = SIDES.iter().find(|s| rest == **s) {
                (vec![*side], None)
            } else if let Some(side) = SIDES.iter().find(|s| rest.starts_with(&format!("{s}-"))) {
                (
                    vec![*side],
                    kinds
                        .iter()
                        .find(|k| rest.ends_with(&format!("-{k}")))
                        .copied(),
                )
            } else if rest.starts_with("block") || rest.starts_with("inline") {
                let axis = if rest.starts_with("block") {
                    vec!["top", "bottom"]
                } else {
                    vec!["left", "right"]
                };
                (
                    axis,
                    kinds
                        .iter()
                        .find(|k| rest.ends_with(&format!("-{k}")))
                        .copied(),
                )
            } else {
                (Vec::new(), None)
            };
            if sides.is_empty() {
                add(prop.to_string());
            } else {
                for s in sides {
                    for k in kinds {
                        if kind.is_none_or(|x| x == k) {
                            add(format!("border-{s}-{k}"));
                        }
                    }
                }
            }
        }
        "font-variant" => {
            for k in [
                "caps",
                "ligatures",
                "numeric",
                "east-asian",
                "alternates",
                "position",
                "emoji",
            ] {
                add(format!("font-variant-{k}"));
            }
        }
        "text-wrap" => {
            add("text-wrap-mode".into());
            add("text-wrap-style".into());
        }
        "white-space" => {
            add("white-space-collapse".into());
            add("text-wrap-mode".into());
        }
        "place-items" => {
            add("align-items".into());
            add("justify-items".into());
        }
        "place-self" => {
            add("align-self".into());
            add("justify-self".into());
        }
        "place-content" => {
            add("align-content".into());
            add("justify-content".into());
        }
        "gap" | "grid-gap" => {
            add("row-gap".into());
            add("column-gap".into());
        }
        "grid-row-gap" => add("row-gap".into()),
        "grid-column-gap" => add("column-gap".into()),
        "inline-size" | "block-size" => {
            add("width".into());
            add("height".into());
        }
        "min-inline-size" | "min-block-size" => {
            add("min-width".into());
            add("min-height".into());
        }
        "max-inline-size" | "max-block-size" => {
            add("max-width".into());
            add("max-height".into());
        }
        "overscroll-behavior" => {
            add("overscroll-behavior-x".into());
            add("overscroll-behavior-y".into());
        }
        _ => {
            let opaque = eval::opaque_of(prop);
            if opaque.is_empty() {
                add(prop.to_string());
            } else {
                opaque.into_iter().for_each(|x| add(x.to_string()));
            }
        }
    }
    out
}

/// Do two properties write to the same longhand? `all` overlaps everything.
pub fn overlaps(a: &str, b: &str) -> bool {
    if a == b || a == "all" || b == "all" {
        return true;
    }
    // A custom property is its own longhand.
    if a.starts_with("--") || b.starts_with("--") {
        return false;
    }
    // Every layer asks this about each pair of its declarations, and the names repeat.
    thread_local! {
        static KNOWN: RefCell<HashMap<String, HashMap<String, bool>>> = RefCell::default();
    }
    KNOWN.with_borrow_mut(|known| {
        if let Some(answer) = known.get(a).and_then(|of| of.get(b)) {
            return *answer;
        }
        let answer =
            prefixed_family(a, b) || prefixed_family(b, a) || !atoms(a).is_disjoint(&atoms(b));
        known
            .entry(a.to_owned())
            .or_default()
            .insert(b.to_owned(), answer);
        answer
    })
}

/// `b` is spelled `a-…`: in CSS that nearly always means `a` is a shorthand of (or resets) `b`
/// (`background`/`background-position`, `font`/`font-variant-numeric`, `grid-row`/`grid-row-start`,
/// `container`/`container-type`, `column-rule`/`column-rule-color`). Tailwind orders arbitrary
/// properties by its own table, so such a pair must keep the author's order in plain CSS.
/// Over-approximating (`outline`/`outline-offset`) only costs a plain-CSS recipe.
fn prefixed_family(a: &str, b: &str) -> bool {
    let strip = |n: &str| {
        n.trim_start_matches("-webkit-")
            .trim_start_matches("-moz-")
            .to_string()
    };
    let (a, b) = (strip(a), strip(b));
    // Properties that only begin alike.
    const APART: &[(&str, &[&str])] = &[
        (
            "border",
            &[
                "radius",
                "spacing",
                "collapse",
                "top-left",
                "top-right",
                "bottom-left",
                "bottom-right",
            ],
        ),
        ("outline", &["offset"]),
        ("stroke", &[""]),
        ("fill", &[""]),
        ("color", &[""]),
        ("transform", &["origin", "style", "box"]),
        ("perspective", &["origin"]),
        ("overflow", &["wrap", "anchor", "clip-margin"]),
        ("clip", &["path", "rule"]),
        ("content", &["visibility"]),
        ("position", &[""]),
        ("text-align", &["last"]),
        ("scroll-behavior", &[""]),
        ("column", &["count", "width", "gap", "fill", "span", "rule"]),
        ("mask", &["type"]),
        ("animation", &["timeline", "range", "composition"]),
        ("zoom", &[""]),
    ];
    let mut apart = APART.iter().filter(|(of, _)| *of == a);
    if apart.any(|(of, rests)| {
        let rest = b.get(of.len() + 1..).unwrap_or_default();
        rests.iter().any(|r| rest.starts_with(r))
    }) {
        return false;
    }
    !a.starts_with("--")
        && b.len() > a.len()
        && b.starts_with(a.as_str())
        && b.as_bytes()[a.len()] == b'-'
}

/// The widths of the page that a class is for: from `min` on, up to but without `max`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Widths {
    pub min: Option<u32>,
    pub max: Option<u32>,
}

impl Widths {
    /// The intervals `from..to` of those that start at `bounds`.
    pub fn of(bounds: &[u32], from: usize, to: usize) -> Widths {
        Widths {
            min: (from > 0).then(|| bounds[from]),
            max: bounds.get(to).copied(),
        }
    }

    pub fn hold(self, width: u32) -> bool {
        self.min.is_none_or(|min| min <= width) && self.max.is_none_or(|max| width < max)
    }

    /// As Tailwind's variants: `min-[600px]:max-[900px]:`.
    pub fn variants(self) -> String {
        let min = self.min.map(|w| format!("min-[{w}px]:"));
        let max = self.max.map(|w| format!("max-[{w}px]:"));
        min.into_iter().chain(max).collect()
    }

    /// As the condition of an `@media`.
    pub fn media(self) -> Option<String> {
        let min = self.min.map(|w| format!("(width >= {w}px)"));
        let max = self.max.map(|w| format!("(width < {w}px)"));
        let both: Vec<String> = min.into_iter().chain(max).collect();
        (!both.is_empty()).then(|| both.join(" and "))
    }
}

/// One class-to-be: where it applies and what it declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub widths: Widths,
    pub state: Option<State>,
    /// The size of its container and the state of the control it belongs to (`data-open:`).
    pub when: When,
    pub prop: String,
    /// `None` = the author declaration is absent here (rendered as `revert`).
    pub value: Option<String>,
}

pub const REVERT: &str = "revert";

/// Everything the layer analysis learned about one element.
#[derive(Debug, Default, Clone)]
pub struct ElementLayers {
    pub placed: Vec<Placed>,
    /// Elements whose placed declarations cannot be ordered unambiguously by utilities.
    pub overlapping: Vec<(String, String)>,
    pub important: usize,
}

/// Compute the placements from the per-interval, per-state layers: mobile-first at rest, and in
/// each state what differs from that, at the widths where it does.
///
/// `rest[i]` is the layer at interval `i` (lower bound `bounds[i]`, `bounds[0] == 0`);
/// `states[s][i]` the layer with state `s` forced.
///
/// `floor` is what the element has without any class ([`super::base`]).
pub fn place(
    bounds: &[u32],
    floor: &Floor,
    rest: &[Layer],
    states: &BTreeMap<State, Vec<Layer>>,
) -> ElementLayers {
    let mut out = ElementLayers::default();
    // Rest chain.
    for (i, layer) in rest.iter().enumerate() {
        out.important = out.important.max(layer.important);
        let min = Widths {
            min: (i > 0).then(|| bounds[i]),
            max: None,
        };
        let needed = missing(
            layer,
            &out.placed,
            bounds[i],
            &[],
            When::ALWAYS,
            floor.at(i, None),
        );
        let added = needed.into_iter().map(|(prop, value)| Placed {
            widths: min,
            state: None,
            when: When::default(),
            prop,
            value,
        });
        let added: Vec<Placed> = added.collect();
        out.overlapping.extend(taken_from(layer, &added));
        out.placed.extend(added);
        let found = clashes(
            layer,
            &out.placed,
            bounds[i],
            &[],
            When::ALWAYS,
            floor.at(i, None),
        );
        out.overlapping.extend(found);
    }
    for state in State::ALL {
        if let Some(layers) = states.get(&state) {
            place_state(bounds, &mut out, Some(state), When::ALWAYS, layers, floor);
        }
    }
    // Declarations in one variant may not overlap: utilities in the same media/state have no
    // reliable relative order.
    for (i, a) in out.placed.iter().enumerate() {
        for b in &out.placed[i + 1..] {
            if a.widths == b.widths && a.state == b.state && overlaps(&a.prop, &b.prop) {
                out.overlapping.push((a.prop.clone(), b.prop.clone()));
            }
        }
    }
    out
}

/// Place of one variant in Tailwind's output (a later one wins at equal specificity), as
/// observed on 4.3.5: `not-*`, `group-not-*`, `group-open`, `group-has-*`, `group-data-*`, `open`,
/// the pointer and focus states, `has-*`, `data-*`, `motion-reduce`, then the widths: `max-*`
/// descending, `min-*` ascending, and last those of the container.
pub fn variant_ranks(widths: Widths, state: Option<State>, when: &When) -> Vec<u32> {
    const MAX: u32 = 1 << 30;
    let mut out = Vec::new();
    if let Some(within) = &when.within {
        out.push(2 * MAX + within.min);
    }
    if let Some(w) = widths.min {
        out.push(MAX + w);
    }
    if let Some(w) = widths.max {
        out.push(MAX.saturating_sub(w));
    }
    if let Some(s) = state {
        out.push(match s {
            State::FocusWithin => 14,
            State::Hover => 15,
            State::Focus => 16,
            State::FocusVisible => 17,
            State::Active => 18,
            State::ReducedMotion => 30,
        });
    }
    if let Some(g) = &when.gate {
        // Both `has-open` and `group-has-open` stand before those that ask for a `data-*`, and
        // `has-[…]` after them.
        out.push(match (&g.group, g.has, g.attr.as_str()) {
            (Some(_), true, _) if g.of.is_some() => 5,
            (None, true, _) if g.of.is_some() => 22,
            (Some(_), false, "open") => 2,
            (Some(_), true, "open") => 3,
            (Some(_), true, _) => 4,
            (Some(_), false, _) => 6,
            (None, false, "open") => 7,
            (None, true, "open") => 20,
            (None, true, _) => 21,
            (None, false, _) => 25,
        });
        out.extend(g.unless.iter().map(|own| u32::from(own.group.is_some())));
    }
    // Utilities are compared by their last variant first, then the one before it.
    out.sort_unstable_by(|a, b| b.cmp(a));
    out
}

/// How many conditions raise the specificity of a rule above the class alone: a pointer or focus
/// state adds one and so does what a gate asks for; widths and reduced motion add nothing.
fn conditions(state: Option<State>, when: &When) -> u32 {
    let state = u32::from(state.is_some_and(|s| s != State::ReducedMotion));
    state + when.conditions()
}

/// The states that hold while `state` is forced: `:focus-visible` implies `:focus`.
pub fn implied(state: Option<State>) -> Vec<State> {
    std::iter::successors(state, |s| s.parent()).collect()
}

/// What the placements give an element at one width, in one state and one look: the winner of each
/// property by specificity, then by Tailwind's order. `None` = reverted. Placements of other
/// gates are left out.
fn in_force<'p>(
    placed: impl IntoIterator<Item = &'p Placed>,
    width: u32,
    states: &[State],
    look: &When,
) -> BTreeMap<&'p str, &'p Option<String>> {
    type Precedence = (u32, Vec<u32>);
    let mut best: BTreeMap<&str, (Precedence, &Option<String>)> = BTreeMap::new();
    for p in placed {
        if !p.widths.hold(width)
            || p.state.is_some_and(|s| !states.contains(&s))
            || !p.when.applies(look)
        {
            continue;
        }
        let key = (
            conditions(p.state, &p.when),
            variant_ranks(p.widths, p.state, &p.when),
        );
        match best.get(p.prop.as_str()) {
            Some((current, _)) if *current > key => {}
            _ => {
                best.insert(&p.prop, (key, &p.value));
            }
        }
    }
    best.into_iter().map(|(p, (_, v))| (p, v)).collect()
}

/// Add what an element needs in another look to its placements: wherever the utilities already
/// there do not give that layer, one that does under its conditions. The looks come from the
/// narrowest container to the widest, first without a gate and then behind each. A combination of
/// two gates is not resolved: their looks add up.
pub fn place_look(
    bounds: &[u32],
    out: &mut ElementLayers,
    look: &When,
    floor: &Floor,
    rest: &[Layer],
    states: &BTreeMap<State, Vec<Layer>>,
) {
    place_state(bounds, out, None, look, rest, floor);
    for state in State::ALL {
        if let Some(layers) = states.get(&state) {
            place_state(bounds, out, Some(state), look, layers, floor);
        }
    }
}

/// Add what an element needs in one state of one look to its placements, for the widths
/// at which it does: one that says again what the element looks like without the gate would win
/// over the look behind another gate. From narrow to wide, a value holds until the next one.
fn place_state(
    bounds: &[u32],
    out: &mut ElementLayers,
    state: Option<State>,
    look: &When,
    layers: &[Layer],
    floor: &Floor,
) {
    let holding = implied(state);
    // By interval, what is missing or too much (`None`) without the placements added here.
    let needed: Vec<BTreeMap<String, Option<String>>> = (bounds.iter().zip(layers).enumerate())
        .map(|(i, (&width, layer))| {
            let floor = floor.at(i, state);
            missing(layer, &out.placed, width, &holding, look, floor)
        })
        .collect();
    // A value that an interval has anyway may as well go on through it.
    let goes_on = |i: usize, prop: &str, value: &Option<String>| {
        needed[i].contains_key(prop) || layers[i].decls.get(prop) == value.as_ref()
    };
    let mut added: Vec<Placed> = Vec::new();
    // The value a property has from an interval before, and where that ends.
    let mut carried: BTreeMap<&str, (&Option<String>, usize)> = BTreeMap::new();
    for (i, layer) in layers.iter().enumerate() {
        carried.retain(|_, (_, end)| *end > i);
        let mut now: Vec<Placed> = Vec::new();
        for (prop, value) in &needed[i] {
            let end = match carried.get(prop.as_str()) {
                Some((_, end)) => *end,
                None => {
                    let mut last = value;
                    let mut end = i + 1;
                    while end < layers.len() && goes_on(end, prop, last) {
                        last = needed[end].get(prop).unwrap_or(last);
                        end += 1;
                    }
                    end
                }
            };
            let there = carried
                .insert(prop, (value, end))
                .is_some_and(|(v, _)| v == value);
            let wins = |with: Option<&Placed>| {
                let all = out.placed.iter().chain(&added).chain(with);
                let all = all.filter(|p| p.prop == *prop);
                in_force(all, bounds[i], &holding, look).get(prop.as_str()) == Some(&value)
            };
            if there && wins(None) {
                continue;
            }
            let until = |end: usize| Placed {
                widths: Widths::of(bounds, i, end),
                state,
                when: look.clone(),
                prop: prop.clone(),
                value: value.clone(),
            };
            // Reduced motion adds no condition to what it builds on, `:focus-visible` none to
            // `:focus`: a class of theirs that has a `max-*` as well would win over this one.
            let whole = until(end);
            now.push(
                match holding.len() > 1 || state == Some(State::ReducedMotion) {
                    true if !wins(Some(&whole)) => until(i + 1),
                    _ => whole,
                },
            );
        }
        out.overlapping.extend(taken_from(layer, &now));
        added.extend(now);
        let floor = floor.at(i, state);
        let all = || out.placed.iter().chain(&added);
        let found = clashes(layer, all(), bounds[i], &holding, look, floor);
        out.overlapping.extend(found);
    }
    out.placed.extend(added);
}

/// What a layer declares that neither the placements nor the base layer give, and what they give
/// that it does not declare (`None`). An `!important` declaration of the base layer is beyond
/// what a class can change, and such a rule is only carried over when no element needs that.
fn missing<'p>(
    layer: &Layer,
    placed: impl IntoIterator<Item = &'p Placed>,
    width: u32,
    states: &[State],
    look: &When,
    floor: Option<&Layer>,
) -> BTreeMap<String, Option<String>> {
    let applied = in_force(placed, width, states, look);
    let given = |prop: &str| floor.and_then(|f| f.decls.get(prop));
    let free = |prop: &str| floor.is_none_or(|f| !f.forced.contains(prop));
    let now = |prop: &str| match applied.get(prop) {
        Some(value) => value.as_ref(),
        None => given(prop),
    };
    let wanted = (layer.decls.iter())
        .filter(|(prop, value)| now(prop) != Some(value) && free(prop))
        .map(|(prop, value)| (prop.clone(), Some(value.clone())));
    let present = (applied.iter())
        .filter(|(_, value)| value.is_some())
        .map(|(prop, _)| *prop);
    let of_floor = (floor.iter().flat_map(|f| f.decls.keys()))
        .map(String::as_str)
        .filter(|prop| !applied.contains_key(prop));
    let extra = present
        .chain(of_floor)
        .filter(|prop| !layer.decls.contains_key(*prop) && free(prop))
        .map(|prop| (prop.to_string(), None));
    wanted.chain(extra).collect()
}

/// Declarations taken back (`revert`) that write to the same longhand as one that stays: only
/// plain CSS can say the second one again after the first.
fn taken_from(layer: &Layer, added: &[Placed]) -> Vec<(String, String)> {
    let back = added.iter().filter(|a| a.value.is_none());
    back.flat_map(|a| {
        let hit = (layer.decls.keys()).filter(|q| **q != a.prop && overlaps(&a.prop, q));
        hit.map(|q| (a.prop.clone(), q.clone()))
    })
    .collect()
}

/// Declarations of a layer that write to the same longhand and whose order the classes do not
/// say. The base layer comes before every class, so a declaration it gives may be the weaker one.
fn clashes<'p>(
    layer: &Layer,
    placed: impl IntoIterator<Item = &'p Placed>,
    width: u32,
    states: &[State],
    look: &When,
    floor: Option<&Layer>,
) -> Vec<(String, String)> {
    if layer.conflicts.is_empty() {
        return Vec::new();
    }
    let applied = in_force(placed, width, states, look);
    let in_class = |prop: &String| applied.get(prop.as_str()).is_some_and(|v| v.is_some());
    let place = |prop: &String| floor?.order.iter().position(|p| p == prop);
    let forced = |prop: &String| floor.is_some_and(|f| f.forced.contains(prop));
    let clash = |(a, b): &&(String, String)| match (in_class(a), in_class(b)) {
        _ if forced(b) => false,
        (false, true) => false,
        (false, false) => place(a) > place(b),
        (true, _) => true,
    };
    layer.conflicts.iter().filter(clash).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::super::switches::Gate;
    use super::*;

    fn layer(pairs: &[(&str, &str)]) -> Layer {
        Layer {
            decls: pairs
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn mobile_first_deltas_only_record_changes_and_removals() {
        let rest = vec![
            layer(&[("display", "none"), ("padding-top", "4px")]),
            layer(&[("padding-top", "8px")]),
            layer(&[("padding-top", "8px")]),
        ];
        let placed = place(&[0, 600, 900], &Floor::default(), &rest, &BTreeMap::new()).placed;
        let find = |min: Option<u32>, prop: &str| {
            placed
                .iter()
                .find(|p| p.widths.min == min && p.prop == prop)
                .cloned()
        };
        assert_eq!(
            find(None, "display").unwrap().value.as_deref(),
            Some("none")
        );
        assert_eq!(
            find(Some(600), "padding-top").unwrap().value.as_deref(),
            Some("8px")
        );
        assert_eq!(
            find(Some(600), "display").unwrap().value,
            None,
            "removal becomes revert"
        );
        assert!(
            find(Some(900), "padding-top").is_none(),
            "unchanged intervals add nothing"
        );
    }

    /// `max-[900px]:hover: color: green`.
    fn written<'p>(placed: impl IntoIterator<Item = &'p Placed>) -> Vec<String> {
        let one = |p: &Placed| {
            let gate = p.when.gate.as_ref().map(Gate::variant);
            let state = p.state.map(|s| s.variant().to_string());
            let mut out = p.widths.variants();
            for variant in gate.into_iter().chain(state) {
                out.push_str(&format!("{variant}:"));
            }
            let value = p.value.as_deref().unwrap_or(REVERT);
            format!("{out} {}: {value}", p.prop)
        };
        placed.into_iter().map(one).collect()
    }

    /// A state is written for the widths at which it differs from the look at rest, and never as
    /// what the element looks like anyway.
    #[test]
    fn a_state_is_written_where_it_differs() {
        let bounds = [0, 600, 900, 1200];
        let colors = |all: [&str; 4]| all.map(|c| layer(&[("color", c)])).to_vec();
        let rest = colors(["red", "red", "blue", "white"]);
        let hover = |all: [&str; 4]| {
            let states = BTreeMap::from([(State::Hover, colors(all))]);
            let placed = place(&bounds, &Floor::default(), &rest, &states).placed;
            written(placed.iter().filter(|p| p.state.is_some()))
        };
        assert_eq!(
            hover(["green", "green", "blue", "white"]),
            ["max-[900px]:hover: color: green"]
        );
        assert_eq!(
            hover(["red", "green", "gray", "white"]),
            [
                "min-[600px]:max-[1200px]:hover: color: green",
                "min-[900px]:max-[1200px]:hover: color: gray"
            ]
        );
        assert_eq!(
            hover(["green", "red", "green", "white"]),
            [
                "max-[600px]:hover: color: green",
                "min-[900px]:max-[1200px]:hover: color: green"
            ]
        );
        // What an interval looks like anyway does not end it.
        assert_eq!(
            hover(["blue", "blue", "blue", "blue"]),
            ["hover: color: blue"]
        );
        assert_eq!(
            hover(["white", "white", "white", "white"]),
            ["hover: color: white"]
        );
    }

    /// Two controls that both change an element: what one of them does on a phone says nothing
    /// about wide pages, where it would win over the other.
    #[test]
    fn one_gate_leaves_the_look_behind_another_alone() {
        let bounds = [0, 801];
        let none = || layer(&[("color", "red")]);
        let blue = || layer(&[("color", "red"), ("background", "blue")]);
        let gold = || layer(&[("color", "red"), ("background", "gold")]);
        let mut out = place(
            &bounds,
            &Floor::default(),
            &[none(), none()],
            &BTreeMap::new(),
        );
        for (variant, layers) in [
            ("group-data-open/a", [gold(), gold()]),
            ("group-data-pressed/b", [blue(), none()]),
        ] {
            place_look(
                &bounds,
                &mut out,
                &gate(variant),
                &Floor::default(),
                &layers,
                &BTreeMap::new(),
            );
        }
        assert_eq!(
            written(out.placed.iter().filter(|p| p.when.gate.is_some())),
            [
                "group-data-open/a: background: gold",
                "max-[801px]:group-data-pressed/b: background: blue"
            ]
        );
    }

    /// Neither adds a condition to what it builds on: only the order in the file decides, in which
    /// a class with a `max-*` comes after one without.
    #[test]
    fn reduced_motion_and_visible_focus_win_over_what_they_build_on() {
        let bounds = [0, 600, 900];
        let moves = |all: [Option<&str>; 3]| {
            all.map(|v| match v {
                Some(v) => layer(&[("transition", v)]),
                None => layer(&[]),
            })
            .to_vec()
        };
        let rest = moves([None, None, None]);
        let mut out = place(&bounds, &Floor::default(), &rest, &BTreeMap::new());
        let open = moves([None, Some("slow"), None]);
        let states = BTreeMap::from([(
            State::ReducedMotion,
            moves([Some("none"), Some("none"), Some("none")]),
        )]);
        place_look(
            &bounds,
            &mut out,
            &gate("data-open"),
            &Floor::default(),
            &open,
            &states,
        );
        assert_eq!(
            written(&out.placed),
            [
                "min-[600px]:max-[900px]:data-open: transition: slow",
                "data-open:motion-reduce: transition: none",
                "min-[600px]:max-[900px]:data-open:motion-reduce: transition: none",
            ]
        );
        let states = BTreeMap::from([
            (State::Focus, moves([None, Some("slow"), None])),
            (
                State::FocusVisible,
                moves([None, Some("fast"), Some("fast")]),
            ),
        ]);
        let placed = place(&bounds, &Floor::default(), &rest, &states).placed;
        assert_eq!(
            written(&placed),
            [
                "min-[600px]:max-[900px]:focus: transition: slow",
                "min-[600px]:max-[900px]:focus-visible: transition: fast",
                "min-[900px]:focus-visible: transition: fast",
            ]
        );
    }

    #[test]
    fn focus_visible_builds_on_focus_and_overlap_is_reported() {
        let rest = vec![layer(&[("outline", "none")])];
        let mut states = BTreeMap::new();
        states.insert(
            State::Focus,
            vec![layer(&[("outline", "none"), ("color", "red")])],
        );
        states.insert(
            State::FocusVisible,
            vec![layer(&[
                ("outline", "none"),
                ("color", "red"),
                ("opacity", "1"),
            ])],
        );
        let placed = place(&[0], &Floor::default(), &rest, &states).placed;
        assert!(
            placed
                .iter()
                .any(|p| p.state == Some(State::Focus) && p.prop == "color")
        );
        assert!(
            !placed
                .iter()
                .any(|p| p.state == Some(State::FocusVisible) && p.prop == "color"),
            "already carried from focus"
        );
        assert!(
            placed
                .iter()
                .any(|p| p.state == Some(State::FocusVisible) && p.prop == "opacity")
        );

        let rest = vec![layer(&[
            ("background", "red"),
            ("background-color", "blue"),
        ])];
        let result = place(&[0], &Floor::default(), &rest, &BTreeMap::new());
        assert_eq!(
            result.overlapping.len(),
            1,
            "shorthand and longhand in one variant are unordered"
        );
    }

    fn gate(variant: &str) -> When {
        Gate::parse(variant).expect("a gate").into()
    }

    #[test]
    fn a_gate_only_writes_what_the_resting_utilities_do_not_give() {
        let rest = vec![
            layer(&[("opacity", "0"), ("color", "red"), ("display", "grid")]),
            layer(&[("opacity", "0"), ("color", "blue"), ("display", "grid")]),
        ];
        let mut out = place(&[0, 600], &Floor::default(), &rest, &BTreeMap::new());
        let on = vec![
            layer(&[("opacity", "1"), ("color", "red"), ("display", "grid")]),
            layer(&[("opacity", "1"), ("color", "blue")]),
        ];
        place_look(
            &[0, 600],
            &mut out,
            &gate("data-open"),
            &Floor::default(),
            &on,
            &BTreeMap::new(),
        );
        assert_eq!(
            written(out.placed.iter().filter(|p| p.when.gate.is_some())),
            [
                "data-open: opacity: 1",
                "min-[600px]:data-open: display: revert"
            ],
            "the wider color comes from the resting utility"
        );
    }

    /// `hover:` and `data-open:` have the same specificity and `data-*` comes later in Tailwind's
    /// output; `group-data-open/x:` comes before `hover:`.
    #[test]
    fn a_gate_and_a_state_are_ordered_the_way_tailwind_orders_them() {
        let rest = vec![layer(&[("color", "red")])];
        let states = BTreeMap::from([(State::Hover, vec![layer(&[("color", "green")])])]);
        let on = vec![layer(&[("color", "blue")])];
        let on_states = BTreeMap::from([(State::Hover, vec![layer(&[("color", "green")])])]);
        let gated = |variant: &str, on_states: &BTreeMap<State, Vec<Layer>>| {
            let mut out = place(&[0], &Floor::default(), &rest, &states);
            place_look(
                &[0],
                &mut out,
                &gate(variant),
                &Floor::default(),
                &on,
                on_states,
            );
            out.placed
                .into_iter()
                .filter(|p| p.when.gate.is_some())
                .map(|p| (p.state, p.value.unwrap_or_default()))
                .collect::<Vec<_>>()
        };
        // `data-open:` would win over `hover:`, so the hovered look is written again.
        assert_eq!(
            gated("data-open", &on_states),
            vec![
                (None, "blue".to_string()),
                (Some(State::Hover), "green".to_string())
            ]
        );
        // `hover:` wins over `group-data-open/x:` by itself.
        assert_eq!(
            gated("group-data-open/x", &on_states),
            vec![(None, "blue".to_string())]
        );
        // And where hovering an open item changes nothing, the group needs to say so.
        let same = BTreeMap::from([(State::Hover, on.clone())]);
        assert_eq!(
            gated("group-data-open/x", &same),
            vec![
                (None, "blue".to_string()),
                (Some(State::Hover), "blue".to_string())
            ]
        );
    }

    #[test]
    fn a_gated_longhand_beside_its_shorthand_is_not_left_to_utilities() {
        let rest = vec![layer(&[("background", "red")])];
        let mut out = place(&[0], &Floor::default(), &rest, &BTreeMap::new());
        let on = layer(&[("background", "red"), ("background-color", "blue")]);
        let pair = ("background".to_string(), "background-color".to_string());
        let on = vec![Layer {
            order: vec![pair.0.clone(), pair.1.clone()],
            conflicts: vec![pair],
            ..on
        }];
        place_look(
            &[0],
            &mut out,
            &gate("data-open"),
            &Floor::default(),
            &on,
            &BTreeMap::new(),
        );
        assert!(!out.overlapping.is_empty());
    }

    #[test]
    fn breakpoints_cover_both_sides_of_every_threshold() {
        let sheet = css::parse_sheet(
            "@media (min-width: 40rem) { .a { top: 0 } } @media (width <= 599.5px) { .b { top: 0 } } @media print { .c {} }",
        );
        let points = width_breakpoints(&[&sheet]);
        assert!(points.contains(&640) && points.contains(&600) && points.contains(&599));
        assert!(!points.contains(&0));
    }
}
