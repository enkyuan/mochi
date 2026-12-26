//! Build an IR [`Doc`] from a saved capture, or from an HTML string (fixtures,
//! static sources). Both go through the same role/name resolution.
use super::{Doc, NameSource, Node, NodeId, Rect, RoleSource, aria};
use crate::evidence::operated::Recorded;
use crate::evidence::{Capture, Content};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Computed properties kept on IR nodes: visibility, layering, and the cues that
/// distinguish modal surfaces and clickable non-semantic elements.
pub const STYLE_KEYS: &[&str] = &[
    "display",
    "visibility",
    "position",
    "overflow-x",
    "overflow-y",
    "opacity",
    "pointer-events",
    "cursor",
    "z-index",
    "transform",
    "inset",
    "top",
    "left",
    "right",
    "bottom",
    "width",
    "height",
    "flex-direction",
    "grid-template-columns",
    "transition-property",
    "transition-duration",
    "animation-name",
    "background-color",
    "color",
    "font-family",
    "font-size",
    "font-weight",
    "line-height",
    "letter-spacing",
    // The browser lists the longhand; a capture from an older one has only the shorthand.
    "white-space-collapse",
    "white-space",
    "border-radius",
    "box-shadow",
    "padding",
    "gap",
    "clip-path",
];

/// Version of the page model (`mochi semantic --page-model`). The page model is the agent
/// contract: it is written field by field below, not derived from the IR's serde shape, so the
/// IR can change without changing it. Any change to its fields is a new version.
pub const PAGE_MODEL_SCHEMA: &str = "mochi.page-model/1";

/// Computed properties the page model carries, each one only if the capture recorded it: the
/// raw facts a visibility rule judges (agent-policy `collectText` on feat/agent-policy), no
/// verdict. Every key is also in [`STYLE_KEYS`], or the IR would never hold it.
const PAGE_MODEL_STYLE: &[&str] = &[
    "display",
    "visibility",
    "opacity",
    "pointer-events",
    "clip-path",
    "transform",
    "position",
    "overflow-x",
    "overflow-y",
    "left",
    "top",
    "width",
    "height",
    "font-size",
    "color",
    "background-color",
];

/// One captured page as the agent surface reads it. Node ids are capture indices.
#[derive(Debug, Serialize)]
pub struct PageModel {
    pub schema: &'static str,
    pub url: String,
    pub title: String,
    pub viewport: Option<PageViewport>,
    pub nodes: Vec<PageNode>,
}

#[derive(Debug, Serialize)]
pub struct PageViewport {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PageNode {
    Text {
        id: NodeId,
        parent: Option<NodeId>,
        text: String,
    },
    Element {
        id: NodeId,
        parent: Option<NodeId>,
        tag: String,
        /// Every captured attribute, except the value of a password or file input.
        attrs: BTreeMap<String, String>,
        /// [`PAGE_MODEL_STYLE`] properties the capture recorded; empty for HTML sources.
        style: BTreeMap<String, String>,
        bounds: Option<PageBounds>,
        role: Option<String>,
        role_source: Option<&'static str>,
        name: Option<String>,
        name_source: Option<&'static str>,
    },
}

#[derive(Debug, Serialize)]
pub struct PageBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The input types whose value the capture never records (src/source_capture.js); the page
/// model drops it too, for captures written by anything else.
fn sensitive_value(tag: &str, attrs: &BTreeMap<String, String>, name: &str) -> bool {
    name == "value"
        && tag == "input"
        && attrs
            .get("type")
            .is_some_and(|t| matches!(t.trim().to_ascii_lowercase().as_str(), "password" | "file"))
}

impl Doc {
    /// The page model of this document: tree, attributes, the visibility facts, bounds, role and
    /// name with their sources. A projection: nothing here is judged or inferred.
    pub fn page_model(&self) -> PageModel {
        let nodes = self
            .resting()
            .iter()
            .map(|n| match &n.text {
                Some(text) => PageNode::Text {
                    id: n.id,
                    parent: n.parent,
                    text: text.clone(),
                },
                None => PageNode::Element {
                    id: n.id,
                    parent: n.parent,
                    tag: n.tag.clone(),
                    attrs: n
                        .attrs
                        .iter()
                        .filter(|(name, _)| !sensitive_value(&n.tag, &n.attrs, name))
                        .map(|(name, value)| (name.clone(), value.clone()))
                        .collect(),
                    style: PAGE_MODEL_STYLE
                        .iter()
                        .filter_map(|k| n.style(k).map(|v| ((*k).to_owned(), v.to_owned())))
                        .collect(),
                    bounds: n.bounds.map(|b| PageBounds {
                        x: b.x,
                        y: b.y,
                        width: b.width,
                        height: b.height,
                    }),
                    role: n.role.clone(),
                    role_source: n.role_source.map(|s| match s {
                        RoleSource::Explicit => "explicit",
                        RoleSource::Implicit => "implicit",
                    }),
                    name: n.name.clone(),
                    name_source: n.name_source.map(|s| match s {
                        NameSource::LabelledBy => "labelledby",
                        NameSource::AriaLabel => "aria_label",
                        NameSource::NativeLabel => "native_label",
                        NameSource::Content => "content",
                        NameSource::Title => "title",
                        NameSource::Placeholder => "placeholder",
                    }),
                },
            })
            .collect();
        PageModel {
            schema: PAGE_MODEL_SCHEMA,
            url: self.url.clone(),
            title: self.title.clone(),
            viewport: self
                .viewport
                .map(|(width, height)| PageViewport { width, height }),
            nodes,
        }
    }
}

impl Doc {
    /// Build from one captured page. Node ids are the capture's node indices.
    pub fn from_capture(capture: &Capture) -> Result<Doc> {
        Doc::with_states(capture, Arc::default())
    }

    /// Build from one captured page and what operating its controls showed. The nodes that only
    /// a state shows follow those of the page, and are no children of what they were added to.
    pub fn with_states(capture: &Capture, recorded: Arc<Recorded>) -> Result<Doc> {
        let at_rest = capture.nodes.len();
        let mut nodes: Vec<Node> = Vec::with_capacity(at_rest + recorded.nodes.len());
        for (id, raw) in capture.nodes.iter().chain(&recorded.nodes).enumerate() {
            ensure!(
                raw.parent.map(|p| p < id).unwrap_or(true),
                "capture node {id} does not follow its parent"
            );
            nodes.push(match &raw.content {
                Content::Text { value } => Node {
                    id,
                    parent: raw.parent,
                    children: Vec::new(),
                    tag: String::new(),
                    text: Some(value.clone()),
                    attrs: BTreeMap::new(),
                    classes: Vec::new(),
                    style: BTreeMap::new(),
                    bounds: None,
                    role: None,
                    role_source: None,
                    name: None,
                    name_source: None,
                },
                Content::Element {
                    tag,
                    attributes,
                    style,
                    bounds,
                    ..
                } => {
                    let attrs: BTreeMap<String, String> = attributes
                        .iter()
                        .map(|a| (a.name.clone(), a.value.clone()))
                        .collect();
                    let classes = classes_of(&attrs);
                    let own = style.checked_sub(capture.styles.len());
                    let computed = match own {
                        None => capture.styles.get(*style),
                        Some(own) => recorded.styles.get(own),
                    };
                    let style = STYLE_KEYS
                        .iter()
                        .filter_map(|k| {
                            computed
                                .and_then(|m| m.get(*k))
                                .map(|v| ((*k).to_owned(), v.clone()))
                        })
                        .collect();
                    Node {
                        id,
                        parent: raw.parent,
                        children: Vec::new(),
                        tag: tag.clone(),
                        text: None,
                        attrs,
                        classes,
                        style,
                        bounds: Some(Rect {
                            x: bounds.x,
                            y: bounds.y,
                            width: bounds.width,
                            height: bounds.height,
                        }),
                        role: None,
                        role_source: None,
                        name: None,
                        name_source: None,
                    }
                }
            });
        }
        let mut doc = Doc {
            url: capture.url.clone(),
            title: capture.metadata.title.clone(),
            viewport: Some((capture.viewport.width, capture.viewport.height)),
            nodes,
            by_id: BTreeMap::new(),
            at_rest,
            state_of: recorded.state_of(),
            recorded,
        };
        doc.finish();
        Ok(doc)
    }

    /// Build from an HTML document or fragment. No computed style is available.
    pub fn from_html(html: &str) -> Doc {
        let parsed = scraper::Html::parse_document(html);
        let mut ids: HashMap<_, NodeId> = HashMap::new();
        let mut nodes: Vec<Node> = Vec::new();
        for node in parsed.tree.root().descendants() {
            let (tag, text, attrs) = match node.value() {
                scraper::Node::Element(el) => (
                    el.name().to_owned(),
                    None,
                    el.attrs()
                        .map(|(k, v)| (k.to_owned(), v.to_owned()))
                        .collect::<BTreeMap<_, _>>(),
                ),
                scraper::Node::Text(t) => (String::new(), Some(t.to_string()), BTreeMap::new()),
                _ => continue,
            };
            let parent = node.ancestors().find_map(|a| ids.get(&a.id()).copied());
            let id = nodes.len();
            ids.insert(node.id(), id);
            let classes = classes_of(&attrs);
            nodes.push(Node {
                id,
                parent,
                children: Vec::new(),
                tag,
                text,
                attrs,
                classes,
                style: BTreeMap::new(),
                bounds: None,
                role: None,
                role_source: None,
                name: None,
                name_source: None,
            });
        }
        let mut doc = Doc {
            url: String::new(),
            title: String::new(),
            viewport: None,
            at_rest: nodes.len(),
            nodes,
            by_id: BTreeMap::new(),
            recorded: Arc::default(),
            state_of: Vec::new(),
        };
        doc.finish();
        if let Some(t) = doc.nodes.iter().find(|n| n.tag == "title").map(|n| n.id) {
            doc.title = doc.text_content(t, 200);
        }
        doc
    }

    fn finish(&mut self) {
        let added: BTreeSet<NodeId> = self.recorded.roots().collect();
        for i in (0..self.nodes.len()).filter(|i| !added.contains(i)) {
            if let Some(p) = self.nodes[i].parent {
                self.nodes[p].children.push(i);
            }
        }
        for n in &self.nodes {
            if let Some(id) = n.attr("id")
                && !id.is_empty()
            {
                self.by_id.entry(id.to_owned()).or_insert(n.id);
            }
        }
        aria::resolve_roles(self);
        aria::resolve_names(self);
    }
}

fn classes_of(attrs: &BTreeMap<String, String>) -> Vec<String> {
    attrs
        .get("class")
        .map(|c| c.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page-model key the IR does not keep would be silently absent from every page model.
    #[test]
    fn every_page_model_property_is_kept_by_the_ir() {
        for key in PAGE_MODEL_STYLE {
            assert!(STYLE_KEYS.contains(key), "{key} is not in STYLE_KEYS");
        }
    }
}
