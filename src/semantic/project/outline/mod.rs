//! The source of a project the way a person lays it out: what pages share stands in one file,
//! blocks that are nearly the same are one component with props for what differs, and pages are a
//! list of named sections. The emitters write every page out by itself; this pass works on their
//! TSX and changes no element of any page. That is proven: every component it made is put back in
//! its place, and the pages have to be the ones it began with (`proof`).
mod content;
pub(crate) mod names;
mod print;
mod proof;
mod repeats;
mod sections;
mod tree;
mod unify;

pub use tree::MARK;
pub use unify::path;

use super::template;
use crate::semantic::emit::kebab;
use crate::semantic::ir::Doc;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use tree::{Code, Decl, Element, Import, Mark, Node, Piece, Source, Value};
use unify::{Around, Given, Place, Prop, Ty, Unified};

/// A file that a reader takes in at once.
pub const LONGEST: usize = 300;

pub struct Page<'a> {
    pub ns: &'a str,
    /// Its address, `/pay`.
    pub path: &'a str,
    /// Its component, `PayPage`.
    pub component: &'a str,
    pub doc: &'a Doc,
}

/// What came of it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    /// Files of components that more than one page shows.
    pub shared: Vec<String>,
    /// Components for blocks that a page or several repeat, with how often.
    pub repeated: BTreeMap<String, usize>,
    /// Components for one part of a page or of a long component.
    pub sections: Vec<String>,
    /// Files with what several components say, each in its own way.
    pub contents: Vec<String>,
    /// Files with more lines than [`LONGEST`], as nothing in them could be taken out.
    pub long: BTreeMap<String, usize>,
    /// Elements that the pages were compared by, before and after.
    pub compared: usize,
    /// Where files are that the emitters wrote somewhere else.
    #[serde(skip)]
    pub moved: BTreeMap<String, String>,
    /// How many elements each page file still holds itself, by the address of the page.
    #[serde(skip)]
    pub plain: BTreeMap<String, usize>,
    /// Component files by the address of a page that shows them.
    #[serde(skip)]
    pub of_page: BTreeMap<String, Vec<String>>,
}

impl Report {
    /// The same for the list of what a project lacks.
    pub fn said(&self) -> String {
        if self.compared == 0 {
            return "layout: header, footer and other markup shared by routes is duplicated per route".into();
        }
        let mut out = format!(
            "layout: {} component file(s) are shared by routes, {} component(s) stand for blocks that repeat and {} for a part of a page; put back in their places they are the pages as they were written ({} elements compared). Their names come from the capture where it has any, else from headings and texts",
            self.shared.len(),
            self.repeated.len(),
            self.sections.len(),
            self.compared
        );
        if !self.contents.is_empty() {
            let files = self.contents.join(", ");
            out.push_str(&format!(
                "; what components that look different both say: {files}"
            ));
        }
        if !self.long.is_empty() {
            out.push_str(&format!("; longer than {LONGEST} lines: {:?}", self.long));
        }
        out
    }
}

#[derive(Debug, Clone)]
enum Body {
    /// Written by an emitter.
    Source { header: String, code: Code },
    /// Made here.
    Made { root: Element },
}

#[derive(Debug, Clone)]
struct Module {
    name: String,
    file: String,
    /// The files that it was besides, one for each page.
    was: Vec<String>,
    /// The addresses of the pages that show it.
    routes: BTreeSet<String>,
    ns: String,
    is_page: bool,
    scope: BTreeMap<String, Decl>,
    exports: Vec<String>,
    props: Vec<Prop>,
    /// What it is, if its name says nothing else about it than where it stands.
    of_place: Option<&'static str>,
    body: Body,
}

impl Module {
    fn roots(&self) -> Vec<&Element> {
        match &self.body {
            Body::Source { code, .. } => code.elements().collect(),
            Body::Made { root } => vec![root],
        }
    }

    fn each_mut(&mut self, f: &mut dyn FnMut(&mut Element)) {
        match &mut self.body {
            Body::Source { code, .. } => code.each_mut(f),
            Body::Made { root } => root.each_mut(f),
        }
    }

    fn each<'a>(&'a self, f: &mut dyn FnMut(&'a Element)) {
        self.roots().into_iter().for_each(|e| e.each(f));
    }

    fn is_made(&self) -> bool {
        matches!(self.body, Body::Made { .. })
    }

    fn around(&self) -> Around<'_> {
        Around {
            scope: &self.scope,
            props: &self.props,
            routes: &self.routes,
        }
    }

    /// The name that parts of it are called after.
    fn called(&self) -> String {
        match self.is_page {
            true => names::page(&self.ns),
            false => names::without_noun(&self.name),
        }
    }
}

struct World<'a> {
    modules: Vec<Module>,
    /// Modules by what files import them as.
    imported: BTreeMap<String, usize>,
    hints: names::Hints<'a>,
    contents: Vec<content::Content>,
    report: Report,
}

impl<'a> World<'a> {
    fn made(&self, name: &str) -> Option<&[Prop]> {
        let mut made = self.modules.iter().filter(|m| m.is_made());
        made.find(|m| m.name == name).map(|m| &m.props[..])
    }

    fn unify(&self, all: &[(usize, &Element)]) -> Option<Unified> {
        let around: Vec<Around<'_>> = all.iter().map(|(m, _)| self.modules[*m].around()).collect();
        let elements: Vec<&Element> = all.iter().map(|(_, e)| *e).collect();
        unify::unify(&elements, &around, &|name| self.made(name))
    }

    fn is_free(&self, name: &str) -> bool {
        let mut modules = self.modules.iter();
        !crate::semantic::emit::is_wrapper(name)
            && !modules.any(|m| {
                m.name == name || m.exports.iter().any(|e| e == name) || m.scope.contains_key(name)
            })
    }

    fn free_name(&self, names: &[String], ns: &str) -> String {
        let ns = names::page(ns);
        let own = names.iter().cloned();
        let of_page = names
            .iter()
            .filter(|n| !n.starts_with(&ns))
            .map(|n| format!("{ns}{n}"));
        let first = names
            .first()
            .cloned()
            .unwrap_or_else(|| format!("{ns}Block"));
        let numbered = (2..).map(|i| format!("{first}{i}"));
        let mut all = own.chain(of_page).chain(numbered);
        all.find(|n| self.is_free(n)).unwrap_or(first)
    }

    /// Put a component where the pieces are that it was made of.
    fn extract(&mut self, at: &[(usize, tree::Id)], u: Unified, names: names::Names) -> String {
        let ns = self.modules[at[0].0].ns.clone();
        let of_place = names.said.is_empty().then_some(names.noun);
        let name = self.free_name(&names.all(), &ns);
        let Unified {
            mut root, slots, ..
        } = u;
        let mut reserved = root.free();
        let locals = slots.iter().filter_map(|s| match &s.place {
            Place::Local(name) => Some(name),
            _ => None,
        });
        for local in locals {
            reserved.remove(local);
        }
        let called = match at {
            // A part that stands once has the props of what it is a part of.
            [_] => {
                let own = slots.iter().map(|s| match (&s.place, &s.values[0]) {
                    (Place::Local(name), _) | (_, Some(Given::Slot(name))) => Some(name.clone()),
                    _ => None,
                });
                own.collect::<Option<Vec<String>>>()
            }
            _ => None,
        };
        let called = called.unwrap_or_else(|| names::props(&slots, self.hints, &reserved));
        let by_place: BTreeMap<String, &String> = (called.iter().enumerate())
            .map(|(i, name)| (unify::placeholder(i), name))
            .collect();
        root.each_mut(&mut |e| {
            for a in &mut e.attrs {
                match &mut a.value {
                    Value::Slot(slot) | Value::Class { slot, .. } => name_slot(slot, &by_place),
                    Value::Nodes(nodes) => name_nodes(nodes, &by_place),
                    _ => {}
                }
            }
            name_nodes(&mut e.children, &by_place);
        });
        let props: Vec<Prop> = (slots.iter().zip(&called))
            .map(|(s, name)| Prop {
                name: name.clone(),
                ty: s.ty.clone(),
                optional: s.values.iter().enumerate().any(|(k, v)| match v {
                    None => true,
                    Some(Given::Slot(outer)) => {
                        let mut outer_props = self.modules[at[k].0].props.iter();
                        outer_props.any(|p| p.name == *outer && p.optional)
                    }
                    Some(_) => false,
                }),
                in_class: s.in_class,
            })
            .collect();
        let of = &self.modules[at[0].0];
        let mut scope: BTreeMap<String, Decl> = BTreeMap::new();
        let mut needed = root.free();
        for p in &props {
            if let Ty::Raw(ty) = &p.ty {
                needed.extend(unify::words(ty).map(str::to_owned));
            }
        }
        for name in &needed {
            if let Some(Decl::Import(i)) = of.scope.get(name) {
                scope.insert(name.clone(), Decl::Import(i.clone()));
            }
        }
        for p in &props {
            scope.insert(p.name.clone(), Decl::Local(Some(p.ty.written())));
        }
        let mut routes = BTreeSet::new();
        for (m, _) in at {
            routes.extend(self.modules[*m].routes.iter().cloned());
        }
        for (k, (m, id)) in at.iter().enumerate() {
            let call = call(&name, &props, &slots, k);
            let mut call = Some(call);
            self.modules[*m].each_mut(&mut |e| {
                if e.id.0 == id.0
                    && let Some(mut call) = call.take()
                {
                    call.mark = e.mark;
                    *e = call;
                }
            });
        }
        self.modules.push(Module {
            file: String::new(),
            was: Vec::new(),
            exports: vec![name.clone()],
            name: name.clone(),
            routes,
            ns,
            is_page: false,
            scope,
            props,
            of_place,
            body: Body::Made { root },
        });
        name
    }
}

fn name_slot(slot: &mut String, names: &BTreeMap<String, &String>) {
    if let Some(name) = names.get(slot) {
        *slot = (*name).clone();
    }
}

fn name_nodes(nodes: &mut [Node], names: &BTreeMap<String, &String>) {
    for n in nodes {
        if let Node::Slot(slot) = n {
            name_slot(slot, names);
        }
    }
}

/// The call that stands for the `k`th piece.
fn call(name: &str, props: &[Prop], slots: &[unify::Found], k: usize) -> Element {
    let mut e = Element::new(name);
    for (p, s) in props.iter().zip(slots) {
        let Some(given) = &s.values[k] else { continue };
        if p.name == "children" {
            e.children = match given {
                Given::Str(s) => vec![Node::Text(s.clone())],
                Given::Slot(slot) => vec![Node::Slot(slot.clone())],
                Given::Nodes(nodes) => nodes.clone(),
                Given::Code(c) => vec![Node::Code(c.clone())],
                Given::Flag | Given::Class { .. } => continue,
            };
            continue;
        }
        e.attrs.push(tree::Attr {
            name: p.name.clone(),
            value: match given.clone() {
                Given::Str(s) => Value::Str(s),
                Given::Flag => Value::Flag,
                Given::Code(c) => Value::Code(c),
                Given::Slot(slot) => Value::Slot(slot),
                Given::Class { extra, slot } => Value::Class { base: extra, slot },
                Given::Nodes(nodes) => Value::Nodes(nodes),
            },
        });
    }
    e
}

/// Attributes that say that a link leads to the page that is shown.
fn says_current(name: &str, value: &str) -> bool {
    match name {
        "aria-current" => value != "false",
        "data-status" => matches!(value, "active" | "current"),
        "data-active" | "data-current" => !matches!(value, "false" | "0"),
        _ => false,
    }
}

/// Classes that routers give such a link.
const CURRENT: &[&str] = &["active", "is-active", "current", "is-current", "selected"];

fn mark_current(m: &mut Module) {
    let routes = m.routes.clone();
    m.each_mut(&mut |e| {
        let own = e
            .str("href")
            .is_some_and(|h| routes.contains(unify::path(h)));
        if e.tag != "a" || !own {
            return;
        }
        for a in &mut e.attrs {
            let Value::Str(value) = &a.value else {
                continue;
            };
            if a.name == "className" {
                let (said, base): (Vec<&str>, Vec<&str>) =
                    value.split_whitespace().partition(|c| CURRENT.contains(c));
                if let [said] = said[..] {
                    a.value = Value::CurrentClass {
                        base: base.join(" "),
                        said: said.to_owned(),
                        other: String::new(),
                    };
                }
            } else if says_current(&a.name, value) {
                a.value = Value::Current(value.clone());
            }
        }
    });
}

/// The links of every list of links in some markup, the innermost list that holds them both.
fn link_lists<'a>(e: &'a Element, out: &mut Vec<Vec<&'a Element>>) -> Vec<&'a Element> {
    if e.tag == "a" && e.str("href").is_some() {
        return vec![e];
    }
    let mut most = 0;
    let mut links = Vec::new();
    for n in &e.children {
        if let Node::Element(child) = n {
            let of_child = link_lists(child, out);
            most = most.max(of_child.len());
            links.extend(of_child);
        }
    }
    if links.len() > most.max(1) {
        out.push(links.clone());
    }
    links
}

/// The same list of links on several pages shows how the link to the page itself differs.
fn learn_current(modules: &mut [Module]) {
    type Looks<'a> = Vec<(usize, &'a Element)>;
    let mut seen: BTreeMap<(Vec<&str>, usize), Looks<'_>> = BTreeMap::new();
    for (i, m) in modules.iter().enumerate() {
        let mut lists = Vec::new();
        for root in m.roots() {
            root.each(&mut |e| {
                // Markup in the attributes of a component is reached by `each` alone.
                if e.id.0 == root.id.0 || !e.is_html() {
                    link_lists(e, &mut lists);
                }
            });
        }
        for list in lists {
            let hrefs: Vec<&str> = list.iter().filter_map(|a| a.str("href")).collect();
            for (k, a) in list.iter().enumerate() {
                seen.entry((hrefs.clone(), k)).or_default().push((i, a));
            }
        }
    }
    let sorted = |classes: &str| {
        let mut words: Vec<&str> = classes.split_whitespace().collect();
        words.sort_unstable();
        words.join(" ")
    };
    let same = |a: &str, b: &str| sorted(a) == sorted(b);
    fn classes(a: &Element) -> Option<&str> {
        a.str("className")
    }
    let mut marks: Vec<(tree::Id, Value)> = Vec::new();
    for ((hrefs, k), looks) in &seen {
        let own = |i: usize| modules[i].routes.contains(unify::path(hrefs[*k]));
        let (here, there): (Vec<_>, Vec<_>) = looks.iter().partition(|(i, _)| own(*i));
        let Some(other) = there.first().and_then(|(_, a)| classes(a)) else {
            continue;
        };
        // Else it says something of the page, not of the link.
        let is_one = |a: &Element| classes(a).is_some_and(|own| same(own, other));
        if !there.iter().all(|(_, a)| is_one(a)) {
            continue;
        }
        for (_, a) in here {
            let Some(own) = classes(a).filter(|own| !same(own, other)) else {
                continue;
            };
            let of = |all: &str, both: bool, second: &str| -> String {
                let second: Vec<&str> = second.split_whitespace().collect();
                let kept = all.split_whitespace();
                let kept = kept.filter(|w| second.contains(w) == both);
                kept.collect::<Vec<_>>().join(" ")
            };
            let value = Value::CurrentClass {
                base: of(own, true, other),
                said: of(own, false, other),
                other: of(other, false, own),
            };
            marks.push((a.id, value));
        }
    }
    for m in modules {
        m.each_mut(&mut |e| {
            if let Some((_, value)) = marks.iter().find(|(id, _)| id.0 == e.id.0)
                && let Some(a) = e.attrs.iter_mut().find(|a| a.name == "className")
            {
                a.value = value.clone();
            }
        });
    }
}

/// The word of a text that is a name of its own, as another one.
fn renamed(text: &str, from: &str, to: &str) -> String {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(from) {
        let before = rest[..at].chars().next_back().or(out.chars().next_back());
        let after = rest[at + from.len()..].chars().next();
        out.push_str(&rest[..at]);
        let own = !before.is_some_and(part) && !after.is_some_and(part);
        out.push_str(if own { to } else { from });
        rest = &rest[at + from.len()..];
    }
    out + rest
}

fn rename_code(c: &mut Code, from: &str, to: &str) {
    for p in &mut c.pieces {
        match p {
            Piece::Text(t) => *t = renamed(t, from, to),
            Piece::Jsx(e) => e.each_mut(&mut |e| {
                if e.tag == from {
                    e.tag = to.to_owned();
                }
            }),
        }
    }
    if c.uses.remove(from) {
        c.uses.insert(to.to_owned());
    }
}

fn texts(files: &BTreeMap<String, Vec<u8>>, under: &str) -> BTreeMap<String, String> {
    let own = files
        .range(under.to_owned()..)
        .take_while(|(p, _)| p.starts_with(under));
    own.filter_map(|(p, b)| Some((p.clone(), String::from_utf8(b.clone()).ok()?)))
        .collect()
}

/// `@/components/home/faq` for `src/components/home/faq.tsx`
fn import_path(file: &str) -> String {
    let file = file.strip_prefix("src/").unwrap_or(file);
    let bare = file.rsplit_once('.').map_or(file, |(f, _)| f);
    format!("@/{bare}")
}

fn load(files: &BTreeMap<String, Vec<u8>>, pages: &[Page<'_>]) -> Result<Vec<Module>> {
    let mut out = Vec::new();
    for page in pages {
        let own = [
            (format!("src/pages/{}.tsx", page.ns), true),
            (format!("src/components/{}/", page.ns), false),
        ];
        for (under, is_page) in own {
            for (file, text) in texts(files, &under) {
                if !file.ends_with(".tsx") || file[under.len()..].contains('/') {
                    continue;
                }
                let Source {
                    header,
                    scope,
                    body,
                    exports,
                } = tree::parse(&text).with_context(|| format!("reading {file}"))?;
                let name = match is_page {
                    true => page.component.to_owned(),
                    false => {
                        let mut names = exports.iter();
                        let file = file.rsplit('/').next().unwrap_or(&file);
                        let of_file = |n: &&String| format!("{}.tsx", kebab(n)) == file;
                        names
                            .find(of_file)
                            .or(exports.last())
                            .cloned()
                            .unwrap_or_default()
                    }
                };
                out.push(Module {
                    name,
                    file,
                    was: Vec::new(),
                    routes: BTreeSet::from([unify::path(page.path).to_owned()]),
                    ns: page.ns.to_owned(),
                    is_page,
                    scope,
                    exports,
                    props: Vec::new(),
                    of_place: None,
                    body: Body::Source { header, code: body },
                });
            }
        }
    }
    Ok(out)
}

/// Data modules that say the same for several pages are one. Returns what files import instead.
fn share_data(
    files: &mut BTreeMap<String, Vec<u8>>,
    pages: &[Page<'_>],
) -> BTreeMap<String, String> {
    let mut by_name: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for page in pages {
        let under = format!("src/data/{}/", page.ns);
        for (file, text) in texts(files, &under) {
            let name = file[under.len()..].to_owned();
            by_name.entry((name, text)).or_default().push(file);
        }
    }
    let mut moved = BTreeMap::new();
    for ((name, text), all) in by_name.into_iter().filter(|(_, all)| all.len() > 1) {
        let to = format!("src/data/shared/{name}");
        if files.contains_key(&to) || text.contains("from './") {
            continue;
        }
        for file in all {
            files.remove(&file);
            moved.insert(import_path(&file), import_path(&to));
        }
        files.insert(to, text.into_bytes());
    }
    moved
}

impl World<'_> {
    /// Components of several pages that are the same but for the page that is current.
    fn share_components(&mut self, proof: &mut proof::Pages) {
        loop {
            let mut merged = None;
            let own = |i: &usize| !self.modules[*i].is_page;
            let all: Vec<usize> = (0..self.modules.len()).filter(own).collect();
            'pairs: for (i, a) in all.iter().enumerate() {
                for b in &all[i + 1..] {
                    let same = self.modules[*a].name == self.modules[*b].name
                        && self.modules[*a].ns != self.modules[*b].ns;
                    if same && let Some(code) = self.agree(*a, *b) {
                        merged = Some((*a, *b, code));
                        break 'pairs;
                    }
                }
            }
            let Some((a, b, own)) = merged else { break };
            let other = self.modules.remove(b);
            self.imported
                .values_mut()
                .for_each(|at| match (*at).cmp(&b) {
                    std::cmp::Ordering::Equal => *at = a,
                    std::cmp::Ordering::Greater => *at -= 1,
                    std::cmp::Ordering::Less => {}
                });
            let m = &mut self.modules[a];
            m.routes.extend(other.routes);
            m.was.push(other.file);
            m.was.extend(other.was);
            if let Body::Source { code, .. } = &mut m.body {
                *code = own;
            }
        }
        // Every page takes a shared component from the same file, so blocks that hold it are alike.
        let files: Vec<String> = self.modules.iter().map(|m| import_path(&m.file)).collect();
        for m in &mut self.modules {
            for d in m.scope.values_mut() {
                if let Decl::Import(i) = d
                    && let Some(module) = self.imported.get(&i.from)
                {
                    i.from = files[*module].clone();
                }
            }
        }
        // What has the same name by chance gets another. What most pages show keeps it.
        for i in 0..self.modules.len() {
            let name = self.modules[i].name.clone();
            let own = (std::cmp::Reverse(self.modules[i].routes.len()), i);
            let first = (self.modules.iter().enumerate())
                .filter(|(_, m)| m.name == name)
                .all(|(k, m)| own <= (std::cmp::Reverse(m.routes.len()), k));
            if self.modules[i].is_page || first {
                continue;
            }
            let ns = self.modules[i].ns.clone();
            let to = self.free_name(&[format!("{}{name}", names::page(&ns))], &ns);
            // Within a page a name stands for one component.
            let routes = self.modules[i].routes.clone();
            for m in (self.modules.iter_mut()).filter(|m| !m.routes.is_disjoint(&routes)) {
                if let Body::Source { code, .. } = &mut m.body {
                    rename_code(code, &name, &to);
                }
                if let Some(mut d) = m.scope.remove(&name) {
                    if let Decl::Import(i) = &mut d {
                        i.name = to.clone();
                    }
                    m.scope.insert(to.clone(), d);
                }
            }
            let m = &mut self.modules[i];
            m.exports
                .iter_mut()
                .filter(|e| **e == name)
                .for_each(|e| *e = to.clone());
            m.name = to.clone();
            proof.rename(&routes, &name, &to);
        }
    }

    /// The code of two modules, if one file can say both.
    fn agree(&self, a: usize, b: usize) -> Option<Code> {
        let (a, b) = (&self.modules[a], &self.modules[b]);
        let (Body::Source { code: x, .. }, Body::Source { code: y, .. }) = (&a.body, &b.body)
        else {
            return None;
        };
        let from = |i: &Import| match self.imported.get(&i.from) {
            Some(module) => format!("{module}"),
            None => i.from.clone(),
        };
        let same = |(x, y): (&Decl, &Decl)| match (x, y) {
            (Decl::Import(x), Decl::Import(y)) => {
                from(x) == from(y) && (&x.name, x.is_type) == (&y.name, y.is_type)
            }
            (x, y) => x == y,
        };
        if !a.scope.keys().eq(b.scope.keys())
            || !a.scope.values().zip(b.scope.values()).all(same)
            || x.pieces.len() != y.pieces.len()
        {
            return None;
        }
        // Names of the two mean the same now: compare them where the first one stands.
        let around = [
            a.around(),
            Around {
                scope: &a.scope,
                ..b.around()
            },
        ];
        let agreed = x.pieces.iter().zip(&y.pieces).map(|(x, y)| match (x, y) {
            (Piece::Text(x), Piece::Text(y)) => (x == y).then(|| Piece::Text(x.clone())),
            (Piece::Jsx(x), Piece::Jsx(y)) => {
                let mut merged = x.clone();
                unify::agree(&mut merged, y, &around).then_some(Piece::Jsx(merged))
            }
            _ => None,
        });
        Some(Code {
            pieces: agreed.collect::<Option<_>>()?,
            ..x.clone()
        })
    }

    /// A component that is named after nothing but its page is called after the part of the page
    /// that shows it, now that these have names.
    fn name_by_place(&mut self) {
        let of_place: Vec<usize> = (0..self.modules.len())
            .filter(|i| self.modules[*i].of_place.is_some())
            .collect();
        // What holds others is named first.
        for i in of_place.into_iter().rev() {
            let name = self.modules[i].name.clone();
            let mut callers = self.modules.iter().filter(|m| {
                let mut calls = false;
                m.each(&mut |e| calls |= e.tag == name);
                calls && m.name != name
            });
            let (Some(caller), None) = (callers.next(), callers.next()) else {
                continue;
            };
            let noun = self.modules[i].of_place.unwrap_or("Block");
            let to = names::with(&caller.called(), noun);
            let ns = self.modules[i].ns.clone();
            let bare = name.trim_end_matches(|c: char| c.is_ascii_digit());
            if caller.is_page || bare == to {
                continue;
            }
            let to = self.free_name(&[to], &ns);
            for m in &mut self.modules {
                m.each_mut(&mut |e| {
                    if e.tag == name {
                        e.tag = to.clone();
                    }
                });
            }
            let made = [&mut self.report.sections];
            for list in made {
                list.iter_mut()
                    .filter(|n| **n == name)
                    .for_each(|n| *n = to.clone());
            }
            if let Some(times) = self.report.repeated.remove(&name) {
                self.report.repeated.insert(to.clone(), times);
            }
            let m = &mut self.modules[i];
            m.exports = vec![to.clone()];
            m.name = to;
        }
    }

    /// Which page shows what, by the calls that are left.
    fn find_routes(&mut self) {
        let index: BTreeMap<String, usize> = (self.modules.iter().enumerate())
            .map(|(i, m)| (m.name.clone(), i))
            .collect();
        let calls: Vec<BTreeSet<usize>> = (self.modules.iter())
            .map(|m| {
                let mut out = BTreeSet::new();
                m.each(&mut |e| out.extend(index.get(&e.tag).copied()));
                out
            })
            .collect();
        let mut routes: Vec<BTreeSet<String>> = vec![BTreeSet::new(); self.modules.len()];
        for (page, m) in self.modules.iter().enumerate().filter(|(_, m)| m.is_page) {
            let mut open = vec![page];
            let mut seen = BTreeSet::new();
            while let Some(at) = open.pop() {
                if seen.insert(at) {
                    routes[at].extend(m.routes.iter().cloned());
                    open.extend(calls[at].iter().copied());
                }
            }
        }
        for (m, routes) in self.modules.iter_mut().zip(routes) {
            // A component that no page shows stays with the page it was written for.
            if !routes.is_empty() {
                m.routes = routes;
            }
        }
    }

    fn place(&mut self, spoken_for: &BTreeSet<String>) {
        self.find_routes();
        let mut taken = spoken_for.clone();
        for m in &mut self.modules {
            if m.is_page {
                continue;
            }
            let icon = matches!(&m.body, Body::Made { root } if root.tag == "svg");
            let dir = match m.routes.len() {
                _ if icon => "icons",
                0 | 1 => &m.ns,
                _ => "shared",
            };
            let base = format!("src/components/{dir}/{}", kebab(&m.name));
            let numbered = (2..).map(|i| format!("{base}-{i}.tsx"));
            let mut all = std::iter::once(format!("{base}.tsx")).chain(numbered);
            let file = all.find(|f| !taken.contains(f)).unwrap_or(base);
            taken.insert(file.clone());
            if !m.is_made() && m.file != file {
                self.report.moved.insert(m.file.clone(), file.clone());
            }
            let was = m.was.iter().map(|was| (was.clone(), file.clone()));
            self.report.moved.extend(was);
            if m.routes.len() > 1 {
                self.report.shared.push(file.clone());
            }
            m.file = file;
        }
        for m in self.modules.iter().filter(|m| !m.is_page) {
            for route in &m.routes {
                let files = self.report.of_page.entry(route.clone()).or_default();
                files.push(m.file.clone());
            }
        }
    }

    /// A component that one page shows can say outright which link is the current one.
    fn settle_current(&mut self) {
        for m in self.modules.iter_mut().filter(|m| m.routes.len() == 1) {
            let routes = m.routes.clone();
            m.each_mut(&mut |e| {
                let known = e.str("href").map(|h| routes.contains(unify::path(h)));
                let Some(own) = known else { return };
                e.attrs
                    .retain(|a| own || !matches!(a.value, Value::Current(_)));
                for a in &mut e.attrs {
                    a.value = match &a.value {
                        Value::Current(said) => Value::Str(said.clone()),
                        Value::CurrentClass { base, said, other } => {
                            let more = if own { said } else { other };
                            Value::Str(format!("{base} {more}").trim().to_owned())
                        }
                        _ => continue,
                    };
                }
            });
        }
    }

    fn written(&self, m: &Module) -> String {
        let mut current = false;
        m.each(&mut |e| {
            current |= e.attrs.iter().any(|a| a.value.is_current());
        });
        let hook = "const isCurrent = useIsCurrent()";
        let mut needed = BTreeSet::new();
        let (header, body) = match &m.body {
            Body::Source { header, code } => {
                needed.extend(code.free());
                let mut text = print::code(code, 0);
                if current {
                    let start = text.find("export function ").unwrap_or(0);
                    let at = text[start..]
                        .find("{\n")
                        .map_or(text.len(), |i| start + i + 2);
                    text.insert_str(at, &format!("  {hook}\n"));
                }
                (header.clone(), text)
            }
            Body::Made { root } => {
                needed.extend(root.free());
                let hook = if current {
                    format!("  {hook}\n")
                } else {
                    String::new()
                };
                let mut root = root.clone();
                let classes = named_classes(&mut root);
                let mut text: String = classes.iter().map(said_first).collect();
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&made_text(&m.name, &m.props, &root, &hook));
                (String::new(), text)
            }
        };
        for p in &m.props {
            if let Ty::Raw(ty) = &p.ty {
                needed.extend(unify::words(ty).map(str::to_owned));
            }
        }
        // By file, what is imported from it.
        let mut imports: BTreeMap<String, BTreeSet<(String, String, bool)>> = BTreeMap::new();
        let mut import = |from: String, name: &str, local: &str, is_type: bool| {
            let one = (name.to_owned(), local.to_owned(), is_type);
            imports.entry(from).or_default().insert(one);
        };
        if m.props.iter().any(|p| p.ty == Ty::Nodes) {
            import("react".into(), "ReactNode", "ReactNode", true);
        }
        if current {
            import(
                "@/lib/use-is-current".into(),
                "useIsCurrent",
                "useIsCurrent",
                false,
            );
        }
        for name in &needed {
            match m.scope.get(name) {
                Some(Decl::Import(i)) => {
                    let from = match self.imported.get(&i.from) {
                        Some(at) => import_path(&self.modules[*at].file),
                        None => i.from.clone(),
                    };
                    import(from, &i.name, name, i.is_type);
                }
                Some(_) => {}
                None => {
                    if let Some(of) = self.modules.iter().find(|o| o.is_made() && o.name == *name) {
                        import(import_path(&of.file), name, name, false);
                    }
                }
            }
        }
        let mut out = String::new();
        if !header.is_empty() {
            out.push_str(&header);
            out.push('\n');
        }
        let mut lines: Vec<(bool, String)> = Vec::new();
        for (from, names) in &imports {
            let types = names.iter().all(|(.., is_type)| *is_type);
            let mut whole = Vec::new();
            let mut parts = Vec::new();
            for (name, local, is_type) in names {
                let prefix = if *is_type && !types { "type " } else { "" };
                match name.as_str() {
                    "default" => whole.push(local.clone()),
                    "*" => whole.push(format!("* as {local}")),
                    name if name == local => parts.push(format!("{prefix}{name}")),
                    name => parts.push(format!("{prefix}{name} as {local}")),
                }
            }
            let kind = if types { "import type" } else { "import" };
            let mut line = format!("{kind} {{ {} }} from '{from}'", parts.join(", "));
            if line.len() > print::WIDTH && parts.len() > 1 {
                line = format!("{kind} {{\n  {},\n}} from '{from}'", parts.join(",\n  "));
            }
            if !parts.is_empty() {
                lines.push((from.starts_with('@'), line));
            }
            for one in whole {
                lines.push((from.starts_with('@'), format!("{kind} {one} from '{from}'")));
            }
        }
        lines.sort();
        for (_, line) in &lines {
            out.push_str(line);
            out.push('\n');
        }
        if !lines.is_empty() {
            out.push('\n');
        }
        out + body.trim_end() + "\n"
    }
}

/// Classes that many elements of a file have, such as the cards of a list, are said once and go by
/// a name.
fn named_classes(root: &mut Element) -> Vec<(String, String)> {
    const USES: usize = 3;
    const WORDS: usize = 5;
    let long = |a: &tree::Attr| match &a.value {
        Value::Str(s) if a.name.to_lowercase().ends_with("classname") => {
            (s.split_whitespace().count() >= WORDS).then(|| s.clone())
        }
        _ => None,
    };
    let mut uses: Vec<(String, String, usize)> = Vec::new();
    root.each(&mut |e| {
        for a in &e.attrs {
            let Some(classes) = long(a) else { continue };
            match uses.iter_mut().find(|u| u.0 == classes) {
                Some(known) => known.2 += 1,
                None => {
                    let of = e.tag.rsplit('.').next().unwrap_or_default();
                    let (first, rest) = of.split_at(of.len().min(1));
                    let attr = format!("C{}", &a.name[a.name.len() - "lassName".len()..]);
                    uses.push((classes, first.to_lowercase() + rest + &attr, 1));
                }
            }
        }
    });
    uses.retain(|u| u.2 >= USES);
    let mut out: Vec<(String, String)> = Vec::new();
    let mut again: BTreeMap<String, usize> = BTreeMap::new();
    for (classes, name, _) in uses {
        let number = again.entry(name.clone()).or_default();
        *number += 1;
        let own = match *number {
            1 => name,
            n => format!("{name}{n}"),
        };
        out.push((own, classes));
    }
    root.each_mut(&mut |e| {
        for a in &mut e.attrs {
            let own = long(a).and_then(|classes| out.iter().find(|(_, own)| *own == classes));
            if let Some((name, _)) = own {
                a.value = Value::Slot(name.clone());
            }
        }
    });
    out
}

fn said_first((name, classes): &(String, String)) -> String {
    let classes = crate::semantic::emit::ts_string_lit(classes);
    format!("const {name} =\n  {classes}\n")
}

/// The text of a file with its named classes where they are used.
fn in_place(m: &Module, text: &str) -> String {
    let mut text = text.to_owned();
    if let Body::Made { root } = &m.body {
        for named in named_classes(&mut root.clone()) {
            let classes = crate::semantic::emit::attr_value(&named.1);
            text = text.replacen(&said_first(&named), "", 1);
            text = text.replace(&format!("={{{}}}", named.0), &format!("={classes}"));
        }
    }
    text
}

fn made_text(name: &str, props: &[Prop], root: &Element, hook: &str) -> String {
    let mut out = String::new();
    let mut taken = String::new();
    if !props.is_empty() {
        out.push_str(&format!("interface {name}Props {{\n"));
        for p in props {
            let optional = if p.optional { "?" } else { "" };
            out.push_str(&format!("  {}{optional}: {}\n", p.name, p.ty.written()));
        }
        out.push_str("}\n\n");
        let names: Vec<String> = (props.iter())
            .map(|p| match p.optional && p.in_class {
                true => format!("{} = ''", p.name),
                false => p.name.clone(),
            })
            .collect();
        taken = format!("{{ {} }}: {name}Props", names.join(", "));
        if taken.len() + name.len() + 22 > print::WIDTH {
            taken = format!("{{\n  {},\n}}: {name}Props", names.join(",\n  "));
        }
    }
    out.push_str(&format!("export function {name}({taken}) {{\n{hook}"));
    let one = print::element(root, 1);
    match one.trim_end().contains('\n') || one.len() + 7 > print::WIDTH {
        true => out.push_str(&format!("  return (\n{}  )\n}}\n", print::element(root, 2))),
        false => out.push_str(&format!("  return {}\n}}\n", one.trim())),
    }
    out
}

/// Take the marks of the emitters out of files that are left as they are.
pub fn without_marks(files: &mut BTreeMap<String, Vec<u8>>) {
    // In a report the sources are texts of JSON.
    let mark = format!(r#"(?:\\n)?\s*\b{MARK}=\\?"[^"\\]*\\?""#);
    let mark = regex::Regex::new(&mark).expect("a pattern");
    let own = |p: &str| p.starts_with("src/") || p.starts_with(".mochi/semantic/");
    for (_, bytes) in files.iter_mut().filter(|(p, _)| own(p)) {
        if let Ok(text) = std::str::from_utf8(bytes)
            && text.contains(MARK)
        {
            *bytes = mark.replace_all(text, "").into_owned().into_bytes();
        }
    }
}

/// Lay out the sources of a project. `files` stays as it is when that fails.
pub fn outline(files: &mut BTreeMap<String, Vec<u8>>, pages: &[Page<'_>]) -> Result<Report> {
    // How often a class stands in a page.
    let times: Vec<BTreeMap<&str, usize>> = (pages.iter())
        .map(|p| {
            let mut times = BTreeMap::new();
            for c in p.doc.nodes.iter().flat_map(|n| &n.classes) {
                *times.entry(c.as_str()).or_default() += 1;
            }
            times
        })
        .collect();
    let named: Vec<BTreeMap<&str, usize>> = (pages.iter())
        .map(|p| {
            let mut times = BTreeMap::new();
            for c in p.doc.nodes.iter().filter_map(|n| n.attr("data-component")) {
                *times.entry(c).or_default() += 1;
            }
            times
        })
        .collect();
    let hints = |mark: Mark| {
        let Some((route, node)) = mark.0 else {
            return names::Hint::default();
        };
        let node = pages.get(route).and_then(|p| p.doc.nodes.get(node));
        node.map_or_else(names::Hint::default, |n| names::Hint {
            component: n.attr("data-component").map(str::to_owned),
            is_common: n
                .attr("data-component")
                .is_some_and(|c| named[route].get(c) > Some(&1)),
            classes: names::classes(n.classes.iter().filter(|c| times[route][c.as_str()] == 1)),
            common: names::classes(n.classes.iter().filter(|c| times[route][c.as_str()] > 1)),
        })
    };
    let mut out = files.clone();
    let mut modules = load(&out, pages)?;
    let mut proof = proof::Pages::new(&modules);
    let old: Vec<String> = modules.iter().map(|m| m.file.clone()).collect();
    let data = share_data(&mut out, pages);
    for m in &mut modules {
        for d in m.scope.values_mut() {
            if let Decl::Import(i) = d
                && let Some(to) = data.get(&i.from)
            {
                i.from = to.clone();
            }
        }
        mark_current(m);
    }
    learn_current(&mut modules);
    let imported = (modules.iter().enumerate())
        .map(|(i, m)| (import_path(&m.file), i))
        .collect();
    let mut world = World {
        modules,
        imported,
        hints: &hints,
        contents: Vec::new(),
        report: Report::default(),
    };
    world.share_components(&mut proof);
    world.find_repeats();
    world.find_sections();
    world.name_by_place();
    world.find_routes();
    world.settle_current();
    old.iter().for_each(|file| {
        out.remove(file);
    });
    let spoken_for = out.keys().cloned().collect();
    world.share_content(&spoken_for);
    world.report.compared = proof.check(&world)?;
    world.place(&spoken_for);
    let mut current = false;
    for m in &world.modules {
        if m.is_page {
            let mut own = 0;
            m.each(&mut |e| own += usize::from(e.is_html()));
            let routes = m.routes.iter().cloned();
            world.report.plain.extend(routes.map(|r| (r, own)));
        }
        let text = world.written(m);
        ensure!(!text.contains('§'), "{}: a slot without a name", m.file);
        let read =
            tree::parse(&in_place(m, &text)).with_context(|| format!("writing {}", m.file))?;
        proof::reads_back(m, &read.body)?;
        current |= text.contains("useIsCurrent");
        let lines = text.lines().count();
        if lines > LONGEST {
            world.report.long.insert(m.file.clone(), lines);
        }
        out.insert(m.file.clone(), text.into_bytes());
    }
    for c in &world.contents {
        out.insert(c.file.clone(), c.written().into_bytes());
        world.report.contents.push(c.file.clone());
    }
    if current {
        out.insert(
            "src/lib/use-is-current.ts".into(),
            template::IS_CURRENT.into(),
        );
    }
    let moved = world.report.moved.clone();
    for (path, bytes) in out
        .iter_mut()
        .filter(|(p, _)| p.starts_with(".mochi/semantic/"))
    {
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        if path.ends_with(".json") || path.ends_with(".md") {
            let mut text = text.to_owned();
            for (from, to) in &moved {
                text = text.replace(from, to);
            }
            *bytes = text.into_bytes();
        }
    }
    without_marks(&mut out);
    *files = out;
    Ok(world.report)
}

#[cfg(test)]
mod tests;
