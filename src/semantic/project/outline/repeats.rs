//! Blocks that the pages write again and again, as one component each.
use super::names;
use super::print;
use super::tree::{Element, Id, Node, Piece, Value};
use super::unify::{Made, Place, Unified, count, each_own};
use super::{World, call};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

/// How much of two blocks has to be the same for one component with props.
const ALIKE: f64 = 0.8;
const MOST_PROPS: usize = 12;

struct Block<'a> {
    module: usize,
    element: &'a Element,
    /// Ids of what it stands in.
    inside: Vec<usize>,
    size: usize,
    shape: u64,
    tags: BTreeMap<&'a str, usize>,
}

/// The same number for markup that differs only in its texts, links and pictures.
fn shape(e: &Element) -> u64 {
    fn node(n: &Node, h: &mut DefaultHasher) {
        match n {
            Node::Element(e) => shape(e).hash(h),
            Node::Text(_) | Node::Slot(_) => 1.hash(h),
            Node::Code(c) => {
                2.hash(h);
                for p in &c.pieces {
                    match p {
                        Piece::Text(t) => t.hash(h),
                        Piece::Jsx(e) => shape(e).hash(h),
                    }
                }
            }
        }
    }
    let sorted = |classes: &str| {
        let mut words: Vec<&str> = classes.split_whitespace().collect();
        words.sort_unstable();
        words.join(" ")
    };
    let mut h = DefaultHasher::new();
    e.tag.hash(&mut h);
    let mut attrs: Vec<(&str, String)> = (e.attrs.iter())
        .map(|a| {
            let value = match &a.value {
                Value::Str(s) if a.name == "className" => sorted(s),
                Value::Str(s) if is_drawing(&a.name) => s.clone(),
                Value::Code(_) if a.name == "style" => String::new(),
                Value::Code(c) => format!("{:?}", c.pieces),
                Value::CurrentClass { base, other, .. } => sorted(&format!("{base} {other}")),
                _ => String::new(),
            };
            (a.name.as_str(), value)
        })
        .collect();
    attrs.sort();
    attrs.hash(&mut h);
    e.children.len().hash(&mut h);
    e.children.iter().for_each(|n| node(n, &mut h));
    h.finish()
}

/// Icons are told apart by what they draw.
pub fn is_drawing(attr: &str) -> bool {
    matches!(attr, "d" | "points")
}

fn collect<'a>(world: &'a World<'_>) -> Vec<Block<'a>> {
    struct Walk<'a, 'm> {
        module: usize,
        made: Made<'m>,
        inside: Vec<usize>,
        out: Vec<Block<'a>>,
    }
    impl<'a> Walk<'a, '_> {
        fn nodes(&mut self, nodes: &'a [Node]) {
            for n in nodes {
                match n {
                    Node::Element(e) => self.element(e, true),
                    Node::Code(c) => c.elements().for_each(|e| self.element(e, true)),
                    Node::Text(_) | Node::Slot(_) => {}
                }
            }
        }

        fn element(&mut self, e: &'a Element, whole: bool) {
            let svg = e.tag == "svg";
            if whole && !e.tag.is_empty() {
                let mut tags = BTreeMap::new();
                each_own(e, self.made, &mut |e| {
                    *tags.entry(e.tag.as_str()).or_default() += 1
                });
                self.out.push(Block {
                    module: self.module,
                    element: e,
                    inside: self.inside.clone(),
                    size: count(e),
                    shape: shape(e),
                    tags,
                });
            }
            if svg {
                return;
            }
            self.inside.push(e.id.0);
            for a in &e.attrs {
                match &a.value {
                    // Base UI gives this element props of its own: it stays an element.
                    Value::Code(c) => {
                        (c.elements()).for_each(|e| self.element(e, a.name != "render"))
                    }
                    Value::Nodes(n) => self.nodes(n),
                    _ => {}
                }
            }
            self.nodes(&e.children);
            self.inside.pop();
        }
    }
    let mut out = Vec::new();
    let made: Made<'_> = &|name| world.made(name);
    for (module, m) in world.modules.iter().enumerate() {
        let mut walk = Walk {
            module,
            made,
            inside: Vec::new(),
            out: Vec::new(),
        };
        for root in m.roots() {
            // A component is no part of itself.
            walk.element(root, false);
        }
        out.append(&mut walk.out);
    }
    out
}

fn lines(e: &Element) -> usize {
    print::element(e, 0).lines().count()
}

/// Is one component for all of them easier to read than each written out?
fn is_worth_it(u: &Unified, all: &[&Block<'_>], is_made: bool, of_pages: bool) -> bool {
    let of = |p: fn(&Place) -> bool| u.slots.iter().filter(|s| p(&s.place)).count();
    let nodes = of(|p| matches!(p, Place::Nodes));
    let classes = of(|p| matches!(p, Place::Attr(a) if a == "className"));
    let drawn = of(|p| matches!(p, Place::Attr(a) if is_drawing(a)));
    if u.slots.len() > MOST_PROPS || nodes > 2 || classes > 3 || drawn > 0 {
        return false;
    }
    let of_its_own = matches!(
        u.root.tag.as_str(),
        "a" | "button" | "li" | "article" | "svg" | "tr" | "picture" | "figure"
    );
    // A part of a Base UI component holds enough to be one, a component made here is one.
    let is_part = u.root.tag.starts_with(|c: char| c.is_ascii_uppercase()) && !is_made;
    if !u.root.is_html() && !is_part || u.shared < 3 && lines(&u.root) < 6 && !of_its_own {
        return false;
    }
    // What a reader expects to find once, however short it is.
    if of_pages && matches!(u.root.tag.as_str(), "header" | "footer" | "nav") {
        return true;
    }
    let props: Vec<super::Prop> = (u.slots.iter().enumerate())
        .map(|(i, s)| super::Prop {
            name: match s.place {
                Place::Text => "children".into(),
                _ => format!("name{i}"),
            },
            ty: s.ty.clone(),
            optional: false,
            in_class: false,
        })
        .collect();
    let calls: usize = (0..all.len())
        .map(|k| lines(&call("SomeName", &props, &u.slots, k)))
        .sum();
    let written: usize = all.iter().map(|p| lines(p.element)).sum();
    // Two of a kind may be chance, three are a pattern.
    let saved = if all.len() > 2 { 0 } else { 12 };
    written >= calls + lines(&u.root) + props.len() + saved
}

impl World<'_> {
    pub(super) fn find_repeats(&mut self) {
        // What was tried and is no component, by the shapes in it.
        let mut refused: BTreeSet<Vec<u64>> = BTreeSet::new();
        let mut alike: HashMap<(u64, u64), bool> = HashMap::new();
        loop {
            let found = self.repeats(&mut refused, &mut alike);
            if found.is_empty() {
                return;
            }
            for (at, u, names, times) in found {
                let name = self.extract(&at, u, names);
                self.report.repeated.insert(name, times);
            }
        }
    }

    /// Components for blocks that have nothing to do with each other, the largest first.
    #[allow(clippy::type_complexity)]
    fn repeats(
        &self,
        refused: &mut BTreeSet<Vec<u64>>,
        alike: &mut HashMap<(u64, u64), bool>,
    ) -> Vec<(Vec<(usize, Id)>, Unified, names::Names, usize)> {
        let pieces = collect(self);
        let mut groups: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, p) in pieces.iter().enumerate() {
            groups.entry(p.shape).or_default().push(i);
        }
        let mut order: Vec<Vec<usize>> = groups.into_values().collect();
        order.sort_by_key(|g| (std::cmp::Reverse(pieces[g[0]].size), g[0]));
        // What is taken out in this round, and what stands around that.
        let mut touched: BTreeSet<usize> = BTreeSet::new();
        let mut out = Vec::new();
        for (at, group) in order.iter().enumerate() {
            let first = &pieces[group[0]];
            if group.len() == 1 && first.size < 4 {
                continue;
            }
            let mut all: Vec<usize> = group.clone();
            let mut near: Vec<&Vec<usize>> = Vec::new();
            if first.element.tag != "svg" && first.size >= 2 {
                let similar = order[at + 1..].iter().filter(|o| {
                    let other = &pieces[o[0]];
                    let shared: usize = (first.tags.iter())
                        .map(|(t, n)| *n.min(other.tags.get(t).unwrap_or(&0)))
                        .sum();
                    let most: usize = first.tags.values().sum();
                    other.element.tag == first.element.tag && shared * 5 >= most * 4
                });
                near.extend(similar);
            }
            for other in near {
                let apart = |i: &usize| {
                    all.iter().all(|a| {
                        let (a, b) = (&pieces[*a], &pieces[*i]);
                        !a.inside.contains(&b.element.id.0) && !b.inside.contains(&a.element.id.0)
                    })
                };
                if !other.iter().all(apart) {
                    continue;
                }
                let own = |i: usize| (pieces[i].module, pieces[i].element);
                let shapes = (first.shape, pieces[other[0]].shape);
                let near = *alike.entry(shapes).or_insert_with(|| {
                    let pair = self.unify(&[own(group[0]), own(other[0])]);
                    pair.is_some_and(|u| u.alike() >= ALIKE && u.slots.len() <= MOST_PROPS)
                });
                if near {
                    all.extend(other);
                }
            }
            if all.len() < 2 {
                continue;
            }
            let mut key: Vec<u64> = all.iter().map(|i| pieces[*i].shape).collect();
            key.sort_unstable();
            if refused.contains(&key) {
                continue;
            }
            // In the order of the pages.
            all.sort_unstable();
            let busy = |i: &usize| {
                let p = &pieces[*i];
                let mut own = false;
                p.element.each(&mut |e| own |= touched.contains(&e.id.0));
                own || touched.contains(&p.element.id.0)
            };
            if all.iter().any(busy) {
                continue;
            }
            let chosen: Vec<&Block<'_>> = all.iter().map(|i| &pieces[*i]).collect();
            let own: Vec<(usize, &Element)> =
                chosen.iter().map(|p| (p.module, p.element)).collect();
            let Some(u) = self.unify(&own).filter(|u| u.alike() >= ALIKE - 0.1) else {
                refused.insert(key);
                continue;
            };
            let mut routes = BTreeSet::new();
            for p in &chosen {
                routes.extend(&self.modules[p.module].routes);
            }
            if !is_worth_it(
                &u,
                &chosen,
                self.made(&u.root.tag).is_some(),
                routes.len() > 1,
            ) {
                refused.insert(key);
                continue;
            }
            for p in &chosen {
                touched.extend(p.inside.iter().copied());
                p.element.each(&mut |e| {
                    touched.insert(e.id.0);
                });
            }
            let elements: Vec<&Element> = chosen.iter().map(|p| p.element).collect();
            let parent = match routes.len() {
                0 | 1 => self.modules[chosen[0].module].called(),
                _ => "Site".to_owned(),
            };
            let of_page = chosen.iter().all(|p| {
                let m = &self.modules[p.module];
                m.is_page
                    && matches!(
                        p.element.tag.as_str(),
                        "header" | "footer" | "nav" | "section" | "aside"
                    )
            });
            let names = names::component(&elements, &parent, of_page, &u.root.texts(), self.hints);
            let times = chosen.len();
            let at = chosen.iter().map(|p| (p.module, p.element.id)).collect();
            out.push((at, u, names, times));
        }
        out
    }
}
