//! The proof that laying out the sources changes no page: every component that was made is put
//! back in its place, and what comes out has to be the markup that the emitters wrote.
use super::content::Said;
use super::tree::{Attr, Code, Element, Mark, Node, Piece, Value};
use super::unify::{count, path};
use super::{Body, Module, World};
use anyhow::{Result, bail, ensure};
use std::collections::{BTreeMap, BTreeSet};

/// The files as they were written, each with the page it is for.
pub struct Pages {
    files: Vec<File>,
}

struct File {
    route: String,
    name: String,
    is_page: bool,
    code: Code,
}

/// What the props of a component are where it stands.
type Env = BTreeMap<String, Value>;

impl Pages {
    pub(super) fn new(modules: &[Module]) -> Pages {
        let file = |m: &Module| match &m.body {
            Body::Source { code, .. } => Some(File {
                route: m.routes.iter().next().cloned().unwrap_or_default(),
                name: m.name.clone(),
                is_page: m.is_page,
                code: code.clone(),
            }),
            Body::Made { .. } => None,
        };
        Pages {
            files: modules.iter().filter_map(file).collect(),
        }
    }

    pub fn rename(&mut self, routes: &BTreeSet<String>, from: &str, to: &str) {
        for f in self.files.iter_mut().filter(|f| routes.contains(&f.route)) {
            super::rename_code(&mut f.code, from, to);
            if f.name == from && !f.is_page {
                f.name = to.to_owned();
            }
        }
    }

    /// How many elements are the same.
    pub(super) fn check(&self, world: &World<'_>) -> Result<usize> {
        let made: BTreeMap<&str, &Element> = (world.modules.iter())
            .filter_map(|m| match &m.body {
                Body::Made { root } => Some((m.name.as_str(), root)),
                Body::Source { .. } => None,
            })
            .collect();
        let said: BTreeMap<String, &Said> = (world.contents.iter())
            .flat_map(|c| {
                c.all
                    .iter()
                    .map(|(key, s)| (format!("{}.{key}", c.name), s))
            })
            .collect();
        ensure!(
            made.len() == world.modules.iter().filter(|m| m.is_made()).count(),
            "two components have one name"
        );
        let mut compared = 0;
        for f in &self.files {
            let now = world.modules.iter().find(|m| {
                m.name == f.name && m.is_page == f.is_page && m.routes.contains(&f.route)
            });
            let Some(Body::Source { code, .. }) = now.map(|m| &m.body) else {
                bail!("{}: `{}` is gone", f.route, f.name);
            };
            let none = BTreeMap::new();
            let plain = Expander {
                made: &none,
                said: &BTreeMap::new(),
                route: &f.route,
            };
            let laid_out = Expander {
                made: &made,
                said: &said,
                route: &f.route,
            };
            let before = plain.code(&f.code, &Env::new(), 0)?;
            let after = laid_out.code(code, &Env::new(), 0)?;
            compared += before.elements().map(count).sum::<usize>();
            if before != after {
                bail!(
                    "{}: `{}` is not the same: {}",
                    f.route,
                    f.name,
                    difference(&before, &after)
                );
            }
        }
        Ok(compared)
    }
}

/// Does a file say what it was written from? `now` is the file as the browser would read it.
pub(super) fn reads_back(m: &Module, now: &Code) -> Result<()> {
    let same = |a: &Element, b: &Element| {
        let (a, b) = (whole(spelled(a)), whole(spelled(b)));
        ensure!(
            a == b,
            "`{}` does not read back: {}",
            m.name,
            difference(&a, &b)
        );
        Ok(())
    };
    let (before, now) = (m.roots(), now.elements().collect::<Vec<_>>());
    ensure!(before.len() == now.len(), "`{}` lost markup", m.name);
    before
        .into_iter()
        .zip(now)
        .try_for_each(|(a, b)| same(a, b))
}

fn whole(e: Element) -> Code {
    Code {
        pieces: vec![Piece::Jsx(e)],
        ..Code::default()
    }
}

/// Everything that a prop or a link brings as the code that says so.
fn spelled(e: &Element) -> Element {
    let bare = |text: &str| Code::text(text.split_whitespace().collect::<Vec<_>>().join(" "));
    let code = |c: &Code| {
        let mut pieces: Vec<Piece> = (c.pieces.iter())
            .map(|p| match p {
                Piece::Text(t) => bare(t).pieces.remove(0),
                Piece::Jsx(e) => Piece::Jsx(spelled(e)),
            })
            .filter(|p| *p != Piece::Text(String::new()))
            .collect();
        // Brackets around markup only say that it is long.
        if let [Piece::Text(open), Piece::Jsx(e), Piece::Text(close)] = &pieces[..]
            && (open.as_str(), close.as_str()) == ("(", ")")
        {
            pieces = vec![Piece::Jsx(e.clone())];
        }
        Code {
            pieces,
            ..Code::default()
        }
    };
    let nodes = |all: &[Node]| -> Vec<Node> {
        (all.iter())
            .map(|n| match n {
                Node::Element(e) => Node::Element(spelled(e)),
                Node::Text(t) => Node::Text(t.clone()),
                Node::Code(c) => Node::Code(code(c)),
                Node::Slot(slot) => Node::Code(bare(slot)),
            })
            .collect()
    };
    let attr = |a: &Attr| {
        let value = match &a.value {
            Value::Flag | Value::Str(_) => a.value.clone(),
            Value::Code(c) => Value::Code(code(c)),
            Value::Nodes(all) => match &all[..] {
                [Node::Text(t)] => Value::Str(t.clone()),
                [Node::Slot(slot)] => Value::Code(bare(slot)),
                [Node::Element(e)] => Value::Code(whole(spelled(e))),
                all => {
                    let mut fragment = Element::new("");
                    fragment.children = nodes(all);
                    Value::Code(whole(fragment))
                }
            },
            _ => {
                let text = super::print::attr(a, e, 0);
                let code = text.split_once("={").map_or("", |(_, code)| code);
                Value::Code(bare(code.strip_suffix('}').unwrap_or(code)))
            }
        };
        Attr {
            name: a.name.clone(),
            value,
        }
    };
    Element {
        id: e.id,
        mark: e.mark,
        tag: e.tag.clone(),
        attrs: e.attrs.iter().map(attr).collect(),
        children: nodes(&e.children),
    }
}

struct Expander<'a> {
    made: &'a BTreeMap<&'a str, &'a Element>,
    /// What stands in files of its own, by the code that brings it.
    said: &'a BTreeMap<String, &'a Said>,
    route: &'a str,
}

fn classes(text: &str) -> Vec<&str> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    words.sort_unstable();
    words
}

impl Expander<'_> {
    fn said(&self, c: &Code) -> Option<&Said> {
        match &c.pieces[..] {
            [Piece::Text(t)] => self.said.get(t.trim()).copied(),
            _ => None,
        }
    }

    fn code(&self, c: &Code, env: &Env, depth: usize) -> Result<Code> {
        let mut pieces = Vec::new();
        for p in &c.pieces {
            pieces.push(match p {
                Piece::Text(t) => Piece::Text(t.clone()),
                Piece::Jsx(e) => {
                    let mut nodes = Vec::new();
                    self.element(e, env, depth, &mut nodes)?;
                    match nodes.pop() {
                        Some(Node::Element(one)) if nodes.is_empty() => Piece::Jsx(one),
                        // What a fragment holds.
                        last => {
                            nodes.extend(last);
                            let mut fragment = Element::new("");
                            fragment.children = nodes;
                            Piece::Jsx(fragment)
                        }
                    }
                }
            });
        }
        // A variable that a component was handed is called the same in it.
        for name in &c.uses {
            if let Some(given) = env.get(name) {
                let same =
                    matches!(given, Value::Code(g) if g.pieces == [Piece::Text(name.clone())]);
                ensure!(same, "`{name}` is another in a component");
            }
        }
        Ok(Code {
            pieces,
            uses: BTreeSet::new(),
            binds: BTreeSet::new(),
        })
    }

    fn nodes(&self, all: &[Node], env: &Env, depth: usize) -> Result<Vec<Node>> {
        let mut out: Vec<Node> = Vec::new();
        for n in all {
            match n {
                Node::Text(t) => say(&mut out, t),
                Node::Element(e) => self.element(e, env, depth, &mut out)?,
                Node::Code(c) => match (&c.pieces[..], c.uses.len()) {
                    ([Piece::Text(t)], 0) if t.trim().is_empty() => {}
                    _ if let Some(Said::Text(text)) = self.said(c) => say(&mut out, text),
                    _ => out.push(Node::Code(self.code(c, env, depth)?)),
                },
                Node::Slot(slot) => match env.get(slot) {
                    None => {}
                    Some(Value::Str(s)) => say(&mut out, s),
                    Some(Value::Nodes(nodes)) => {
                        for n in nodes {
                            match n {
                                Node::Text(t) => say(&mut out, t),
                                n => out.push(n.clone()),
                            }
                        }
                    }
                    Some(other) => bail!("`{slot}` is shown but is {other:?}"),
                },
            }
        }
        Ok(out)
    }

    fn value(&self, e: &Element, v: &Value, env: &Env, depth: usize) -> Result<Option<Value>> {
        Ok(Some(match v {
            Value::Flag | Value::Str(_) => v.clone(),
            Value::Code(c) => Value::Code(self.code(c, env, depth)?),
            Value::Nodes(n) => Value::Nodes(self.nodes(n, env, depth)?),
            // One text between the tags of a component is a string to it.
            Value::Slot(slot) => match env.get(slot) {
                Some(Value::Nodes(nodes)) => match &nodes[..] {
                    [Node::Text(text)] => Value::Str(text.clone()),
                    _ => Value::Nodes(nodes.clone()),
                },
                given => return Ok(given.cloned()),
            },
            Value::Class { base, slot } => match env.get(slot) {
                None => Value::Str(base.clone()),
                Some(Value::Str(own)) => Value::Str(format!("{base} {own}")),
                Some(other) => bail!("`{slot}` is a class but is {other:?}"),
            },
            Value::Current(_) | Value::CurrentClass { .. } => {
                let href = match e.attr("href") {
                    Some(Value::Str(href)) => Some(href),
                    Some(Value::Slot(slot)) => match env.get(slot) {
                        Some(Value::Str(href)) => Some(href),
                        _ => None,
                    },
                    _ => None,
                };
                let Some(href) = href else {
                    bail!("a link that can be current leads nowhere")
                };
                match (v, path(href) == self.route) {
                    (Value::Current(said), true) => Value::Str(said.clone()),
                    (Value::CurrentClass { base, said, .. }, true) => {
                        Value::Str(format!("{base} {said}"))
                    }
                    (Value::CurrentClass { base, other, .. }, false) => {
                        Value::Str(format!("{base} {other}").trim().to_owned())
                    }
                    _ => return Ok(None),
                }
            }
        }))
    }

    fn element(&self, e: &Element, env: &Env, depth: usize, out: &mut Vec<Node>) -> Result<()> {
        ensure!(depth < 200, "`{}` holds itself", e.tag);
        let mut attrs = Vec::new();
        let mut children = self.nodes(&e.children, env, depth)?;
        for a in &e.attrs {
            if let Value::Code(c) = &a.value
                && let Some(Said::Props { attrs: own, text }) = self.said(c)
            {
                let of = |(name, value): &(String, String)| Attr {
                    name: name.clone(),
                    value: Value::Str(value.clone()),
                };
                attrs.extend(own.iter().map(of));
                if let Some(text) = text {
                    say(&mut children, text);
                }
                continue;
            }
            if let Some(value) = self.value(e, &a.value, env, depth)? {
                attrs.push(Attr {
                    name: a.name.clone(),
                    value,
                });
            }
        }
        if let Some(root) = self.made.get(e.tag.as_str()) {
            let mut env: Env = attrs.into_iter().map(|a| (a.name, a.value)).collect();
            if !children.is_empty() {
                env.insert("children".into(), Value::Nodes(children));
            }
            return self.element(root, &env, depth + 1, out);
        }
        if e.tag.is_empty() {
            for n in children {
                match n {
                    Node::Text(t) => say(out, &t),
                    n => out.push(n),
                }
            }
            return Ok(());
        }
        for a in &mut attrs {
            if let Value::Str(s) = &mut a.value
                && a.name == "className"
            {
                *s = classes(s).join(" ");
            }
        }
        attrs.retain(|a| !(a.name == "className" && a.value == Value::Str(String::new())));
        attrs.sort_by(|a, b| a.name.cmp(&b.name));
        out.push(Node::Element(Element {
            id: e.id,
            mark: Mark::default(),
            tag: e.tag.clone(),
            attrs,
            children,
        }));
        Ok(())
    }
}

/// A text next to another is one text.
fn say(out: &mut Vec<Node>, text: &str) {
    match out.last_mut() {
        _ if text.is_empty() => {}
        Some(Node::Text(before)) => before.push_str(text),
        _ => out.push(Node::Text(text.to_owned())),
    }
}

/// The first place where two are not the same.
fn difference(a: &Code, b: &Code) -> String {
    let short = |s: String| s.chars().take(500).collect::<String>();
    fn of(a: &Element, b: &Element) -> Option<(String, String)> {
        if a == b {
            return None;
        }
        let said = |e: &Element, other: &Element| {
            let mut e = e.clone();
            e.children.clear();
            e.attrs.retain(|a| other.attr(&a.name) != Some(&a.value));
            super::print::element(&e, 0)
        };
        if a.tag != b.tag || a.attrs != b.attrs || a.children.len() != b.children.len() {
            let all =
                |e: &Element, o: &Element| format!("{}({} children)", said(e, o), e.children.len());
            return Some((all(a, b), all(b, a)));
        }
        let mut children = a.children.iter().zip(&b.children);
        children.find_map(|(a, b)| match (a, b) {
            (Node::Element(a), Node::Element(b)) => of(a, b),
            (a, b) if a == b => None,
            (a, b) => Some((format!("{a:?}"), format!("{b:?}"))),
        })
    }
    let mut pieces = a.pieces.iter().zip(&b.pieces);
    let found = pieces.find_map(|(a, b)| match (a, b) {
        (Piece::Jsx(a), Piece::Jsx(b)) => of(a, b),
        (a, b) if a == b => None,
        (a, b) => Some((format!("{a:?}"), format!("{b:?}"))),
    });
    let (a, b) = found.unwrap_or_default();
    format!("{} is now {}", short(a), short(b))
}
