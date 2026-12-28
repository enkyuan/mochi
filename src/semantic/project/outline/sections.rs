//! Pages as a list of named sections, and long components in parts that fit on a screen.
use super::names;
use super::print;
use super::tree::{Element, Id, Node, Value};
use super::unify::count;
use super::{LONGEST, World};

/// A part with fewer lines says less than its name.
const SHORTEST: usize = 12;
/// How long a file becomes before parts are taken out: the imports and props come on top.
const ROOM: usize = LONGEST - 40;

fn lines(e: &Element) -> usize {
    print::element(e, 0).lines().count()
}

fn node_lines(n: &Node) -> usize {
    print::nodes(std::slice::from_ref(n), 0).lines().count()
}

/// The elements in an element, and those in the code in it. Base UI gives the one in `render`
/// props of its own: it stays an element.
fn inside(e: &Element) -> Vec<&Element> {
    let mut out = Vec::new();
    for a in &e.attrs {
        match &a.value {
            Value::Code(c) if a.name != "render" => out.extend(c.elements()),
            Value::Nodes(n) => out.extend(of_nodes(n)),
            _ => {}
        }
    }
    out.extend(of_nodes(&e.children));
    out
}

fn of_nodes(nodes: &[Node]) -> Vec<&Element> {
    let mut out = Vec::new();
    for n in nodes {
        match n {
            Node::Element(e) => out.push(e),
            Node::Code(c) => out.extend(c.elements()),
            Node::Text(_) | Node::Slot(_) => {}
        }
    }
    out
}

const LANDMARKS: &[&str] = &[
    "header", "footer", "nav", "main", "section", "aside", "article",
];

impl World<'_> {
    pub(super) fn find_sections(&mut self) {
        let pages = (0..self.modules.len()).filter(|m| self.modules[*m].is_page);
        for page in pages.collect::<Vec<_>>() {
            let mut chosen: Vec<Id> = Vec::new();
            let mut whole = 0;
            for root in self.modules[page].roots() {
                whole += count(root);
            }
            for root in self.modules[page].roots() {
                self.sections_of(page, root, whole, &mut chosen);
            }
            for id in chosen {
                self.take_out(page, id, true);
            }
        }
        // Parts of parts, until every file is short enough or cannot get shorter.
        let mut at = 0;
        while at < self.modules.len() {
            while let Some(id) = self.part_of(at).or_else(|| self.run_of(at)) {
                if !self.take_out(at, id, false) {
                    break;
                }
            }
            at += 1;
        }
    }

    /// The parts of a page that get a name. What only holds several of them stays in the page.
    fn sections_of(&self, page: usize, e: &Element, whole: usize, out: &mut Vec<Id>) {
        for c in inside(e) {
            let size = count(c);
            let parts: Vec<&Element> = inside(c);
            let largest = parts.iter().map(|p| count(p)).max().unwrap_or(0);
            let holds = parts.iter().filter(|p| LANDMARKS.contains(&p.tag.as_str()));
            let frame = c.tag == "main"
                || c.tag.is_empty()
                || !matches!(
                    c.tag.as_str(),
                    "section" | "header" | "footer" | "nav" | "aside" | "ul" | "ol" | "svg"
                ) && size > 20
                    && (holds.count() > 0 || size * 2 > whole && parts.len() > 1)
                || size * 2 > whole && size > 40 && largest * 20 > size * 19 && parts.len() == 1;
            let extractable = c.is_html() && self.unify(&[(page, c)]).is_some();
            if frame || !extractable {
                self.sections_of(page, c, whole, out);
            } else if size >= 4 || lines(c) >= SHORTEST {
                out.push(c.id);
            }
        }
    }

    fn is_long(&self, module: usize) -> Option<usize> {
        let all: usize = match &self.modules[module].body {
            super::Body::Source { code, .. } => print::code(code, 0).lines().count(),
            super::Body::Made { root } => lines(root),
        };
        (all > ROOM).then_some(all)
    }

    /// Many small elements next to each other, as in a drawing, have no part that is worth a name:
    /// the last of them go together.
    fn run_of(&mut self, module: usize) -> Option<Id> {
        self.is_long(module)?;
        let of = |e: &Element| e.children.iter().map(node_lines).sum::<usize>();
        let mut most: Option<(usize, Id)> = None;
        self.modules[module].each(&mut |e| {
            let own = of(e);
            if e.children.len() > 8 && most.is_none_or(|(before, _)| own > before) {
                most = Some((own, e.id));
            }
        });
        let (_, id) = most.filter(|(own, _)| *own > ROOM / 2)?;
        let fragment = Element::new("");
        let taken = fragment.id;
        let mut fragment = Some(fragment);
        self.modules[module].each_mut(&mut |e| {
            if e.id.0 != id.0 {
                return;
            }
            let Some(mut fragment) = fragment.take() else {
                return;
            };
            let half = of(e) / 2;
            let mut kept = 0;
            let fits = |n: &&Node| {
                kept += node_lines(n);
                kept <= half
            };
            let at = e.children.iter().take_while(fits).count().max(1);
            fragment.children = e.children.split_off(at);
            e.children.push(Node::Element(fragment));
        });
        Some(taken)
    }

    /// The part of a long file to take out next: the largest that leaves something behind.
    fn part_of(&self, module: usize) -> Option<Id> {
        let all = self.is_long(module)?;
        let m = &self.modules[module];
        let mut best: Option<(usize, Id)> = None;
        let mut open: Vec<&Element> = m.roots().into_iter().flat_map(inside).collect();
        while let Some(e) = open.pop() {
            let own = lines(e);
            if own < SHORTEST {
                continue;
            }
            let fits = own * 5 <= all * 3 && !e.tag.is_empty();
            if fits
                && best.is_none_or(|(most, _)| own >= most)
                && self.unify(&[(module, e)]).is_some()
            {
                best = Some((own, e.id));
            } else {
                open.extend(inside(e));
            }
        }
        best.map(|(_, id)| id)
    }

    fn take_out(&mut self, module: usize, id: Id, of_page: bool) -> bool {
        let m = &self.modules[module];
        let mut found = None;
        m.each(&mut |e| {
            if e.id.0 == id.0 {
                found = Some(e);
            }
        });
        let Some(e) = found else { return false };
        let Some(u) = self.unify(&[(module, e)]) else {
            return false;
        };
        let names = names::component(&[e], &m.called(), of_page, &[], self.hints);
        let name = self.extract(&[(module, id)], u, names);
        self.report.sections.push(name);
        true
    }
}
