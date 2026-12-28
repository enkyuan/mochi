//! The semantic IR: the captured DOM with its accessibility facts resolved
//! (effective role, accessible name, ARIA state) and the computed style facts
//! the pattern rules need. Every node keeps the index it had in the capture, so
//! each later decision can cite its evidence by node id.
mod aria;
mod build;

use crate::evidence::operated::{Recorded, State};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;

pub use aria::{implicit_role, is_interactive_role};
pub use build::STYLE_KEYS;

pub type NodeId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleSource {
    Explicit,
    Implicit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameSource {
    LabelledBy,
    AriaLabel,
    NativeLabel,
    Content,
    Title,
    Placeholder,
}

/// What the page does with the spaces and line breaks of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whitespace {
    /// A run of them is one space.
    Collapse,
    /// Spaces collapse, line breaks stay (`pre-line`).
    KeepBreaks,
    /// All of them stay (`pre`, `pre-wrap`, `break-spaces`).
    Keep,
}

impl Whitespace {
    /// The characters of `raw` the page shows. Only `Collapse` drops the spaces at the ends:
    /// whether they show depends on what is next to the text.
    pub fn shown(self, raw: &str) -> String {
        match self {
            Whitespace::Collapse => collapse_ws(raw),
            Whitespace::KeepBreaks => {
                let lines: Vec<&str> = raw.split('\n').collect();
                let last = lines.len() - 1;
                let line = |(i, line): (usize, &&str)| {
                    let mut s = collapse_ws(line);
                    if !s.is_empty() && i == 0 && line.starts_with(ascii_ws) {
                        s.insert(0, ' ');
                    }
                    if !s.is_empty() && i == last && line.ends_with(ascii_ws) {
                        s.push(' ');
                    }
                    s
                };
                lines
                    .iter()
                    .enumerate()
                    .map(line)
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Whitespace::Keep => raw.to_owned(),
        }
    }
}

/// The characters HTML collapses.
pub fn ascii_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

/// Does a text show nothing where whitespace collapses? A no-break space does show.
pub fn is_blank(s: &str) -> bool {
    s.chars().all(ascii_ws)
}

/// HTML whitespace collapsing: only ASCII whitespace separates words (a no-break space is text).
pub fn collapse_ws(s: &str) -> String {
    s.split(ascii_ws)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    /// Lowercase tag for elements (SVG keeps its camelCase); empty for text.
    pub tag: String,
    /// Text nodes only.
    pub text: Option<String>,
    pub attrs: BTreeMap<String, String>,
    pub classes: Vec<String>,
    /// Selected computed properties ([`STYLE_KEYS`]); empty for HTML sources.
    pub style: BTreeMap<String, String>,
    pub bounds: Option<Rect>,
    pub role: Option<String>,
    pub role_source: Option<RoleSource>,
    pub name: Option<String>,
    pub name_source: Option<NameSource>,
}

impl Node {
    pub fn is_element(&self) -> bool {
        self.text.is_none()
    }
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(String::as_str)
    }
    pub fn has_attr(&self, name: &str) -> bool {
        self.attrs.contains_key(name)
    }
    pub fn has_class(&self, class: &str) -> bool {
        self.classes.iter().any(|c| c == class)
    }
    pub fn role(&self) -> Option<&str> {
        self.role.as_deref()
    }
    /// `true`/`false` for a literal ARIA boolean; `None` when absent or `mixed`/`undefined`.
    pub fn aria_bool(&self, name: &str) -> Option<bool> {
        match self.attr(name)?.trim().to_ascii_lowercase().as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }
    pub fn style(&self, key: &str) -> Option<&str> {
        self.style.get(key).map(String::as_str)
    }
    /// Space separated id references (`aria-controls`, `aria-labelledby`, ...).
    pub fn id_refs(&self, name: &str) -> Vec<&str> {
        self.attr(name)
            .map(|v| v.split_whitespace().collect())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Doc {
    pub url: String,
    pub title: String,
    pub viewport: Option<(u32, u32)>,
    /// The nodes of the page, then those that exist only while a control is operated.
    pub nodes: Vec<Node>,
    /// First element carrying each `id` attribute.
    pub by_id: BTreeMap<String, NodeId>,
    /// How many nodes the page has at rest.
    pub at_rest: usize,
    /// What operating the controls showed.
    #[serde(skip)]
    pub recorded: Arc<Recorded>,
    /// By node after those at rest: the state that adds it.
    #[serde(skip)]
    pub state_of: Vec<usize>,
}

impl Doc {
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }
    /// The page as nobody has touched it.
    pub fn resting(&self) -> &[Node] {
        &self.nodes[..self.at_rest]
    }
    /// What each control did that was operated.
    pub fn states(&self) -> &[State] {
        &self.recorded.states
    }
    /// The state that adds a node; `None` for one that is there at rest.
    pub fn added_by(&self, id: NodeId) -> Option<usize> {
        self.state_of.get(id.checked_sub(self.at_rest)?).copied()
    }
    /// Put a file for windows of some size before the others of a `<picture>`.
    pub fn add_source(&mut self, picture: NodeId, media: &str, files: &str) {
        let id = self.nodes.len();
        let attrs = [("media", media), ("srcset", files)];
        self.nodes.push(Node {
            id,
            parent: Some(picture),
            children: Vec::new(),
            tag: "source".into(),
            text: None,
            attrs: attrs.map(|(n, v)| (n.into(), v.into())).into(),
            classes: Vec::new(),
            style: BTreeMap::new(),
            bounds: None,
            role: None,
            role_source: None,
            name: None,
            name_source: None,
        });
        self.nodes[picture].children.insert(0, id);
    }
    pub fn element_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|c| self.nodes[*c].is_element())
    }
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.nodes[id].parent, |p| self.nodes[*p].parent)
    }
    /// Pre-order descendants, excluding `id` itself.
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = self.nodes[id].children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(self.nodes[n].children.iter().rev().copied());
        }
        out
    }
    /// How the text node `id` is shown: the captured `white-space` of the element around it, or
    /// what the browser does with that element when the source has no computed styles.
    pub fn whitespace(&self, id: NodeId) -> Whitespace {
        for a in self.ancestors(id) {
            let n = &self.nodes[a];
            // The value of a field, however the field shows it.
            if n.tag == "textarea" {
                return Whitespace::Keep;
            }
            let kept = n
                .style("white-space-collapse")
                .or_else(|| n.style("white-space"));
            match kept {
                Some("collapse" | "normal" | "nowrap") => return Whitespace::Collapse,
                Some("preserve-breaks" | "pre-line") => return Whitespace::KeepBreaks,
                Some(_) => return Whitespace::Keep,
                None if n.tag == "pre" => return Whitespace::Keep,
                None => {}
            }
        }
        Whitespace::Collapse
    }
    /// The text node `id` and the text nodes right after it: one run of text on the page.
    pub fn text_run(&self, id: NodeId) -> Vec<NodeId> {
        let siblings = match self.nodes[id].parent {
            Some(p) => self.nodes[p].children.as_slice(),
            None => &[],
        };
        siblings
            .iter()
            .copied()
            .skip_while(|s| *s != id)
            .take_while(|s| self.nodes[*s].text.is_some())
            .collect()
    }
    /// The captured characters of a [`Doc::text_run`].
    pub fn run_text(&self, run: &[NodeId]) -> String {
        run.iter()
            .filter_map(|n| self.nodes[*n].text.as_deref())
            .collect()
    }
    pub fn is_ancestor(&self, ancestor: NodeId, node: NodeId) -> bool {
        self.ancestors(node).any(|a| a == ancestor)
    }
    pub fn lowest_common_ancestor(&self, ids: &[NodeId]) -> Option<NodeId> {
        let first = *ids.first()?;
        let mut chain: Vec<NodeId> = std::iter::once(first)
            .chain(self.ancestors(first))
            .collect();
        for &other in &ids[1..] {
            chain.retain(|c| *c == other || self.is_ancestor(*c, other));
        }
        chain.first().copied()
    }
    pub fn resolve(&self, id_ref: &str) -> Option<NodeId> {
        self.by_id.get(id_ref).copied()
    }
    /// Controlled elements from `aria-controls`, in order, ignoring dangling ids.
    pub fn controlled(&self, id: NodeId) -> Vec<NodeId> {
        self.nodes[id]
            .id_refs("aria-controls")
            .into_iter()
            .filter_map(|r| self.resolve(r))
            .collect()
    }
    /// The element whose `aria-controls` or `aria-labelledby` names `id`.
    pub fn controllers_of(&self, id: NodeId) -> Vec<NodeId> {
        let Some(dom_id) = self.nodes[id].attr("id") else {
            return Vec::new();
        };
        self.nodes
            .iter()
            .filter(|n| {
                n.is_element()
                    && (n.id_refs("aria-controls").contains(&dom_id)
                        || n.id_refs("aria-owns").contains(&dom_id))
            })
            .map(|n| n.id)
            .collect()
    }
    /// Removed from the rendering or accessibility tree by the node itself.
    pub fn self_hidden(&self, id: NodeId) -> bool {
        let n = &self.nodes[id];
        n.aria_bool("aria-hidden") == Some(true)
            || n.has_attr("hidden")
            || n.style("display") == Some("none")
            || n.style("visibility") == Some("hidden")
    }
    pub fn hidden(&self, id: NodeId) -> bool {
        self.self_hidden(id) || self.ancestors(id).any(|a| self.self_hidden(a))
    }
    pub fn inert(&self, id: NodeId) -> bool {
        let inert = |n: NodeId| {
            let node = &self.nodes[n];
            node.has_attr("inert") && node.attr("inert") != Some("false")
        };
        inert(id) || self.ancestors(id).any(inert)
    }
    /// Whitespace-normalized rendered text of the subtree (skips hidden subtrees,
    /// `script` and `style`), cut at `limit` characters.
    pub fn text_content(&self, id: NodeId, limit: usize) -> String {
        let mut out = String::new();
        self.collect_text(id, limit, &mut out, 0, true);
        let joined = out.split_whitespace().collect::<Vec<_>>().join(" ");
        joined.chars().take(limit).collect()
    }
    /// Like [`Doc::text_content`] but images contribute nothing: only text that is on the page.
    pub fn visible_text(&self, id: NodeId, limit: usize) -> String {
        let mut out = String::new();
        self.collect_text(id, limit, &mut out, 0, false);
        let joined = out.split_whitespace().collect::<Vec<_>>().join(" ");
        joined.chars().take(limit).collect()
    }
    fn collect_text(&self, id: NodeId, limit: usize, out: &mut String, depth: usize, alt: bool) {
        if out.len() > limit * 4 || depth > 512 {
            return;
        }
        let n = &self.nodes[id];
        if let Some(t) = &n.text {
            out.push_str(t);
            return;
        }
        // Content hidden from assistive technology or not rendered at all is not text;
        // `visibility`/opacity are animation states of the captured instant and do not count.
        let excluded = n.aria_bool("aria-hidden") == Some(true)
            || n.has_attr("hidden")
            || n.style("display") == Some("none");
        if matches!(n.tag.as_str(), "script" | "style" | "template") || excluded {
            return;
        }
        if n.tag == "img" {
            if let Some(alt) = n.attr("alt").filter(|_| alt) {
                out.push(' ');
                out.push_str(alt);
                out.push(' ');
            }
            return;
        }
        let block = !matches!(
            n.tag.as_str(),
            "span" | "a" | "b" | "i" | "em" | "strong" | "code" | "small" | "sup" | "sub"
        );
        if block {
            out.push(' ');
        }
        for &c in &n.children {
            self.collect_text(c, limit, out, depth + 1, alt);
        }
        if block {
            out.push(' ');
        }
    }
    /// Visible interactive descendants: native and role-based controls.
    pub fn interactive_descendants(&self, id: NodeId) -> Vec<NodeId> {
        self.descendants(id)
            .into_iter()
            .filter(|d| {
                let n = &self.nodes[*d];
                n.is_element()
                    && n.role().map(aria::is_interactive_role).unwrap_or(false)
                    && !self.hidden(*d)
            })
            .collect()
    }
}
