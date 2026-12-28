//! The normal form of what an element declares: every shorthand as its longhands, a framework's
//! element-local variables put in, and nothing that says what is so without it.
//!
//! Classes are chosen from it and the equality check compares it, so `border: 1px solid` and
//! `border-width: 1px` beside `border-style: solid` are the same thing, and two properties that
//! write to one longhand only meet where a shorthand cannot be taken apart.

use super::super::css::{self, Component, Item, Node, Sheet, Tok};
use super::super::eval::{self, Metrics};
use super::super::value;
use super::super::verify::signature;
use super::layers::{Layer, REVERT, atoms, overlaps};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

/// What a part of a value is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Color,
    Length,
    Percent,
    Number,
    Time,
    Angle,
    Easing,
    Image,
    Text,
    Word(String),
    Other,
}

const LINE_STYLES: &[&str] = &[
    "none", "hidden", "dotted", "dashed", "solid", "double", "groove", "ridge", "inset", "outset",
    "auto",
];
const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// Where Tailwind's own registered variables start (`@property --tw-…`). One that is not here
/// starts without a value.
const TAILWIND_START: &[(&str, &str)] = &[
    ("--tw-border-style", "solid"),
    ("--tw-outline-style", "solid"),
    ("--tw-translate-x", "0"),
    ("--tw-translate-y", "0"),
    ("--tw-translate-z", "0"),
    ("--tw-scale-x", "1"),
    ("--tw-scale-y", "1"),
    ("--tw-scale-z", "1"),
    ("--tw-shadow", "0 0 #0000"),
    ("--tw-inset-shadow", "0 0 #0000"),
    ("--tw-ring-shadow", "0 0 #0000"),
    ("--tw-inset-ring-shadow", "0 0 #0000"),
    ("--tw-ring-offset-shadow", "0 0 #0000"),
    ("--tw-border-spacing-x", "0"),
    ("--tw-border-spacing-y", "0"),
    ("--tw-scroll-snap-strictness", "proximity"),
    ("--tw-content", "\"\""),
];

/// The theme's time and easing for a transition that names none.
const TRANSITION: &str = "--default-transition-";

/// What a site's custom properties hold, as far as a declaration that reads one can be taken
/// apart or named for it.
#[derive(Debug, Default)]
pub struct Vars {
    /// One value on every element: the project's theme.
    constant: HashMap<String, Vec<Component>>,
    /// Every value a rule or an inline style gives the property.
    values: HashMap<String, Vec<Vec<Component>>>,
    /// Properties whose readers always find a value on the element itself, with the value they
    /// start from: a framework's (`--tw-text-opacity`).
    own: HashMap<String, Option<Vec<Component>>>,
}

fn reads(value: &[Component], out: &mut Vec<String>) {
    for c in value {
        match c {
            Component::Func(name, inner) => {
                if name.eq_ignore_ascii_case("var")
                    && let Some(Component::Tok(Tok::Ident(n))) =
                        inner.iter().find(|c| !c.is_whitespace())
                {
                    out.push(n.clone());
                }
                reads(inner, out);
            }
            Component::Paren(inner) | Component::Square(inner) | Component::Curly(inner) => {
                reads(inner, out);
            }
            _ => {}
        }
    }
}

impl Vars {
    /// Collect from the theme's definitions, the sheets of the pages and their inline styles.
    pub fn new<'a>(
        theme: BTreeMap<String, Vec<Component>>,
        sheets: impl Iterator<Item = &'a Sheet>,
        inline: impl Iterator<Item = &'a str>,
    ) -> Vars {
        #[derive(Default)]
        struct Found {
            vars: Vars,
            everywhere: HashSet<String>,
            /// A rule reads the property without giving it a value.
            unmet: HashSet<String>,
            registered: HashMap<String, Option<Vec<Component>>>,
        }
        fn visit_rule(items: &[Item], defined: &mut HashSet<String>, read: &mut Vec<String>) {
            for item in items {
                match item {
                    Item::Decl(d) => {
                        if d.is_custom() {
                            defined.insert(d.name.clone());
                        }
                        reads(&d.value, read);
                    }
                    Item::Rule(Node::At(at)) => {
                        visit_rule(at.items.as_deref().unwrap_or_default(), defined, read);
                    }
                    Item::Rule(Node::Style(rule)) => visit_rule(&rule.items, defined, read),
                    Item::Rule(_) => {}
                }
            }
        }
        fn values(items: &[Item], found: &mut Found) {
            for item in items {
                match item {
                    Item::Decl(d) if d.is_custom() => {
                        let all = found.vars.values.entry(d.name.clone()).or_default();
                        let value = css::trim(&d.value);
                        if !all.contains(&value) {
                            all.push(value);
                        }
                    }
                    Item::Rule(Node::Style(rule)) => values(&rule.items, found),
                    Item::Rule(Node::At(at)) => {
                        values(at.items.as_deref().unwrap_or_default(), found);
                    }
                    _ => {}
                }
            }
        }
        fn visit(nodes: &[Node], free: bool, found: &mut Found) {
            for node in nodes {
                match node {
                    Node::Style(rule) => {
                        let mut defined = HashSet::new();
                        let mut read = Vec::new();
                        visit_rule(&rule.items, &mut defined, &mut read);
                        values(&rule.items, found);
                        let all = rule.source.split(',').map(str::trim);
                        let reached: Vec<&str> = all.collect();
                        let everything = ["*", "::before", "::after"];
                        let single =
                            |s: &str| s.replace(":before", "::before").replace(":::", "::");
                        if free
                            && everything.iter().all(|e| {
                                reached.iter().any(|r| {
                                    single(&r.replace(":after", "::after").replace(":::", "::"))
                                        == *e
                                })
                            })
                        {
                            found.everywhere.extend(defined.iter().cloned());
                        }
                        let unmet = read.into_iter().filter(|n| !defined.contains(n));
                        found.unmet.extend(unmet);
                    }
                    Node::At(at) if at.name == "property" => {
                        let name = css::to_css(&css::trim(&at.prelude));
                        let items = || at.items.iter().flatten();
                        let descriptor = |of: &str| {
                            items().find_map(|i| match i {
                                Item::Decl(d) if d.name == of => Some(css::trim(&d.value)),
                                _ => None,
                            })
                        };
                        let inherits = descriptor("inherits").map(|v| css::to_css(&v));
                        if inherits.as_deref() == Some("false") {
                            found.registered.insert(name, descriptor("initial-value"));
                        }
                    }
                    Node::At(at) => {
                        let inner: Vec<Node> = (at.items.iter().flatten())
                            .filter_map(|i| match i {
                                Item::Rule(n) => Some(n.clone()),
                                Item::Decl(_) => None,
                            })
                            .collect();
                        let free = free && at.name == "layer";
                        if !at.name.ends_with("keyframes") {
                            visit(&inner, free, found);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut found = Found::default();
        for sheet in sheets {
            visit(&sheet.nodes, true, &mut found);
        }
        for style in inline {
            let items: Vec<Item> = css::parse_declarations(style)
                .into_iter()
                .map(Item::Decl)
                .collect();
            let (mut defined, mut read) = (HashSet::new(), Vec::new());
            visit_rule(&items, &mut defined, &mut read);
            values(&items, &mut found);
            found
                .unmet
                .extend(read.into_iter().filter(|n| !defined.contains(n)));
        }
        let Found {
            mut vars,
            everywhere,
            unmet,
            registered,
        } = found;
        // Registered on some page is registered for all of them: they share their styles.
        let framework = |name: &&String| name.starts_with("--tw-");
        let names: Vec<String> = (vars.values.keys().chain(registered.keys()))
            .filter(framework)
            .filter(|n| {
                registered.contains_key(*n) || everywhere.contains(*n) || !unmet.contains(*n)
            })
            .cloned()
            .collect();
        vars.own = names
            .into_iter()
            .map(|n| {
                let start = registered.get(&n).cloned().flatten();
                (n, start)
            })
            .collect();
        // One that a rule sets as well is not the same everywhere.
        vars.constant = theme.into_iter().collect();
        let values = &vars.values;
        vars.constant.retain(|name, value| {
            let given = values.get(name);
            given.is_none_or(|all| all.iter().all(|v| text(v) == text(value)))
        });
        vars
    }

    /// Does the property only matter on the element that has it?
    fn is_own(&self, name: &str) -> bool {
        self.own.contains_key(name)
            || name.starts_with(TRANSITION)
            || (name.starts_with("--tw-") && !name.starts_with("--tw-site-"))
    }

    fn start(&self, name: &str) -> Option<Vec<Component>> {
        if let Some(start) = self.own.get(name) {
            return start.clone();
        }
        if name.starts_with(TRANSITION) {
            return self.constant.get(name).cloned();
        }
        let known = TAILWIND_START.iter().find(|(n, _)| *n == name);
        known.map(|(_, v)| css::parse_components(v))
    }

    pub fn constant(&self, name: &str) -> Option<&Vec<Component>> {
        self.constant.get(name)
    }

    fn kind_at(&self, c: &Component, depth: usize) -> Kind {
        let Component::Func(name, inner) = c else {
            return kind_of(c);
        };
        if !name.eq_ignore_ascii_case("var") {
            if !matches!(
                name.to_ascii_lowercase().as_str(),
                "calc" | "min" | "max" | "clamp"
            ) {
                return kind_of(c);
            }
            // The first part that has a unit says which.
            fn first(vars: &Vars, inner: &[Component], depth: usize) -> Option<Kind> {
                let mut number = None;
                for c in inner {
                    let kind = match c {
                        Component::Paren(inner) => first(vars, inner, depth),
                        Component::Tok(Tok::Delim(_) | Tok::Space | Tok::Comma) => None,
                        c => Some(vars.kind_at(c, depth)),
                    };
                    match kind {
                        Some(k @ (Kind::Length | Kind::Percent | Kind::Time | Kind::Angle)) => {
                            return Some(k);
                        }
                        Some(Kind::Number) => number = Some(Kind::Number),
                        Some(other) => return Some(other),
                        None => {}
                    }
                }
                number
            }
            return first(self, inner, depth + 1).unwrap_or(Kind::Other);
        }
        if depth > 8 {
            return Kind::Other;
        }
        let (own, fallback) = value::split_commas_first(inner);
        let Some(name) = own.iter().find_map(|c| c.ident()) else {
            return Kind::Other;
        };
        let single = |v: &Vec<Component>| match v.as_slice() {
            [one] => self.kind_at(one, depth + 1),
            _ => Kind::Other,
        };
        let mut kinds: Vec<Kind> = match self.constant.get(name) {
            Some(value) => vec![single(value)],
            None => {
                let all = self.values.get(name).into_iter().flatten();
                all.map(single).collect()
            }
        };
        kinds.extend(fallback.iter().filter(|f| !f.is_empty()).map(single));
        let zero = |k: &Kind| matches!(k, Kind::Number);
        match kinds.first().cloned() {
            None => Kind::Other,
            Some(first) => {
                // `0` beside `4px` is a length.
                let unit = kinds.iter().find(|k| !zero(k)).cloned().unwrap_or(first);
                let alike = kinds
                    .iter()
                    .all(|k| *k == unit || (zero(k) && unit == Kind::Length));
                match (alike, unit) {
                    (true, unit) => unit,
                    (false, _) => Kind::Other,
                }
            }
        }
    }

    pub fn kind(&self, c: &Component) -> Kind {
        self.kind_at(c, 0)
    }
}

fn kind_of(c: &Component) -> Kind {
    match c {
        Component::Tok(Tok::Number { .. }) => Kind::Number,
        Component::Tok(Tok::Percentage { .. }) => Kind::Percent,
        Component::Tok(Tok::Dimension { unit, .. }) => match unit.to_ascii_lowercase().as_str() {
            "s" | "ms" => Kind::Time,
            "deg" | "rad" | "grad" | "turn" => Kind::Angle,
            "fr" => Kind::Other,
            _ => Kind::Length,
        },
        Component::Tok(Tok::Hash(_) | Tok::IdHash(_)) => Kind::Color,
        Component::Tok(Tok::Str(_)) => Kind::Text,
        Component::Tok(Tok::Url(_)) => Kind::Image,
        Component::Tok(Tok::Ident(i)) => {
            let word = i.to_ascii_lowercase();
            match word == "currentcolor" || value::parse_color(c).is_some() {
                true => Kind::Color,
                false => Kind::Word(word),
            }
        }
        Component::Func(name, _) => {
            let name = name.to_ascii_lowercase();
            match name.as_str() {
                "cubic-bezier" | "steps" | "linear" => Kind::Easing,
                "url" | "image-set" | "-webkit-image-set" | "cross-fade" | "element" => Kind::Image,
                n if n.ends_with("gradient") => Kind::Image,
                "color-mix" | "light-dark" | "rgb" | "rgba" | "hsl" | "hsla" | "hwb" | "lab"
                | "lch" | "oklab" | "oklch" | "color" => Kind::Color,
                _ => Kind::Other,
            }
        }
        _ => Kind::Other,
    }
}

type Declared = Vec<(String, String)>;

pub fn text(c: &[Component]) -> String {
    // A variable that holds nothing leaves its space behind.
    fn tidy(c: &[Component]) -> Vec<Component> {
        let c = css::trim(c);
        let mut out: Vec<Component> = Vec::with_capacity(c.len());
        for c in &c {
            let comma = matches!(c, Component::Tok(Tok::Comma));
            if comma && out.last().is_some_and(Component::is_whitespace) {
                out.pop();
            }
            if c.is_whitespace() && out.last().is_some_and(Component::is_whitespace) {
                continue;
            }
            out.push(match c {
                Component::Func(name, inner) => Component::Func(name.clone(), tidy(inner)),
                Component::Paren(inner) => Component::Paren(tidy(inner)),
                c => c.clone(),
            });
        }
        out
    }
    css::to_css(&tidy(c))
}

fn is_slash(c: &Component) -> bool {
    matches!(c, Component::Tok(Tok::Delim('/')))
}

/// A CSS-wide keyword.
pub fn wide(value: &str) -> bool {
    matches!(
        value,
        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    )
}

/// Four values from one to four, in the order of the sides.
fn four(parts: &[Component]) -> Option<[String; 4]> {
    let t = |i: usize| css::to_css(&parts[i..=i]);
    Some(match parts.len() {
        1 => [t(0), t(0), t(0), t(0)],
        2 => [t(0), t(1), t(0), t(1)],
        3 => [t(0), t(1), t(2), t(1)],
        4 => [t(0), t(1), t(2), t(3)],
        _ => return None,
    })
}

/// The unprefixed name where the browser takes the prefixed one for an alias of it.
fn unprefixed(name: &str) -> &str {
    let Some(rest) = name.strip_prefix("-webkit-") else {
        return name;
    };
    let alias = [
        "mask",
        "transform",
        "transition",
        "animation",
        "appearance",
        "user-select",
        "backdrop-filter",
        "filter",
        "background-clip",
        "background-origin",
        "background-size",
        "backface-visibility",
        "perspective",
        "flex",
        "align-",
        "justify-content",
        "order",
        "box-shadow",
        "box-sizing",
        "border-radius",
        "border-top-left-radius",
        "border-top-right-radius",
        "border-bottom-left-radius",
        "border-bottom-right-radius",
        "hyphens",
        "text-size-adjust",
        "text-decoration",
        "clip-path",
        "shape-outside",
        "column",
    ];
    // These have other names or other values than the unprefixed ones.
    let own = ["mask-composite", "mask-box", "column-break"];
    match alias.iter().any(|a| rest.starts_with(a)) && !own.iter().any(|a| rest.starts_with(a)) {
        true => rest,
        false => name,
    }
}

/// Properties of a framework's transitions that nothing outside of it sets.
fn moves(name: &str, declared: &HashSet<String>) -> bool {
    const BY_SCRIPT: &[&str] = &["all", "none", "transform", "opacity", "width", "height"];
    !name.starts_with("--tw-") && (BY_SCRIPT.contains(&name) || declared.contains(name))
}

/// Takes the layers of a page into their normal form.
pub struct Normal {
    id: usize,
    pub vars: Vars,
    metrics: Metrics,
    /// No rule turns the text: `left` is where a line starts.
    horizontal: bool,
    /// The longhands that the site's rules set.
    declared: HashSet<String>,
}

/// By property and value.
type By<T> = HashMap<(String, String), T>;

thread_local! {
    static LOWERED: RefCell<(usize, By<Declared>)> = RefCell::default();
    static SIGNED: RefCell<(usize, By<String>)> = RefCell::default();
}

impl Normal {
    pub fn new<'a>(
        vars: Vars,
        root_px: f64,
        sheets: impl Iterator<Item = &'a Sheet>,
        inline: impl Iterator<Item = &'a str>,
    ) -> Normal {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let mut horizontal = true;
        let mut names: HashSet<String> = HashSet::new();
        fn visit(items: &[Item], names: &mut HashSet<String>, horizontal: &mut bool) {
            for item in items {
                match item {
                    Item::Decl(d) => {
                        if d.name.ends_with("writing-mode") {
                            let value = text(&d.value);
                            *horizontal &= value == "horizontal-tb" || wide(&value);
                        }
                        if d.name == "direction" {
                            *horizontal &= text(&d.value) != "rtl";
                        }
                        names.insert(d.name.clone());
                    }
                    Item::Rule(Node::Style(rule)) => visit(&rule.items, names, horizontal),
                    Item::Rule(Node::At(at)) => {
                        visit(at.items.as_deref().unwrap_or_default(), names, horizontal);
                    }
                    Item::Rule(_) => {}
                }
            }
        }
        for sheet in sheets {
            for node in &sheet.nodes {
                visit(&[Item::Rule(node.clone())], &mut names, &mut horizontal);
            }
        }
        for style in inline {
            let items = css::parse_declarations(style).into_iter().map(Item::Decl);
            visit(&items.collect::<Vec<_>>(), &mut names, &mut horizontal);
        }
        let declared = names
            .iter()
            .flat_map(|n| std::iter::once(n.clone()).chain(atoms(n)))
            .collect();
        Normal {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            vars,
            metrics: Metrics {
                // Sizes that nobody writes, so that `1em` is not taken for the pixels it happens
                // to come to.
                font_size: 17.313,
                root_font_size: root_px,
                vw: 1439.713,
                vh: 901.371,
                layout_rounding: false,
            },
            horizontal,
            declared,
        }
    }

    pub fn root_px(&self) -> f64 {
        self.metrics.root_font_size
    }

    pub fn horizontal(&self) -> bool {
        self.horizontal
    }

    /// Do two lists of transitioned properties move the same ones on this site?
    /// The time or the easing that a transition has without one of its own.
    pub fn default_transition(&self, part: &str) -> String {
        let value = self.vars.start(&format!("{TRANSITION}{part}"));
        value.map(|v| text(&v)).unwrap_or_default()
    }

    pub fn same_moves<'a>(
        &self,
        a: impl Iterator<Item = &'a str>,
        b: impl Iterator<Item = &'a str>,
    ) -> bool {
        self.moving(a) == self.moving(b)
    }

    /// `translate`, `scale` and `rotate` go with `transform`: a transition of that alone is from
    /// before a browser knew the others.
    fn moving<'a>(&self, names: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
        let mut moving: BTreeSet<String> = names
            .map(|n| unprefixed(n.trim()).to_owned())
            .filter(|n| moves(n, &self.declared))
            .collect();
        if moving.contains("transform") {
            moving.retain(|n| !matches!(n.as_str(), "translate" | "scale" | "rotate"));
        }
        moving
    }

    /// The layer of an element (or, with `::before`, of a pseudo-element) in normal form.
    pub fn layer(&self, layer: &Layer, tag: &str) -> Layer {
        let mut decls: BTreeMap<String, String> = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();
        let mut forced = BTreeSet::new();
        for name in &layer.order {
            let Some(value) = layer.decls.get(name) else {
                continue;
            };
            if name.starts_with("--") && self.vars.is_own(name) || name.starts_with("-moz-") {
                continue;
            }
            let mut put_in = None;
            if value.contains("var(--tw-") || value.contains("var(--default-") {
                put_in = self.with_own(layer, value);
            }
            if value.contains("calc(") && !name.starts_with("--") {
                let written = css::parse_components(put_in.as_ref().unwrap_or(value));
                let sum = text(&self.summed(&written));
                put_in = (!sum.contains("calc(")).then_some(sum).or(put_in);
            }
            let value = put_in.as_ref().unwrap_or(value);
            for (atom, value) in self.lowered(name, value) {
                order.retain(|o| *o != atom);
                if value == REVERT {
                    // What came before it is gone, whatever part of a shorthand it was.
                    let parts: Vec<String> = (decls.keys())
                        .filter(|p| overlaps(p, &atom))
                        .cloned()
                        .collect();
                    if parts.iter().all(|p| *p == atom) {
                        decls.remove(&atom);
                        continue;
                    }
                }
                if layer.forced.contains(name) {
                    forced.insert(atom.clone());
                }
                order.push(atom.clone());
                decls.insert(atom, value);
            }
        }
        // A time that a rule forces on everything to stop all motion: nothing is written against it.
        if forced.contains("transition-duration") && still(&decls) {
            let parts = ["property", "timing-function", "delay", "behavior"];
            forced.extend(parts.map(|p| format!("transition-{p}")));
        }
        self.simplify(&mut decls, tag);
        order.retain(|p| decls.contains_key(p));
        let mut conflicts = Vec::new();
        for (i, a) in order.iter().enumerate() {
            for b in &order[i + 1..] {
                if a != b && overlaps(a, b) {
                    conflicts.push((a.clone(), b.clone()));
                }
            }
        }
        let parts = |names: &[String]| -> Vec<String> {
            names.iter().flat_map(|n| self.names(n)).collect()
        };
        Layer {
            decls,
            order,
            conflicts,
            uncertain: parts(&layer.uncertain.iter().cloned().collect::<Vec<_>>())
                .into_iter()
                .collect(),
            undecided: layer.undecided.clone(),
            important: layer.important,
            forced,
            empty: layer.empty.clone(),
            recovered: parts(&layer.recovered),
            settled: parts(&layer.settled),
        }
    }

    /// The layers of an element at every width: many are alike.
    pub fn layers(&self, layers: &[Layer], tag: &str) -> Vec<Layer> {
        let mut out: Vec<Layer> = Vec::with_capacity(layers.len());
        for (i, l) in layers.iter().enumerate() {
            let alike = |o: &Layer| {
                o.order == l.order
                    && o.decls == l.decls
                    && o.uncertain == l.uncertain
                    && o.recovered == l.recovered
                    && o.settled == l.settled
                    && o.forced == l.forced
            };
            let known = (0..i).rev().find(|&j| alike(&layers[j]));
            out.push(match known {
                Some(j) => out[j].clone(),
                None => self.layer(l, tag),
            });
        }
        out
    }

    /// The longhands behind a name, as the normal form calls them.
    pub fn names(&self, name: &str) -> Vec<String> {
        if name.starts_with("--") {
            return vec![name.to_owned()];
        }
        let name = unprefixed(name);
        let lowered = self.lowered(name, "inherit");
        lowered.into_iter().map(|(n, _)| n).collect()
    }

    /// Put in the values of the variables that only matter on the element itself.
    fn with_own(&self, layer: &Layer, value: &str) -> Option<String> {
        let missing = std::cell::Cell::new(false);
        fn put(
            this: &Normal,
            layer: &Layer,
            value: &[Component],
            depth: usize,
            missing: &std::cell::Cell<bool>,
        ) -> Vec<Component> {
            let mut out = Vec::with_capacity(value.len());
            for c in value {
                let Component::Func(name, inner) = c else {
                    out.push(match c {
                        Component::Paren(i) => {
                            Component::Paren(put(this, layer, i, depth, missing))
                        }
                        c => c.clone(),
                    });
                    continue;
                };
                let (first, fallback) = value::split_commas_first(inner);
                let own = first
                    .iter()
                    .find_map(|c| c.ident())
                    .filter(|n| name.eq_ignore_ascii_case("var") && this.vars.is_own(n));
                let Some(own) = own.filter(|_| depth < 12) else {
                    let inner = put(this, layer, inner, depth, missing);
                    out.push(Component::Func(name.clone(), inner));
                    continue;
                };
                let given = layer.decls.get(own).map(|v| css::parse_components(v));
                let given = given
                    .filter(|v| !matches!(text(v).as_str(), "initial" | "unset" | "revert"))
                    .or_else(|| this.vars.start(own))
                    .or(fallback);
                match given {
                    Some(v) => out.extend(put(this, layer, &css::trim(&v), depth + 1, missing)),
                    None => {
                        missing.set(true);
                        out.push(c.clone());
                    }
                }
            }
            out
        }
        let out = put(self, layer, &css::parse_components(value), 0, &missing);
        (!missing.get()).then(|| text(&out))
    }

    /// A declaration as the longhands it sets, or as itself where it cannot be taken apart.
    pub fn lowered(&self, name: &str, value: &str) -> Declared {
        if name.starts_with("--") {
            return vec![(name.to_owned(), value.to_owned())];
        }
        LOWERED.with_borrow_mut(|(id, known)| {
            if *id != self.id {
                *id = self.id;
                known.clear();
            }
            let key = (name.to_owned(), value.to_owned());
            if let Some(found) = known.get(&key) {
                return found.clone();
            }
            let name = unprefixed(name);
            let components = css::trim(&css::parse_components(value));
            let out = self
                .lower(name, &components)
                .unwrap_or_else(|| vec![(name.to_owned(), value.to_owned())]);
            known.insert(key, out.clone());
            out
        })
    }

    /// A shorthand with one variable for all of it is that variable's value.
    fn opened(&self, value: &[Component]) -> Option<Vec<Component>> {
        let [Component::Func(name, inner)] = value else {
            return None;
        };
        let inner = css::trim(inner);
        let [Component::Tok(Tok::Ident(of))] = inner.as_slice() else {
            return None;
        };
        let constant = name
            .eq_ignore_ascii_case("var")
            .then(|| self.vars.constant(of))??;
        Some(css::trim(constant))
    }

    fn lower(&self, name: &str, value: &[Component]) -> Option<Declared> {
        let same = |names: &[&str], value: &str| -> Option<Declared> {
            Some(
                names
                    .iter()
                    .map(|n| ((*n).to_owned(), value.to_owned()))
                    .collect(),
            )
        };
        let whole = text(value);
        let items: Vec<Component> = value
            .iter()
            .filter(|c| !c.is_whitespace())
            .cloned()
            .collect();
        let several = items.iter().any(|c| self.vars.kind(c) == Kind::Other);
        let sides = |prefix: &str, suffix: &str| SIDES.map(|s| format!("{prefix}{s}{suffix}"));
        let boxed = |names: [String; 4]| -> Option<Declared> {
            if wide(&whole) {
                return Some(names.map(|n| (n, whole.clone())).to_vec());
            }
            if items.iter().any(is_slash) || (several && items.len() == 1) {
                let opened = self.opened(value)?;
                return self.lower(name, &opened);
            }
            Some(names.into_iter().zip(four(&items)?).collect())
        };
        let pair = |a: &str, b: &str| -> Option<Declared> {
            match items.as_slice() {
                [one] if wide(&whole) || self.vars.kind(one) != Kind::Other => {
                    same(&[a, b], &whole)
                }
                [_] => self.lower(name, &self.opened(value)?),
                [x, y] => Some(vec![
                    (a.to_owned(), css::to_css(std::slice::from_ref(x))),
                    (b.to_owned(), css::to_css(std::slice::from_ref(y))),
                ]),
                _ => None,
            }
        };
        let logical = self.horizontal;
        match name {
            "margin" | "padding" | "scroll-margin" | "scroll-padding" => {
                boxed(sides(&format!("{name}-"), ""))
            }
            "inset" => boxed(sides("", "")),
            "border-width" | "border-style" | "border-color" => {
                boxed(sides("border-", &name["border".len()..]))
            }
            "border-radius" => boxed(
                ["top-left", "top-right", "bottom-right", "bottom-left"]
                    .map(|c| format!("border-{c}-radius")),
            ),
            "gap" | "grid-gap" => pair("row-gap", "column-gap"),
            "grid-row-gap" => same(&["row-gap"], &whole),
            "grid-column-gap" => same(&["column-gap"], &whole),
            "overflow" => pair("overflow-x", "overflow-y"),
            "overscroll-behavior" => pair("overscroll-behavior-x", "overscroll-behavior-y"),
            "container" => {
                let mut parts = value.split(is_slash);
                let names = text(&css::trim(parts.next()?));
                let kind = parts.next().map(|k| text(&css::trim(k)));
                let kind = match wide(&names) {
                    true => names.clone(),
                    false => kind.unwrap_or_else(|| "normal".to_owned()),
                };
                let known = !items.iter().any(|c| matches!(c, Component::Func(..)));
                known.then(|| {
                    vec![
                        ("container-name".to_owned(), names),
                        ("container-type".to_owned(), kind),
                    ]
                })
            }
            "place-content" => pair("align-content", "justify-content"),
            "place-items" => pair("align-items", "justify-items"),
            "place-self" => pair("align-self", "justify-self"),
            "word-wrap" => same(&["overflow-wrap"], &whole),
            "margin-inline" | "padding-inline" if logical => {
                let of = &name[..name.len() - "-inline".len()];
                pair(&format!("{of}-left"), &format!("{of}-right"))
            }
            "margin-block" | "padding-block" if logical => {
                let of = &name[..name.len() - "-block".len()];
                pair(&format!("{of}-top"), &format!("{of}-bottom"))
            }
            "inset-inline" if logical => pair("left", "right"),
            "inset-block" if logical => pair("top", "bottom"),
            n if logical && physical(n).is_some() => same(&[&physical(n)?], &whole),
            "border-inline" | "border-block" if logical => {
                let two = match name {
                    "border-inline" => ["left", "right"],
                    _ => ["top", "bottom"],
                };
                let one = self.line(value, &whole)?;
                Some(two.iter().flat_map(|s| on_side(s, &one)).collect())
            }
            "border-inline-width" | "border-inline-style" | "border-inline-color" if logical => {
                let kind = &name["border-inline-".len()..];
                pair(
                    &format!("border-left-{kind}"),
                    &format!("border-right-{kind}"),
                )
            }
            "border-block-width" | "border-block-style" | "border-block-color" if logical => {
                let kind = &name["border-block-".len()..];
                pair(
                    &format!("border-top-{kind}"),
                    &format!("border-bottom-{kind}"),
                )
            }
            "border" => {
                let one = self.line(value, &whole)?;
                Some(SIDES.iter().flat_map(|s| on_side(s, &one)).collect())
            }
            "border-top" | "border-right" | "border-bottom" | "border-left" => {
                let one = self.line(value, &whole)?;
                Some(on_side(&name["border-".len()..], &one))
            }
            "outline" => {
                let [w, s, c] = self.line(value, &whole)?;
                Some(vec![
                    ("outline-width".into(), w),
                    ("outline-style".into(), s),
                    ("outline-color".into(), c),
                ])
            }
            "column-rule" => {
                let [w, s, c] = self.line(value, &whole)?;
                Some(vec![
                    ("column-rule-width".into(), w),
                    ("column-rule-style".into(), s),
                    ("column-rule-color".into(), c),
                ])
            }
            "flex" => self.flex(value, &items, &whole),
            "flex-flow" => {
                const NAMES: [&str; 2] = ["flex-direction", "flex-wrap"];
                if wide(&whole) {
                    return same(&NAMES, &whole);
                }
                let mut out = ["row".to_owned(), "nowrap".to_owned()];
                for c in &items {
                    let word = c.ident()?.to_ascii_lowercase();
                    let at = usize::from(word.contains("wrap"));
                    out[at] = word;
                }
                Some(NAMES.map(str::to_owned).into_iter().zip(out).collect())
            }
            "transition" => self.transition(value, &whole),
            "animation" => self.animation(value, &whole),
            "background" => self.background(value, &whole),
            "background-position" => {
                const NAMES: [&str; 2] = ["background-position-x", "background-position-y"];
                if wide(&whole) {
                    return same(&NAMES, &whole);
                }
                let mut both = [Vec::new(), Vec::new()];
                for part in value::split_commas(value) {
                    let part: Vec<Component> =
                        part.into_iter().filter(|c| !c.is_whitespace()).collect();
                    let (x, y) = self.position(&part)?;
                    both[0].push(x);
                    both[1].push(y);
                }
                let both = both.map(|v| listed(&v));
                Some(NAMES.map(str::to_owned).into_iter().zip(both).collect())
            }
            "font" => self.font(value, &items, &whole),
            "text-decoration" => {
                const NAMES: [&str; 4] = [
                    "text-decoration-line",
                    "text-decoration-style",
                    "text-decoration-color",
                    "text-decoration-thickness",
                ];
                if wide(&whole) {
                    return same(&NAMES, &whole);
                }
                let mut line = Vec::new();
                let [mut style, mut color, mut thick] =
                    ["solid", "currentcolor", "auto"].map(str::to_owned);
                for c in &items {
                    let own = css::to_css(std::slice::from_ref(c));
                    match self.vars.kind(c) {
                        Kind::Color => color = own,
                        Kind::Length | Kind::Percent => thick = own,
                        Kind::Word(w) => match w.as_str() {
                            "auto" | "from-font" => thick = w,
                            "solid" | "double" | "dotted" | "dashed" | "wavy" => style = w,
                            _ => line.push(w),
                        },
                        _ => return None,
                    }
                }
                let line = match line.is_empty() {
                    true => "none".to_owned(),
                    false => line.join(" "),
                };
                let all = [line, style, color, thick];
                Some(NAMES.map(str::to_owned).into_iter().zip(all).collect())
            }
            "list-style" => {
                const NAMES: [&str; 3] =
                    ["list-style-type", "list-style-position", "list-style-image"];
                if wide(&whole) {
                    return same(&NAMES, &whole);
                }
                let mut out = ["disc", "outside", "none"].map(str::to_owned);
                for c in &items {
                    let own = css::to_css(std::slice::from_ref(c));
                    match self.vars.kind(c) {
                        Kind::Image => out[2] = own,
                        Kind::Word(w) if w == "inside" || w == "outside" => out[1] = w,
                        Kind::Word(_) | Kind::Text => out[0] = own,
                        _ => return None,
                    }
                }
                Some(NAMES.map(str::to_owned).into_iter().zip(out).collect())
            }
            "white-space" => {
                const NAMES: [&str; 2] = ["white-space-collapse", "text-wrap-mode"];
                let both = match whole.as_str() {
                    "normal" => ["collapse", "wrap"],
                    "nowrap" => ["collapse", "nowrap"],
                    "pre" => ["preserve", "nowrap"],
                    "pre-wrap" => ["preserve", "wrap"],
                    "pre-line" => ["preserve-breaks", "wrap"],
                    "break-spaces" => ["break-spaces", "wrap"],
                    w if wide(w) => [w, w],
                    _ => return None,
                };
                let both = both.map(str::to_owned);
                Some(NAMES.map(str::to_owned).into_iter().zip(both).collect())
            }
            "text-wrap" => {
                const NAMES: [&str; 2] = ["text-wrap-mode", "text-wrap-style"];
                let both = match whole.as_str() {
                    "wrap" => ["wrap", "auto"],
                    "nowrap" => ["nowrap", "auto"],
                    "balance" | "pretty" | "stable" => ["wrap", &whole],
                    w if wide(w) => [w, w],
                    _ => return None,
                };
                let both = both.map(str::to_owned);
                Some(NAMES.map(str::to_owned).into_iter().zip(both).collect())
            }
            "grid-column" | "grid-row" => {
                let ends = [format!("{name}-start"), format!("{name}-end")];
                if wide(&whole) {
                    return Some(ends.map(|n| (n, whole.clone())).to_vec());
                }
                let mut halves = value.split(is_slash);
                let first = text(halves.next()?);
                let second = match halves.next() {
                    Some(v) => text(v),
                    // A name goes for both lines, a number does not.
                    None if css::trim(value).len() == 1
                        && matches!(self.vars.kind(&items[0]), Kind::Word(ref w) if w != "auto") =>
                    {
                        first.clone()
                    }
                    None if several => return None,
                    None => "auto".to_owned(),
                };
                Some(ends.into_iter().zip([first, second]).collect())
            }
            "grid-area" => {
                const NAMES: [&str; 4] = [
                    "grid-row-start",
                    "grid-column-start",
                    "grid-row-end",
                    "grid-column-end",
                ];
                if wide(&whole) {
                    return same(&NAMES, &whole);
                }
                if several {
                    return None;
                }
                let parts: Vec<String> = value.split(is_slash).map(text).collect();
                let named = |v: &String| {
                    let c = css::parse_components(v);
                    matches!(c.as_slice(), [one] if matches!(kind_of(one), Kind::Word(ref w) if w != "auto"))
                };
                let other = |v: &String| match named(v) {
                    true => v.clone(),
                    false => "auto".to_owned(),
                };
                let row = parts.first()?.clone();
                let column = parts.get(1).cloned().unwrap_or_else(|| other(&row));
                let row_end = parts.get(2).cloned().unwrap_or_else(|| other(&row));
                let column_end = parts.get(3).cloned().unwrap_or_else(|| other(&column));
                let all = [row, column, row_end, column_end];
                Some(NAMES.map(str::to_owned).into_iter().zip(all).collect())
            }
            _ => None,
        }
    }

    /// Width, style and color of a border or an outline.
    fn line(&self, value: &[Component], whole: &str) -> Option<[String; 3]> {
        if wide(whole) {
            return Some([whole, whole, whole].map(str::to_owned));
        }
        let mut out = ["medium", "none", "currentcolor"].map(str::to_owned);
        let items: Vec<&Component> = value.iter().filter(|c| !c.is_whitespace()).collect();
        for c in &items {
            let own = css::to_css(std::slice::from_ref(*c));
            let at = match self.vars.kind(c) {
                Kind::Length | Kind::Number => 0,
                Kind::Color => 2,
                Kind::Word(w) if LINE_STYLES.contains(&w.as_str()) => 1,
                Kind::Word(w) if matches!(w.as_str(), "thin" | "medium" | "thick") => 0,
                Kind::Word(w) if w == "invert" => 2,
                _ if items.len() == 1 => return self.line(&self.opened(value)?, ""),
                _ => return None,
            };
            out[at] = own;
        }
        Some(out)
    }

    fn flex(&self, value: &[Component], items: &[Component], whole: &str) -> Option<Declared> {
        let all = |g: &str, s: &str, b: &str| {
            Some(vec![
                ("flex-grow".to_owned(), g.to_owned()),
                ("flex-shrink".to_owned(), s.to_owned()),
                ("flex-basis".to_owned(), b.to_owned()),
            ])
        };
        match whole {
            "none" => return all("0", "0", "auto"),
            "auto" => return all("1", "1", "auto"),
            w if wide(w) && w != "initial" => return all(w, w, w),
            "initial" => return all("0", "1", "auto"),
            _ => {}
        }
        let (mut numbers, mut basis) = (Vec::new(), None);
        for c in items {
            let own = css::to_css(std::slice::from_ref(c));
            match self.vars.kind(c) {
                Kind::Number if numbers.len() < 2 => numbers.push(own),
                Kind::Number | Kind::Length | Kind::Percent | Kind::Word(_) if basis.is_none() => {
                    basis = Some(own);
                }
                _ if items.len() == 1 => {
                    let opened = self.opened(value)?;
                    let items: Vec<Component> = opened
                        .iter()
                        .filter(|c| !c.is_whitespace())
                        .cloned()
                        .collect();
                    return self.flex(&opened, &items, &text(&opened));
                }
                _ => return None,
            }
        }
        let grow = numbers.first().map_or("1", String::as_str);
        let shrink = numbers.get(1).map_or("1", String::as_str);
        all(grow, shrink, basis.as_deref().unwrap_or("0%"))
    }

    fn transition(&self, value: &[Component], whole: &str) -> Option<Declared> {
        const NAMES: [&str; 5] = [
            "transition-property",
            "transition-duration",
            "transition-timing-function",
            "transition-delay",
            "transition-behavior",
        ];
        if wide(whole) && whole != "initial" {
            return Some(NAMES.map(|n| (n.to_owned(), whole.to_owned())).to_vec());
        }
        let mut lists: [Vec<String>; 5] = Default::default();
        for part in value::split_commas(value) {
            let mut one = ["all", "0s", "ease", "0s", "normal"].map(str::to_owned);
            let mut times = 0;
            let items: Vec<&Component> = part.iter().filter(|c| !c.is_whitespace()).collect();
            for c in &items {
                let own = css::to_css(std::slice::from_ref(*c));
                match self.vars.kind(c) {
                    Kind::Time if times < 2 => {
                        one[1 + 2 * times] = own;
                        times += 1;
                    }
                    Kind::Easing => one[2] = own,
                    Kind::Word(w) if is_easing(&w) => one[2] = own,
                    Kind::Word(w) if w == "allow-discrete" || w == "normal" => one[4] = w,
                    Kind::Word(_) if own.starts_with("var(") => return None,
                    Kind::Word(w) => one[0] = unprefixed(&w).to_owned(),
                    _ if items.len() == 1 => {
                        let opened = self.opened(value)?;
                        return self.transition(&opened, &text(&opened));
                    }
                    _ => return None,
                }
            }
            for (list, one) in lists.iter_mut().zip(one) {
                list.push(one);
            }
        }
        let lists = lists.map(|l| listed(&l));
        Some(NAMES.map(str::to_owned).into_iter().zip(lists).collect())
    }

    fn animation(&self, value: &[Component], whole: &str) -> Option<Declared> {
        const NAMES: [&str; 8] = [
            "animation-name",
            "animation-duration",
            "animation-timing-function",
            "animation-delay",
            "animation-iteration-count",
            "animation-direction",
            "animation-fill-mode",
            "animation-play-state",
        ];
        if wide(whole) && whole != "initial" {
            return Some(NAMES.map(|n| (n.to_owned(), whole.to_owned())).to_vec());
        }
        let mut lists: [Vec<String>; 8] = Default::default();
        for part in value::split_commas(value) {
            let mut one =
                ["none", "0s", "ease", "0s", "1", "normal", "none", "running"].map(str::to_owned);
            let (mut times, mut named) = (0, false);
            let items: Vec<&Component> = part.iter().filter(|c| !c.is_whitespace()).collect();
            for c in &items {
                let own = css::to_css(std::slice::from_ref(*c));
                match self.vars.kind(c) {
                    Kind::Time if times < 2 => {
                        one[1 + 2 * times] = own;
                        times += 1;
                    }
                    Kind::Easing => one[2] = own,
                    Kind::Number => one[4] = own,
                    Kind::Word(w) => match w.as_str() {
                        // For no animation as for no filling, which is what they start with.
                        "none" => {}
                        "auto" if times == 0 => times = 1,
                        w if is_easing(w) => one[2] = own,
                        "infinite" => one[4] = w,
                        "normal" | "reverse" | "alternate" | "alternate-reverse" => one[5] = w,
                        "forwards" | "backwards" | "both" => one[6] = w,
                        "running" | "paused" => one[7] = w,
                        _ if !named => {
                            one[0] = own;
                            named = true;
                        }
                        _ => return None,
                    },
                    Kind::Text if !named => {
                        one[0] = own;
                        named = true;
                    }
                    _ if items.len() == 1 => {
                        let opened = self.opened(value)?;
                        return self.animation(&opened, &text(&opened));
                    }
                    _ => return None,
                }
            }
            for (list, one) in lists.iter_mut().zip(one) {
                list.push(one);
            }
        }
        let lists = lists.map(|l| listed(&l));
        Some(NAMES.map(str::to_owned).into_iter().zip(lists).collect())
    }

    /// Horizontal and vertical part of one position.
    fn position(&self, items: &[Component]) -> Option<(String, String)> {
        let own = |c: &Component| css::to_css(std::slice::from_ref(c));
        let word = |c: &Component| c.ident().map(str::to_ascii_lowercase);
        let vertical = |c: &Component| matches!(word(c).as_deref(), Some("top" | "bottom"));
        let known = |c: &Component| match self.vars.kind(c) {
            Kind::Word(w) => {
                matches!(w.as_str(), "left" | "right" | "top" | "bottom" | "center")
            }
            Kind::Length | Kind::Percent | Kind::Number => true,
            _ => false,
        };
        if !items.iter().all(known) {
            return None;
        }
        match items {
            [y] if vertical(y) => Some(("center".into(), own(y))),
            [x] => Some((own(x), "center".into())),
            [y, x] if vertical(y) || matches!(word(x).as_deref(), Some("left" | "right")) => {
                Some((own(x), own(y)))
            }
            [x, y] => Some((own(x), own(y))),
            [x, dx, y, dy] => Some((
                format!("{} {}", own(x), own(dx)),
                format!("{} {}", own(y), own(dy)),
            )),
            _ => None,
        }
    }

    fn background(&self, value: &[Component], whole: &str) -> Option<Declared> {
        const NAMES: [&str; 9] = [
            "background-color",
            "background-image",
            "background-position-x",
            "background-position-y",
            "background-size",
            "background-repeat",
            "background-attachment",
            "background-origin",
            "background-clip",
        ];
        if wide(whole) && whole != "initial" {
            return Some(NAMES.map(|n| (n.to_owned(), whole.to_owned())).to_vec());
        }
        let parts = value::split_commas(value);
        let mut color = "transparent".to_owned();
        let mut lists: [Vec<String>; 8] = Default::default();
        for (i, part) in parts.iter().enumerate() {
            let mut one = [
                "none",
                "0%",
                "0%",
                "auto",
                "repeat",
                "scroll",
                "padding-box",
                "border-box",
            ]
            .map(str::to_owned);
            let items: Vec<Component> = part
                .iter()
                .filter(|c| !c.is_whitespace())
                .cloned()
                .collect();
            if whole == "initial" {
                break;
            }
            let (mut place, mut size, mut repeat, mut boxes) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            let mut sizing = false;
            for c in &items {
                let own = css::to_css(std::slice::from_ref(c));
                if is_slash(c) {
                    sizing = true;
                    continue;
                }
                let kind = self.vars.kind(c);
                if sizing
                    && size.len() < 2
                    && match &kind {
                        Kind::Length | Kind::Percent | Kind::Number => true,
                        Kind::Word(w) => matches!(w.as_str(), "auto" | "cover" | "contain"),
                        _ => false,
                    }
                {
                    size.push(own);
                    continue;
                }
                match kind {
                    Kind::Color if i + 1 == parts.len() => color = own,
                    Kind::Image => one[0] = own,
                    Kind::Length | Kind::Percent | Kind::Number => place.push(c.clone()),
                    Kind::Word(w) => match w.as_str() {
                        "none" => {}
                        "left" | "right" | "top" | "bottom" | "center" => place.push(c.clone()),
                        "repeat" | "no-repeat" | "repeat-x" | "repeat-y" | "space" | "round" => {
                            repeat.push(w);
                        }
                        "scroll" | "fixed" | "local" => one[5] = w,
                        "border-box" | "padding-box" | "content-box" | "text" => boxes.push(w),
                        _ => return None,
                    },
                    _ if items.len() == 1 && parts.len() == 1 => {
                        let opened = self.opened(value)?;
                        return self.background(&opened, &text(&opened));
                    }
                    _ => return None,
                }
            }
            if !place.is_empty() {
                (one[1], one[2]) = self.position(&place)?;
            }
            if !size.is_empty() {
                one[3] = size.join(" ");
            }
            if !repeat.is_empty() {
                one[4] = repeat.join(" ");
            }
            match boxes.as_slice() {
                [] => {}
                [both] => (one[6], one[7]) = (both.clone(), both.clone()),
                [origin, clip] => (one[6], one[7]) = (origin.clone(), clip.clone()),
                _ => return None,
            }
            for (list, one) in lists.iter_mut().zip(one) {
                list.push(one);
            }
        }
        let start = [
            "none",
            "0%",
            "0%",
            "auto",
            "repeat",
            "scroll",
            "padding-box",
            "border-box",
        ];
        let mut out = vec![(NAMES[0].to_owned(), color)];
        for ((name, list), start) in NAMES[1..].iter().zip(&lists).zip(start) {
            let value = match list.is_empty() {
                true => start.to_owned(),
                false => listed(list),
            };
            out.push(((*name).to_owned(), value));
        }
        Some(out)
    }

    fn font(&self, value: &[Component], items: &[Component], whole: &str) -> Option<Declared> {
        // Every other part of a font, which the shorthand sets back.
        const RESET: &[(&str, &str)] = &[
            ("font-variant", "normal"),
            ("font-stretch", "normal"),
            ("font-kerning", "auto"),
            ("font-feature-settings", "normal"),
            ("font-variation-settings", "normal"),
            ("font-optical-sizing", "auto"),
            ("font-size-adjust", "none"),
        ];
        const NAMES: [&str; 5] = [
            "font-style",
            "font-weight",
            "font-size",
            "line-height",
            "font-family",
        ];
        // One that no rule of the site sets is where it starts anyway.
        let resets = |value: Option<&str>| -> Declared {
            RESET
                .iter()
                .filter(|(n, _)| self.declared.contains(*n))
                .map(|(n, v)| ((*n).to_owned(), value.unwrap_or(v).to_owned()))
                .collect()
        };
        if wide(whole) {
            let mut out: Declared = NAMES.map(|n| (n.to_owned(), whole.to_owned())).to_vec();
            out.extend(resets(Some(whole)));
            return Some(out);
        }
        let mut out = ["normal", "400", "", "normal", ""].map(str::to_owned);
        let mut stretch = None;
        let mut at = 0;
        for c in items {
            let own = css::to_css(std::slice::from_ref(c));
            match self.vars.kind(c) {
                Kind::Word(w) if w == "normal" => {}
                Kind::Word(w) if w == "italic" || w == "oblique" => out[0] = w,
                Kind::Word(w) if matches!(w.as_str(), "bold" | "bolder" | "lighter") => out[1] = w,
                Kind::Word(w) if w.ends_with("condensed") || w.ends_with("expanded") => {
                    stretch = Some(w);
                }
                Kind::Number => out[1] = own,
                Kind::Length | Kind::Percent => {
                    out[2] = own;
                    at += 1;
                    break;
                }
                _ if items.len() == 1 => {
                    let opened = self.opened(value)?;
                    let items: Vec<Component> = opened
                        .iter()
                        .filter(|c| !c.is_whitespace())
                        .cloned()
                        .collect();
                    return self.font(&opened, &items, &text(&opened));
                }
                _ => return None,
            }
            at += 1;
        }
        let mut rest = &items[at..];
        if out[2].is_empty() {
            return None;
        }
        if let [slash, height, after @ ..] = rest
            && is_slash(slash)
        {
            out[3] = css::to_css(std::slice::from_ref(height));
            rest = after;
        }
        // The family as it was written: its names may have spaces.
        let first = rest.first()?;
        let from = value
            .iter()
            .rposition(|c| std::ptr::eq(c, first))
            .or_else(|| {
                let skipped = items.len() - rest.len();
                let mut seen = 0;
                value.iter().position(|c| {
                    if c.is_whitespace() {
                        return false;
                    }
                    seen += 1;
                    seen == skipped + 1
                })
            })?;
        out[4] = text(&value[from..]);
        let mut all: Declared = NAMES.map(str::to_owned).into_iter().zip(out).collect();
        let mut resets = resets(None);
        if let Some(stretch) = stretch {
            resets.retain(|(n, _)| n != "font-stretch");
            resets.push(("font-stretch".into(), stretch));
        }
        all.extend(resets);
        Some(all)
    }

    /// What a value comes to on every element, for telling whether two are the same: variables of
    /// the theme put in, sums worked out.
    pub fn signature(&self, name: &str, value: &str) -> String {
        SIGNED.with_borrow_mut(|(id, known)| {
            if *id != self.id {
                *id = self.id;
                known.clear();
            }
            let key = (name.to_owned(), value.to_owned());
            if let Some(found) = known.get(&key) {
                return found.clone();
            }
            let out = self.sign(name, value);
            known.insert(key, out.clone());
            out
        })
    }

    /// With the sums worked out that can be.
    pub fn summed(&self, value: &[Component]) -> Vec<Component> {
        value.iter().map(|c| sums(c, &self.metrics)).collect()
    }

    fn with_constants(&self, value: &[Component], depth: usize) -> Vec<Component> {
        let mut out = Vec::with_capacity(value.len());
        for c in value {
            match c {
                Component::Func(name, inner) => {
                    let constant = match inner.iter().find(|c| !c.is_whitespace()) {
                        Some(Component::Tok(Tok::Ident(n)))
                            if name.eq_ignore_ascii_case("var") && depth < 12 =>
                        {
                            self.vars.constant(n)
                        }
                        _ => None,
                    };
                    match constant {
                        Some(v) => out.extend(self.with_constants(&css::trim(v), depth + 1)),
                        None => out.push(Component::Func(
                            name.clone(),
                            self.with_constants(inner, depth),
                        )),
                    }
                }
                Component::Paren(inner) => {
                    out.push(Component::Paren(self.with_constants(inner, depth)));
                }
                c => out.push(c.clone()),
            }
        }
        out
    }

    fn sign(&self, name: &str, value: &str) -> String {
        let value = css::trim(&self.with_constants(&css::parse_components(value), 0));
        let value: Vec<Component> = value.iter().map(|c| sums(c, &self.metrics)).collect();
        let alone = |c: &[Component]| signature(name, c, &self.metrics);
        match name {
            "transition-property" => {
                let names: Vec<String> = value::split_commas(&value)
                    .iter()
                    .map(|v| text(v))
                    .collect();
                let moving = self.moving(names.iter().map(String::as_str));
                return moving.into_iter().collect::<Vec<_>>().join(",");
            }
            "translate" | "scale" => {
                let mut parts: Vec<String> = value
                    .iter()
                    .filter(|c| !c.is_whitespace())
                    .map(|c| match c {
                        Component::Tok(Tok::Percentage { unit_value, .. }) if name == "scale" => {
                            value::fmt_num(f64::from(*unit_value))
                        }
                        Component::Tok(Tok::Number { value, .. }) if *value == 0.0 => "0".into(),
                        Component::Tok(Tok::Dimension { value, .. }) if *value == 0.0 => "0".into(),
                        Component::Tok(Tok::Percentage { unit_value, .. })
                            if *unit_value == 0.0 =>
                        {
                            "0".into()
                        }
                        c => alone(std::slice::from_ref(c)),
                    })
                    .collect();
                if name == "scale" && parts.len() == 2 && parts[0] == parts[1] {
                    parts.pop();
                }
                while name == "translate"
                    && parts.len() > 1
                    && parts.last().is_some_and(|p| p == "0")
                {
                    parts.pop();
                }
                return parts.join(" ");
            }
            "box-shadow" => {
                let nothing = |part: &[Component]| {
                    let items: Vec<String> = part
                        .iter()
                        .filter(|c| !c.is_whitespace())
                        .map(|c| css::to_css(std::slice::from_ref(c)))
                        .collect();
                    matches!(
                        items.iter().map(String::as_str).collect::<Vec<_>>()[..],
                        ["0", "0", "#0000"]
                    )
                };
                let parts: Vec<Vec<Component>> = value::split_commas(&value)
                    .into_iter()
                    .filter(|p| !nothing(p) && text(p) != "none")
                    .collect();
                let mut joined = Vec::new();
                for part in &parts {
                    if !joined.is_empty() {
                        joined.push(Component::Tok(Tok::Comma));
                    }
                    joined.extend(part.iter().cloned());
                }
                return match joined.is_empty() {
                    true => "none".into(),
                    false => alone(&joined),
                };
            }
            n if n.ends_with("-radius") => {
                // From here on the corner is round whatever the size.
                if let Some(px) = eval::to_px(&value, &self.metrics)
                    && px >= 999.0
                {
                    return "round".into();
                }
            }
            _ => {}
        }
        // The same thing in several words.
        let word = text(&value);
        if name == "aspect-ratio" {
            return word.replace(' ', "");
        }
        if name.starts_with("grid-") && word.contains("minmax(0,") {
            return self.sign(name, &word.replace("minmax(0,", "minmax(0px,"));
        }
        match (name, word.as_str()) {
            (_, "currentColor") => return "currentcolor".into(),
            ("transform-origin" | "perspective-origin", "center" | "center center" | "50% 50%") => {
                return "center".into();
            }
            ("transform-origin", "top left" | "left top" | "0 0" | "0px 0px" | "0% 0%") => {
                return "top left".into();
            }
            ("transform-origin", "left center" | "0% 50%" | "0 50%" | "left") => {
                return "left".into();
            }
            ("transform-origin", "right center" | "100% 50%" | "100%" | "right") => {
                return "right".into();
            }
            ("transform-origin", "top" | "top center" | "center top" | "50% 0%" | "50% 0") => {
                return "top".into();
            }
            ("transform-origin", "bottom" | "bottom center" | "center bottom" | "50% 100%") => {
                return "bottom".into();
            }
            ("object-position", "center" | "center center" | "50% 50%" | "50%") => {
                return "center".into();
            }
            ("background-position-x" | "background-position-y", "center" | "50%") => {
                return "center".into();
            }
            ("justify-content" | "align-items" | "align-content" | "align-self", "start") => {
                return "start".into();
            }
            _ => {}
        }
        alone(&value)
    }

    /// A length that is the same on every element, in pixels.
    pub fn px(&self, name: &str, value: &str) -> Option<f64> {
        let value = css::trim(&self.with_constants(&css::parse_components(value), 0));
        let [one] = value.as_slice() else {
            return None;
        };
        match sums(one, &self.metrics) {
            Component::Tok(Tok::Number { value, .. }) if value == 0.0 && name != "line-height" => {
                Some(0.0)
            }
            Component::Tok(Tok::Dimension { value, unit, .. }) => match unit.as_str() {
                "px" => Some(f64::from(value)),
                "rem" => Some(f64::from(value) * self.metrics.root_font_size),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn same(&self, name: &str, a: &str, b: &str) -> bool {
        a == b || self.signature(name, a) == self.signature(name, b)
    }
}

/// `margin-inline-start` as the side it is where lines run from left to right.
fn physical(name: &str) -> Option<String> {
    let (rest, side) = [
        ("inline-start", "left"),
        ("inline-end", "right"),
        ("block-start", "top"),
        ("block-end", "bottom"),
    ]
    .iter()
    .find_map(|(logical, side)| Some((name.strip_suffix(logical)?, *side)))?;
    match rest {
        "margin-" | "padding-" | "scroll-margin-" | "scroll-padding-" => {
            Some(format!("{rest}{side}"))
        }
        "inset-" => Some(side.to_owned()),
        _ => None,
    }
}

fn on_side(side: &str, line: &[String; 3]) -> Declared {
    ["width", "style", "color"]
        .iter()
        .zip(line)
        .map(|(kind, value)| (format!("border-{side}-{kind}"), value.clone()))
        .collect()
}

fn is_easing(word: &str) -> bool {
    matches!(
        word,
        "ease" | "linear" | "ease-in" | "ease-out" | "ease-in-out" | "step-start" | "step-end"
    )
}

/// A list, or the one value that all of it is.
fn listed(list: &[String]) -> String {
    match list.first() {
        Some(first) if list.iter().all(|v| v == first) => first.clone(),
        _ => list.join(", "),
    }
}

/// Work out the sums in a value that are of one unit, or of a length and a percentage.
fn sums(c: &Component, metrics: &Metrics) -> Component {
    match c {
        Component::Func(name, inner) if name.eq_ignore_ascii_case("calc") => {
            let Some(sum) = linear(inner, metrics) else {
                let inner = inner.iter().map(|c| sums(c, metrics)).collect();
                return Component::Func(name.clone(), inner);
            };
            let units: Vec<(&String, &f64)> = sum.iter().filter(|(_, v)| **v != 0.0).collect();
            let part = |unit: &str, v: f64| match unit {
                "" => format!("{}", v as f32),
                "%" => format!("{}%", thousandths(v)),
                unit => format!("{}{unit}", v as f32),
            };
            let written = match units.as_slice() {
                [] => "0px".to_owned(),
                [(unit, v)] => part(unit, **v),
                all => {
                    let parts: Vec<String> = all.iter().map(|(u, v)| part(u, **v)).collect();
                    format!("calc({})", parts.join(" + "))
                }
            };
            css::parse_components(&written)
                .into_iter()
                .next()
                .unwrap_or_else(|| c.clone())
        }
        Component::Func(name, inner) => {
            let inner = inner.iter().map(|c| sums(c, metrics)).collect();
            Component::Func(name.clone(), inner)
        }
        Component::Tok(Tok::Percentage { unit_value, .. }) => {
            let written = format!("{}%", thousandths(f64::from(*unit_value) * 100.0));
            let one = css::parse_components(&written).into_iter().next();
            one.unwrap_or_else(|| c.clone())
        }
        c => c.clone(),
    }
}

/// A percentage as exact as anyone can see: `66.6667%` is two thirds.
fn thousandths(v: f64) -> f32 {
    ((v * 1000.0).round() / 1000.0) as f32
}

type Sum = BTreeMap<String, f64>;

/// A sum of products as a coefficient per unit; `""` is a plain number.
fn linear(inner: &[Component], metrics: &Metrics) -> Option<Sum> {
    let items: Vec<&Component> = inner.iter().filter(|c| !c.is_whitespace()).collect();
    let mut total: Sum = Sum::new();
    let mut term: Option<Sum> = None;
    let mut sign = 1.0;
    let mut operator = None;
    let add = |total: &mut Sum, term: Sum, sign: f64| {
        for (unit, v) in term {
            *total.entry(unit).or_default() += sign * v;
        }
    };
    for c in items {
        if let Component::Tok(Tok::Delim(op)) = c {
            match op {
                '+' | '-' => {
                    add(&mut total, term.take()?, sign);
                    sign = if *op == '-' { -1.0 } else { 1.0 };
                }
                '*' | '/' => operator = Some(*op),
                _ => return None,
            }
            continue;
        }
        let of = |unit: &str, v: f64| Some(Sum::from([(unit.to_owned(), v)]));
        let own = match c {
            Component::Tok(Tok::Number { value, .. }) => of("", f64::from(*value)),
            Component::Tok(Tok::Percentage { unit_value, .. }) => {
                of("%", f64::from(*unit_value) * 100.0)
            }
            Component::Tok(Tok::Ident(i)) if i == "infinity" => of("", 1e9),
            Component::Tok(Tok::Dimension { value, unit, .. }) => match unit.as_str() {
                "rem" => of("px", f64::from(*value) * metrics.root_font_size),
                "ms" => of("s", f64::from(*value) / 1000.0),
                unit => of(unit, f64::from(*value)),
            },
            Component::Paren(inner) => linear(inner, metrics),
            Component::Func(name, inner) if name.eq_ignore_ascii_case("calc") => {
                linear(inner, metrics)
            }
            _ => None,
        }?;
        term = Some(match (term.take(), operator.take()) {
            (None, None) => own,
            (Some(left), Some(op)) => {
                let number = |s: &Sum| match s.len() {
                    1 => s.get("").copied(),
                    _ => None,
                };
                let (sum, by) = match (number(&left), number(&own)) {
                    (_, Some(n)) if op == '/' && n != 0.0 => (left, 1.0 / n),
                    (_, Some(n)) if op == '*' => (left, n),
                    (Some(n), _) if op == '*' => (own, n),
                    _ => return None,
                };
                sum.into_iter().map(|(u, v)| (u, v * by)).collect()
            }
            _ => return None,
        });
    }
    add(&mut total, term?, sign);
    Some(total)
}

const CONTROLS: &[&str] = &[
    "button", "input", "select", "textarea", "option", "optgroup", "fieldset", "legend", "dialog",
    "progress", "meter", "details", "summary", "hr", "marquee", "mark", "output", "datalist",
    "menu", "frameset", "frame",
];
const REPLACED: &[&str] = &[
    "img", "video", "audio", "canvas", "iframe", "embed", "object", "svg", "html", "body",
];
const TABLES: &[&str] = &[
    "table", "thead", "tbody", "tfoot", "tr", "td", "th", "col", "colgroup", "caption",
];
const DRAWN: &[&str] = &[
    "path",
    "g",
    "circle",
    "rect",
    "line",
    "polyline",
    "polygon",
    "ellipse",
    "text",
    "tspan",
    "use",
    "defs",
    "symbol",
    "mask",
    "clippath",
    "clipPath",
    "lineargradient",
    "linearGradient",
    "radialgradient",
    "radialGradient",
    "stop",
    "image",
    "foreignobject",
    "foreignObject",
    "pattern",
    "marker",
    "filter",
    "textpath",
    "textPath",
    "title",
    "desc",
];
const WITH_MARGIN: &[&str] = &[
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "dl",
    "dd",
    "figure",
    "blockquote",
    "pre",
    "body",
    "hr",
    "menu",
    "dir",
    "search",
    "listing",
    "xmp",
    "plaintext",
];
const WITH_PADDING: &[&str] = &["ul", "ol", "menu", "dir"];

/// The value a property has without any declaration, on elements of a kind that the browser's own
/// stylesheet gives none.
pub fn start(atom: &str, tag: &str) -> Option<&'static str> {
    let drawn = DRAWN.contains(&tag);
    let made = tag.starts_with("::") && !matches!(tag, "::before" | "::after");
    // Attributes of a drawing are declarations too.
    if !drawn && tag != "svg" {
        let always = match atom {
            "transform" | "translate" | "scale" | "rotate" | "filter" | "backdrop-filter"
            | "clip-path" | "perspective" | "box-shadow" => Some("none"),
            "transform-style" => Some("flat"),
            "mix-blend-mode" => Some("normal"),
            "will-change" | "z-index" | "isolation" => Some("auto"),
            "float" | "clear" => Some("none"),
            "opacity" => Some("1"),
            "order" => Some("0"),
            _ => None,
        };
        if always.is_some() {
            return always;
        }
    }
    let common = match atom {
        "transition-property" => Some("all"),
        "transition-duration" | "transition-delay" | "animation-duration" | "animation-delay" => {
            Some("0s")
        }
        "transition-timing-function" | "animation-timing-function" => Some("ease"),
        "transition-behavior" | "animation-direction" => Some("normal"),
        "animation-name" | "animation-fill-mode" => Some("none"),
        "animation-iteration-count" => Some("1"),
        "animation-play-state" => Some("running"),
        "animation-timeline" => Some("auto"),
        "animation-range-start" | "animation-range-end" => Some("normal"),
        "animation" | "transition" => Some("none"),
        "background-image" => Some("none"),
        "background-position-x" | "background-position-y" => Some("0%"),
        "background-size" => Some("auto"),
        "background-repeat" => Some("repeat"),
        "background-attachment" => Some("scroll"),
        "background-origin" => Some("padding-box"),
        "background-clip" => Some("border-box"),
        "flex-grow" => Some("0"),
        "flex-shrink" => Some("1"),
        "flex-basis" => Some("auto"),
        "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end" => Some("auto"),
        "grid-template-columns" | "grid-template-rows" | "grid-template-areas" => Some("none"),
        "align-self" | "justify-self" => Some("auto"),
        "container-type" => Some("normal"),
        "container-name" => Some("none"),
        _ => None,
    };
    if common.is_some() {
        return common;
    }
    if made || drawn || CONTROLS.contains(&tag) || REPLACED.contains(&tag) || TABLES.contains(&tag)
    {
        return None;
    }
    if atom.starts_with("margin-") {
        return (!WITH_MARGIN.contains(&tag)).then_some("0px");
    }
    if atom.starts_with("padding-") {
        return (!WITH_PADDING.contains(&tag)).then_some("0px");
    }
    if let Some(side) = atom.strip_prefix("border-") {
        return match side {
            s if s.ends_with("-width") => Some("medium"),
            s if s.ends_with("-style") => Some("none"),
            s if s.ends_with("-color") => Some("currentcolor"),
            s if s.ends_with("-radius") => Some("0px"),
            _ => None,
        };
    }
    match atom {
        "background-color" => Some("transparent"),
        "overflow-x" | "overflow-y" => Some("visible"),
        "width" | "height" | "min-width" | "min-height" | "top" | "right" | "bottom" | "left"
        | "z-index" | "isolation" => Some("auto"),
        "max-width" | "max-height" | "float" | "clear" => Some("none"),
        "position" => Some("static"),
        "opacity" => Some("1"),
        "align-items" | "align-content" | "justify-content" | "justify-items" => Some("normal"),
        "flex-direction" => Some("row"),
        "flex-wrap" => Some("nowrap"),
        "row-gap" | "column-gap" => Some("normal"),
        "vertical-align" => (!matches!(tag, "sub" | "sup")).then_some("baseline"),
        "text-decoration-line" => {
            let line = ["a", "u", "ins", "s", "strike", "del", "abbr"];
            (!line.contains(&tag)).then_some("none")
        }
        "text-decoration-style" => (tag != "abbr").then_some("solid"),
        "text-decoration-color" => Some("currentcolor"),
        "text-decoration-thickness" => Some("auto"),
        _ => None,
    }
}

fn nothing(v: &str) -> bool {
    matches!(v, "0" | "0px" | "0rem" | "0em")
}

/// Is a side's border not there?
fn unseen(decls: &BTreeMap<String, String>, side: &str, tag: &str) -> bool {
    let of = |kind: &str| decls.get(&format!("border-{side}-{kind}"));
    match (of("width"), of("style")) {
        (Some(w), _) if nothing(w) => true,
        (_, Some(s)) => s == "none" || s == "hidden",
        (_, None) => start(&format!("border-{side}-style"), tag).is_some(),
    }
}

/// Is a longhand without effect beside the others? `None` for one that matters.
pub fn idle(decls: &BTreeMap<String, String>, atom: &str, tag: &str) -> bool {
    if let Some(rest) = atom.strip_prefix("border-")
        && let Some((side, kind)) = rest.split_once('-')
        && SIDES.contains(&side)
        && matches!(kind, "style" | "color")
    {
        return unseen(decls, side, tag);
    }
    if tag.starts_with("::") && atom != "content" && !generated(decls) {
        return matches!(tag, "::before" | "::after");
    }
    match atom {
        "outline-width" | "outline-color" => {
            let style = decls.get("outline-style").map(String::as_str);
            style == Some("none") || decls.get("outline-width").is_some_and(|w| nothing(w))
        }
        a if a.starts_with("animation-") && a != "animation-name" => {
            decls.get("animation-name").is_none_or(|n| n == "none")
        }
        a if a.starts_with("transition-") && a != "transition-property" => still(decls),
        "text-decoration-style" | "text-decoration-color" | "text-decoration-thickness" => {
            match decls.get("text-decoration-line") {
                Some(line) => line == "none",
                None => start("text-decoration-line", tag).is_some(),
            }
        }
        _ => false,
    }
}

/// Do transitions take no time?
fn still(decls: &BTreeMap<String, String>) -> bool {
    // Pages turn motion off with a time that is over at once: `0.01ms`.
    let over = |time: &str| {
        value::split_commas(&css::parse_components(time))
            .iter()
            .all(|t| matches!(t.as_slice(), [one] if value::parse_time(one).is_some_and(|ms| ms < 1.0)))
    };
    let none = |p: &str| decls.get(p).is_none_or(|t| over(t));
    decls
        .get("transition-property")
        .is_some_and(|p| p == "none")
        || none("transition-duration") && none("transition-delay")
}

/// Does a `::before` have a box?
fn generated(decls: &BTreeMap<String, String>) -> bool {
    let content = decls.get("content");
    content.is_some_and(|c| !matches!(c.as_str(), "none" | "normal" | "initial" | "inherit"))
}

impl Normal {
    /// Leave out what has no effect.
    fn simplify(&self, decls: &mut BTreeMap<String, String>, tag: &str) {
        if matches!(tag, "::before" | "::after") {
            if !generated(decls) {
                decls.clear();
                decls.insert("content".into(), "none".into());
                return;
            }
            // Block or not makes no difference to a box that is taken out of the flow.
            let placed = decls
                .get("position")
                .is_some_and(|p| p == "absolute" || p == "fixed");
            if placed && decls.get("display").is_some_and(|d| d == "block") {
                decls.remove("display");
            }
        }
        // Of two spans the second one says nothing.
        for axis in ["column", "row"] {
            let end = format!("grid-{axis}-end");
            let spans = |p: &str| decls.get(p).is_some_and(|v| v.starts_with("span "));
            if spans(&format!("grid-{axis}-start")) && spans(&end) {
                decls.remove(&end);
            }
        }
        for side in SIDES {
            if unseen(decls, side, tag) {
                for kind in ["width", "style", "color"] {
                    decls.remove(&format!("border-{side}-{kind}"));
                }
                if start(&format!("border-{side}-style"), tag).is_none() {
                    decls.insert(format!("border-{side}-width"), "0px".into());
                }
            }
        }
        if still(decls) {
            decls.retain(|p, _| !p.starts_with("transition-"));
        }
        if decls.get("outline-width").is_some_and(|w| nothing(w)) {
            decls.insert("outline-style".into(), "none".into());
        }
        if decls.get("animation-name").is_some_and(|n| n == "none") {
            decls.remove("animation-name");
        }
        let gone: Vec<String> = decls
            .iter()
            .filter(|(p, v)| {
                let v = v.as_str();
                let at_start = start(p, tag).is_some_and(|s| {
                    v == "initial" || self.same(p, s, v) || (s == "0px" && nothing(v))
                });
                at_start || idle(decls, p, tag)
            })
            .map(|(p, _)| p.clone())
            .collect();
        for p in gone {
            decls.remove(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::classes::tests::speller;
    use super::*;

    fn normal(css: &str, tag: &str) -> Vec<String> {
        let speller = speller(
            "--spacing: 4px; --line: 1px solid #ccc; --gone: 0s",
            Some(4.0),
        );
        let mut layer = Layer::default();
        for d in css::parse_declarations(css) {
            layer.order.retain(|o| *o != d.name);
            layer.order.push(d.name.clone());
            layer.decls.insert(d.name, text(&d.value));
        }
        let out = speller.normal.layer(&layer, tag).decls.into_iter();
        out.map(|(p, v)| format!("{p}: {v}")).collect()
    }

    #[test]
    fn shorthands_are_their_longhands_and_what_says_nothing_is_left_out() {
        for (css, tag, expected) in [
            (
                "background: red; background-color: blue",
                "div",
                &["background-color: blue"][..],
            ),
            // What the browser does anyway.
            ("opacity: 1; z-index: auto; float: none", "div", &[]),
            ("width: 66.6667%", "div", &["width: 66.6667%"]),
            ("aspect-ratio: 16 / 9", "div", &["aspect-ratio: 16 / 9"]),
        ] {
            assert_eq!(normal(css, tag), expected, "{css}");
        }
    }
}
