//! What several pieces of markup have in common, as one piece with props where they differ.
use super::tree::{Attr, Code, Decl, Element, Mark, Node, Piece, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The type of a prop.
#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Text,
    /// One of these texts: React knows no others for the attribute.
    Words(BTreeSet<String>),
    Flag,
    Number,
    Css,
    Nodes,
    Raw(String),
}

impl Ty {
    pub fn written(&self) -> String {
        match self {
            Ty::Text => "string".into(),
            Ty::Words(words) => {
                let words = words
                    .iter()
                    .map(|w| crate::semantic::emit::ts_string_lit(w));
                words.collect::<Vec<_>>().join(" | ")
            }
            Ty::Flag => "boolean".into(),
            Ty::Number => "number".into(),
            Ty::Css => "React.CSSProperties".into(),
            Ty::Nodes => "ReactNode".into(),
            Ty::Raw(t) => t.clone(),
        }
    }

    /// One type for what has either, if a prop can.
    fn or(self, other: Ty) -> Option<Ty> {
        Some(match (self, other) {
            (a, b) if a == b => a,
            (Ty::Words(mut a), Ty::Words(b)) => {
                a.extend(b);
                Ty::Words(a)
            }
            (Ty::Nodes, Ty::Text | Ty::Words(_)) | (Ty::Text | Ty::Words(_), Ty::Nodes) => {
                Ty::Nodes
            }
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    pub name: String,
    pub ty: Ty,
    pub optional: bool,
    /// It stands among other classes, where nothing is an empty text.
    pub in_class: bool,
}

/// What one piece has where the others have something else.
#[derive(Debug, Clone, PartialEq)]
pub enum Given {
    Str(String),
    Flag,
    Code(Code),
    /// A prop of the component that the piece stands in.
    Slot(String),
    Class {
        extra: String,
        slot: String,
    },
    Nodes(Vec<Node>),
}

/// Where a difference is, for its name.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Attr(String),
    Text,
    Nodes,
    /// A variable that all of them read where they stand.
    Local(String),
}

#[derive(Debug, Clone)]
pub struct Found {
    pub place: Place,
    /// The elements it is in, from the outside.
    pub around: Vec<(String, Mark)>,
    pub ty: Ty,
    pub values: Vec<Option<Given>>,
    pub in_class: bool,
}

/// Where a piece stands.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    pub scope: &'a BTreeMap<String, Decl>,
    pub props: &'a [Prop],
    /// The pages that show it.
    pub routes: &'a BTreeSet<String>,
}

impl Around<'_> {
    /// Does a link lead to a page that is not shown where it stands?
    fn is_elsewhere(&self, e: &Element) -> bool {
        e.str("href")
            .is_some_and(|href| !self.routes.contains(path(href)))
    }
}

impl Around<'_> {
    /// Does a link lead to the one page that is shown where it stands?
    fn is_current(&self, e: &Element) -> bool {
        self.routes.len() == 1 && e.str("href").is_some() && !self.is_elsewhere(e)
    }
}

/// The props of the components that this pass has made, by name.
pub type Made<'a> = &'a dyn Fn(&str) -> Option<&'a [Prop]>;

pub struct Unified {
    /// Slots are called `§0`, `§1`… until they have names.
    pub root: Element,
    pub slots: Vec<Found>,
    /// How many elements all of them have, and how many the largest has.
    pub shared: usize,
    pub all: usize,
    /// How many of their classes are the same.
    pub classes: (usize, usize),
}

impl Unified {
    /// How much alike they are, from 0 to 1.
    pub fn alike(&self) -> f64 {
        let part = |a: usize, b: usize| if b == 0 { 1.0 } else { a as f64 / b as f64 };
        part(self.shared, self.all).min(part(self.classes.0, self.classes.1))
    }
}

pub fn placeholder(i: usize) -> String {
    format!("§{i}")
}

/// A path as the browser may write it: with or without a slash at its end.
pub fn path(href: &str) -> &str {
    match href.trim_end_matches('/') {
        "" if href.starts_with('/') => "/",
        path => path,
    }
}

pub fn count(e: &Element) -> usize {
    let mut n = 0;
    e.each(&mut |e| n += usize::from(!e.tag.is_empty()));
    n
}

/// Every element, but not what is handed to a component that this pass made: that is as
/// different from call to call as its other props.
pub fn each_own<'a>(e: &'a Element, made: Made<'_>, f: &mut dyn FnMut(&'a Element)) {
    if made(&e.tag).is_some() {
        return f(e);
    }
    if !e.tag.is_empty() {
        f(e);
    }
    for a in &e.attrs {
        match &a.value {
            Value::Code(c) => c.elements().for_each(|e| each_own(e, made, f)),
            Value::Nodes(n) => own_nodes(n, made, f),
            _ => {}
        }
    }
    own_nodes(&e.children, made, f);
}

fn own_nodes<'a>(nodes: &'a [Node], made: Made<'_>, f: &mut dyn FnMut(&'a Element)) {
    for n in nodes {
        match n {
            Node::Element(e) => each_own(e, made, f),
            Node::Code(c) => c.elements().for_each(|e| each_own(e, made, f)),
            Node::Text(_) | Node::Slot(_) => {}
        }
    }
}

struct Unifier<'a> {
    around: &'a [Around<'a>],
    made: Made<'a>,
    slots: Vec<Found>,
    classes: (usize, usize),
    path: Vec<(String, Mark)>,
}

/// Attributes that take any text, as React types them.
const WIDE: &[&str] = &[
    "href",
    "src",
    "srcSet",
    "sizes",
    "alt",
    "title",
    "id",
    "d",
    "viewBox",
    "width",
    "height",
    "fill",
    "stroke",
    "points",
    "transform",
    "placeholder",
    "name",
    "value",
    "defaultValue",
    "htmlFor",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x",
    "y",
    "x1",
    "x2",
    "y1",
    "y2",
    "offset",
    "stopColor",
    "strokeWidth",
    "opacity",
    "clipPath",
    "mask",
    "filter",
    "poster",
    "dateTime",
    "cite",
    "lang",
    "target",
    "rel",
    "action",
    "label",
    "slot",
    "className",
    "media",
    "type",
    "role",
];

/// Attributes that a component of the project hands on as they are.
const HANDED_ON: &[&str] = &["className", "style", "href", "value", "id", "title"];

fn text_type(name: &str, tag: &str) -> Ty {
    let of_browser = |n: &str| {
        n.starts_with("data-")
            || matches!(
                n,
                "aria-label"
                    | "aria-labelledby"
                    | "aria-describedby"
                    | "aria-controls"
                    | "aria-description"
                    | "aria-roledescription"
                    | "aria-valuetext"
                    | "aria-owns"
                    | "aria-details"
            )
    };
    let narrow = matches!((tag, name), ("button", "type") | (_, "role"));
    match !narrow && (WIDE.contains(&name) || of_browser(name)) {
        true => Ty::Text,
        false => Ty::Words(BTreeSet::new()),
    }
}

fn is_text(n: &Node) -> bool {
    matches!(n, Node::Text(_) | Node::Slot(_))
}

fn tokens(e: &Element) -> Vec<&str> {
    match e.attr("className") {
        Some(Value::Str(s) | Value::Class { base: s, .. }) => s.split_whitespace().collect(),
        // As it looks on most pages.
        Some(Value::CurrentClass { base, other, .. }) => base
            .split_whitespace()
            .chain(other.split_whitespace())
            .collect(),
        _ => Vec::new(),
    }
}

/// Does markup show a prop of the component that it stands in?
fn reads_props(nodes: &[Node]) -> bool {
    let slot = |n: &Node| matches!(n, Node::Slot(_));
    let mut found = nodes.iter().any(slot);
    super::tree::each(nodes, &mut |e| {
        found |= e.children.iter().any(slot)
            || e.attrs.iter().any(|a| match &a.value {
                Value::Slot(_) | Value::Class { .. } => true,
                Value::Nodes(n) => n.iter().any(slot),
                _ => false,
            });
    });
    found
}

/// Could the two be one piece of markup with something different in it?
fn kin(a: &Node, b: &Node) -> bool {
    match (a, b) {
        (Node::Element(a), Node::Element(b)) => {
            if a.tag != b.tag {
                return false;
            }
            let (a, b) = (tokens(a), tokens(b));
            let both = a.iter().filter(|t| b.contains(t)).count();
            a.is_empty() && b.is_empty() || 2 * both >= a.len().max(b.len())
        }
        (Node::Code(a), Node::Code(b)) => a == b,
        (a, b) => is_text(a) && is_text(b),
    }
}

/// The places of a longest common run, in order.
fn common(a: &[&Node], b: &[&Node]) -> Vec<(usize, usize)> {
    if a.len() == b.len() && a.iter().zip(b).all(|(a, b)| kin(a, b)) {
        return (0..a.len()).map(|i| (i, i)).collect();
    }
    let mut best = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    let same: Vec<Vec<bool>> = (a.iter())
        .map(|a| b.iter().map(|b| kin(a, b)).collect())
        .collect();
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i][j] = match same[i][j] {
                true => best[i + 1][j + 1] + 1,
                false => best[i + 1][j].max(best[i][j + 1]),
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() && j < b.len() {
        if same[i][j] {
            out.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[i + 1][j] >= best[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

impl<'a> Unifier<'a> {
    fn prop(&self, k: usize, slot: &str) -> Option<&'a Prop> {
        self.around[k].props.iter().find(|p| p.name == slot)
    }

    /// A new slot, or the one that has the same values already. `None` if no prop can hold them.
    fn slot(
        &mut self,
        place: Place,
        values: Vec<Option<Given>>,
        ty: impl Fn(&Given) -> Option<Ty>,
        in_class: bool,
    ) -> Option<String> {
        let mut whole: Option<Ty> = None;
        for (k, value) in values.iter().enumerate() {
            let Some(value) = value else { continue };
            let own = match value {
                Given::Slot(name) => self.prop(k, name)?.ty.clone(),
                Given::Class { .. } => Ty::Text,
                value => ty(value)?,
            };
            whole = Some(match whole {
                Some(whole) => whole.or(own)?,
                None => own,
            });
        }
        let ty = whole?;
        let is_text =
            |f: &Found| matches!(f.ty, Ty::Text) && !f.in_class && !matches!(f.place, Place::Nodes);
        let known = (self.slots.iter()).position(|f| {
            values.len() > 1 && !in_class && ty == Ty::Text && is_text(f) && f.values == values
        });
        let at = known.unwrap_or(self.slots.len());
        // What is shown names it better than the attribute that says the same.
        if let Some(known) = known.map(|i| &mut self.slots[i])
            && matches!((&known.place, &place), (Place::Attr(_), Place::Text))
        {
            (known.place, known.around) = (place, self.path.clone());
        } else if known.is_none() {
            self.slots.push(Found {
                place,
                around: self.path.clone(),
                ty,
                values,
                in_class,
            });
        }
        Some(placeholder(at))
    }

    fn element(&mut self, all: &[&Element]) -> Option<Element> {
        let before = (self.slots.len(), self.classes, self.path.len());
        let out = self.try_element(all);
        self.path.truncate(before.2);
        if out.is_none() {
            self.slots.truncate(before.0);
            self.classes = before.1;
        }
        out
    }

    fn try_element(&mut self, all: &[&Element]) -> Option<Element> {
        let first = all[0];
        if all.iter().any(|e| e.tag != first.tag) {
            return None;
        }
        self.path.push((first.tag.clone(), first.mark));
        let mut out = Element::new(&first.tag);
        out.mark = first.mark;
        let mut names: Vec<&str> = Vec::new();
        for e in all {
            let spreads: Vec<&Attr> = e.attrs.iter().filter(|a| a.name == "...").collect();
            let of_first = first.attrs.iter().filter(|a| a.name == "...");
            if !spreads.into_iter().eq(of_first) {
                return None;
            }
            for (i, a) in e.attrs.iter().enumerate() {
                if a.name != "..." && !names.contains(&a.name.as_str()) {
                    // Next to the one it follows.
                    let after = i.checked_sub(1).map(|i| e.attrs[i].name.as_str());
                    let at = after.and_then(|a| names.iter().position(|n| *n == a));
                    names.insert(at.map_or(names.len().min(i), |at| at + 1), &a.name);
                }
            }
        }
        for name in names {
            let values: Vec<Option<&Value>> = all.iter().map(|e| e.attr(name)).collect();
            let value = match name {
                "className" => self.class(all, &values)?,
                _ => Some(self.value(all, name, &values)?),
            };
            out.attrs.extend(value.map(|value| Attr {
                name: name.to_owned(),
                value,
            }));
        }
        let spreads = first.attrs.iter().filter(|a| a.name == "...");
        out.attrs.extend(spreads.cloned());
        let lists: Vec<Vec<&Node>> = all.iter().map(|e| e.children.iter().collect()).collect();
        out.children = self.children(&lists)?;
        Some(out)
    }

    fn class(&mut self, all: &[&Element], values: &[Option<&Value>]) -> Option<Option<Value>> {
        let words: Vec<Vec<&str>> = all.iter().map(|e| tokens(e)).collect();
        let slots: Vec<Option<&String>> = (values.iter())
            .map(|v| match v {
                Some(Value::Slot(slot) | Value::Class { slot, .. }) => Some(slot),
                _ => None,
            })
            .collect();
        if (values.iter()).any(|v| matches!(v, Some(Value::Code(_) | Value::Flag))) {
            let same = values.iter().all(|v| *v == values[0]);
            return same.then(|| values[0].cloned());
        }
        let common: Vec<&str> = (words[0].iter())
            .filter(|w| words.iter().all(|other| other.contains(w)))
            .copied()
            .collect();
        let most = words.iter().map(Vec::len).max().unwrap_or(0);
        self.classes.0 += common.len();
        self.classes.1 += most;
        let base = common.join(" ");
        if let Some(current) = (values.iter().flatten()).find(|v| v.is_current()) {
            let same = words.iter().all(|w| w.len() == common.len());
            let Value::CurrentClass { said, other, .. } = current else {
                return None;
            };
            let fits = values.iter().enumerate().all(|(k, v)| match v {
                Some(Value::CurrentClass {
                    said: s, other: o, ..
                }) => (s, o) == (said, other),
                Some(Value::Str(_)) | None => self.around[k].is_elsewhere(all[k]),
                Some(_) => false,
            });
            return (same && fits).then(|| Some((*current).clone()));
        }
        let given: Vec<Option<Given>> = (words.iter().zip(&slots))
            .map(|(own, slot)| {
                let extra: Vec<&str> = own
                    .iter()
                    .filter(|w| !common.contains(w))
                    .copied()
                    .collect();
                let extra = extra.join(" ");
                match (extra.is_empty(), slot) {
                    (true, None) => None,
                    (true, Some(slot)) => Some(Given::Slot((*slot).clone())),
                    (false, None) => Some(Given::Str(extra)),
                    (false, Some(slot)) => Some(Given::Class {
                        extra,
                        slot: (*slot).clone(),
                    }),
                }
            })
            .collect();
        if given.iter().all(Option::is_none) {
            return Some((!base.is_empty()).then_some(Value::Str(base)));
        }
        let place = Place::Attr("className".into());
        let slot = self.slot(place, given, |_| Some(Ty::Text), !base.is_empty())?;
        Some(Some(match base.is_empty() {
            true => Value::Slot(slot),
            false => Value::Class { base, slot },
        }))
    }

    fn value(&mut self, all: &[&Element], name: &str, values: &[Option<&Value>]) -> Option<Value> {
        let scoped = |v: &Option<&Value>| match v {
            Some(Value::Slot(_)) => true,
            Some(Value::Nodes(nodes)) => reads_props(nodes),
            _ => false,
        };
        if values.iter().all(|v| *v == values[0]) && !values.iter().any(scoped) {
            return values[0].cloned();
        }
        if let Some(said) = values.iter().flatten().find_map(|v| match v {
            Value::Current(said) => Some(said),
            _ => None,
        }) {
            // The others lead to pages that are not shown where they stand.
            let elsewhere = |(k, v): (usize, &Option<&Value>)| match v {
                Some(Value::Current(other)) => other == said,
                Some(_) => false,
                None => self.around[k].is_elsewhere(all[k]),
            };
            return (values.iter().enumerate().all(elsewhere))
                .then(|| Value::Current(said.clone()));
        }
        let tag = all[0].tag.as_str();
        // Two icons that draw different things are two icons.
        if matches!(name, "key" | "ref" | "render" | "d" | "points") {
            return None;
        }
        let own = (self.made)(tag).and_then(|props| props.iter().find(|p| p.name == name));
        let handed = HANDED_ON.contains(&name) || name.starts_with("data-") || name == "aria-label";
        if !all[0].is_html() && own.is_none() && !handed {
            return None;
        }
        let given: Vec<Option<Given>> = (values.iter())
            .map(|v| {
                Some(match v {
                    None => None,
                    Some(Value::Str(s)) => Some(Given::Str(s.clone())),
                    Some(Value::Flag) => Some(Given::Flag),
                    Some(Value::Slot(slot)) => Some(Given::Slot(slot.clone())),
                    Some(Value::Code(c)) if c.uses.is_empty() || name == "style" => {
                        Some(Given::Code(c.clone()))
                    }
                    Some(Value::Nodes(n)) => Some(Given::Nodes(n.clone())),
                    Some(Value::Class { base, slot }) => Some(Given::Class {
                        extra: base.clone(),
                        slot: slot.clone(),
                    }),
                    Some(_) => return None,
                })
            })
            .collect::<Option<_>>()?;
        let wide = own
            .map(|p| p.ty.clone())
            .unwrap_or_else(|| text_type(name, tag));
        let ty = |g: &Given| match g {
            Given::Str(s) => Some(match &wide {
                Ty::Words(_) => Ty::Words(BTreeSet::from([s.clone()])),
                Ty::Raw(_) | Ty::Flag | Ty::Number | Ty::Css => return None,
                wide => wide.clone(),
            }),
            Given::Flag => Some(Ty::Flag),
            Given::Nodes(_) => Some(Ty::Nodes),
            Given::Code(c) => match own {
                Some(own) => Some(own.ty.clone()),
                None if name == "style" => Some(Ty::Css),
                None => match &c.pieces[..] {
                    [Piece::Text(t)] if t.trim().parse::<f64>().is_ok() => Some(Ty::Number),
                    _ => None,
                },
            },
            Given::Slot(_) | Given::Class { .. } => Some(Ty::Text),
        };
        let slot = self.slot(Place::Attr(name.to_owned()), given, ty, false)?;
        Some(Value::Slot(slot))
    }

    fn children(&mut self, lists: &[Vec<&Node>]) -> Option<Vec<Node>> {
        // By instance, where the parts are that all have.
        let mut anchors: Vec<Vec<usize>> = (0..lists[0].len()).map(|i| vec![i]).collect();
        for list in &lists[1..] {
            let own: Vec<&Node> = anchors.iter().map(|a| lists[0][a[0]]).collect();
            let found = common(&own, list);
            anchors = (found.into_iter())
                .map(|(i, j)| {
                    let mut at = anchors[i].clone();
                    at.push(j);
                    at
                })
                .collect();
        }
        let mut out: Vec<Node> = Vec::new();
        let mut from = vec![0; lists.len()];
        // What each has that has no counterpart so far.
        let mut apart: Vec<Vec<Node>> = vec![Vec::new(); lists.len()];
        let end: Vec<usize> = lists.iter().map(Vec::len).collect();
        for at in anchors.iter().chain(std::iter::once(&end)) {
            for (k, list) in lists.iter().enumerate() {
                apart[k].extend(list[from[k]..at[k]].iter().map(|n| (*n).clone()));
            }
            let last = *at == end;
            let nodes: Vec<&Node> = match last {
                true => Vec::new(),
                false => at.iter().zip(lists).map(|(i, list)| list[*i]).collect(),
            };
            let one = if last { None } else { self.node(&nodes) };
            if one.is_none() && !last {
                for (k, node) in nodes.iter().enumerate() {
                    apart[k].push((*node).clone());
                }
            }
            if (one.is_some() || last) && apart.iter().any(|a| !a.is_empty()) {
                let own = apart.iter_mut().map(std::mem::take);
                let given = own.map(|a| (!a.is_empty()).then_some(Given::Nodes(a)));
                let given: Vec<Option<Given>> = given.collect();
                let slot = self.slot(Place::Nodes, given, |_| Some(Ty::Nodes), false)?;
                let before = out.len();
                out.insert(before, Node::Slot(slot));
            }
            out.extend(one);
            from = at.iter().map(|i| i + 1).collect();
        }
        Some(out)
    }

    fn node(&mut self, all: &[&Node]) -> Option<Node> {
        if all.iter().all(|n| is_text(n)) {
            if let Node::Text(first) = all[0]
                && all.iter().all(|n| *n == all[0])
            {
                return Some(Node::Text(first.clone()));
            }
            let given = all.iter().map(|n| match n {
                Node::Text(t) => Some(Given::Str(t.clone())),
                Node::Slot(slot) => Some(Given::Slot(slot.clone())),
                _ => None,
            });
            let given = given.collect();
            let slot = self.slot(Place::Text, given, |_| Some(Ty::Text), false)?;
            return Some(Node::Slot(slot));
        }
        let elements: Vec<&Element> = (all.iter())
            .filter_map(|n| match n {
                Node::Element(e) => Some(e),
                _ => None,
            })
            .collect();
        if elements.len() == all.len() {
            return self.element(&elements).map(Node::Element);
        }
        let same = all
            .iter()
            .all(|n| matches!(n, Node::Code(_)) && *n == all[0]);
        same.then(|| all[0].clone())
    }
}

/// The parts of several pieces as one, if one component can say them all.
pub fn unify<'a>(all: &[&Element], around: &'a [Around<'a>], made: Made<'a>) -> Option<Unified> {
    let mut u = Unifier {
        around,
        made,
        slots: Vec::new(),
        classes: (0, 0),
        path: Vec::new(),
    };
    let root = u.element(all)?;
    let mut slots = u.slots;
    // Slots within what is given, and code that is not text, read what stands around the piece.
    for name in root.free() {
        if made(&name).is_some() {
            continue;
        }
        let of: Vec<Option<&Decl>> = around.iter().map(|a| a.scope.get(&name)).collect();
        if of.iter().any(|d| *d != of[0]) {
            return None;
        }
        match of[0] {
            None | Some(Decl::Import(_)) => {}
            Some(Decl::Local(Some(ty))) => {
                let known = |word: &str| match around[0].scope.get(word) {
                    Some(Decl::Module | Decl::Local(_)) => false,
                    Some(Decl::Import(_)) | None => true,
                };
                if !words(ty).all(known) {
                    return None;
                }
                slots.push(Found {
                    place: Place::Local(name.clone()),
                    around: Vec::new(),
                    ty: Ty::Raw(ty.clone()),
                    values: vec![Some(Given::Code(local(&name))); all.len()],
                    in_class: false,
                });
            }
            Some(Decl::Module | Decl::Local(None)) => return None,
        }
    }
    let own = |e: &Element| {
        let mut n = 0;
        each_own(e, made, &mut |_| n += 1);
        n
    };
    let counts = all.iter().map(|e| own(e));
    let shared = own(&root);
    Some(Unified {
        shared,
        all: counts.max().unwrap_or(0),
        classes: u.classes,
        root,
        slots,
    })
}

/// Is a piece the same as another but for the link to the page that is shown? It then says both.
pub fn agree(a: &mut Element, b: &Element, around: &[Around<'_>; 2]) -> bool {
    let elsewhere = |e: &Element, k: usize| around[k].is_elsewhere(e);
    let sorted = |classes: &str| {
        let mut words: Vec<String> = classes.split_whitespace().map(str::to_owned).collect();
        words.sort();
        words
    };
    if a.tag != b.tag || a.children.len() != b.children.len() {
        return false;
    }
    let more: Vec<Attr> = (b.attrs.iter())
        .filter(|o| a.attr(&o.name).is_none())
        .cloned()
        .collect();
    if !more.iter().all(|o| o.value.is_current() && elsewhere(a, 0)) {
        return false;
    }
    let (a_elsewhere, b_elsewhere) = (elsewhere(a, 0), elsewhere(b, 1));
    let (a_current, b_current) = (around[0].is_current(a), around[1].is_current(b));
    let of_a = a
        .attrs
        .iter_mut()
        .all(|own| match (&mut own.value, b.attr(&own.name)) {
            (Value::Code(x), Some(Value::Code(y))) => agree_code(x, y, around),
            (Value::CurrentClass { base, said, other }, Some(Value::Str(y))) => {
                let more = match (b_elsewhere, b_current) {
                    (true, _) => other,
                    (_, true) => said,
                    _ => return false,
                };
                sorted(&format!("{base} {more}")) == sorted(y)
            }
            (own @ Value::Str(_), Some(value @ Value::CurrentClass { base, said, other })) => {
                let more = match (a_elsewhere, a_current) {
                    (true, _) => other,
                    (_, true) => said,
                    _ => return false,
                };
                let all = sorted(&format!("{base} {more}"));
                let same = matches!(own, Value::Str(x) if sorted(x) == all);
                if same {
                    *own = value.clone();
                }
                same
            }
            (own, Some(other)) => own == other,
            (own, None) => own.is_current() && b_elsewhere,
        });
    if !of_a {
        return false;
    }
    a.attrs.extend(more);
    let mut children = a.children.iter_mut().zip(&b.children);
    children.all(|(x, y)| match (x, y) {
        (Node::Element(x), Node::Element(y)) => agree(x, y, around),
        (Node::Code(x), Node::Code(y)) => agree_code(x, y, around),
        (x, y) => x == y,
    })
}

fn agree_code(a: &mut Code, b: &Code, around: &[Around<'_>; 2]) -> bool {
    a.pieces.len() == b.pieces.len()
        && a.pieces
            .iter_mut()
            .zip(&b.pieces)
            .all(|(x, y)| match (x, y) {
                (Piece::Jsx(x), Piece::Jsx(y)) => agree(x, y, around),
                (x, y) => x == y,
            })
}

/// A variable of the component around a call.
pub fn local(name: &str) -> Code {
    Code {
        uses: BTreeSet::from([name.to_owned()]),
        ..Code::text(name)
    }
}

/// The identifiers in a type.
pub fn words(ty: &str) -> impl Iterator<Item = &str> {
    let part = |c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '$'));
    ty.split(part).filter(|w| !w.is_empty())
}
