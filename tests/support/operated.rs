//! A page and what its controls did when they were operated, written as HTML.
//!
//! Elements go by their `id`, or by a `ref` when the page gives them none. That and two others are
//! taken off the element: `css="position: absolute"` stands for its computed style and
//! `box="0 0 100 40"` for its place.
use mochi::evidence::Capture;
use mochi::evidence::operated::{Recorded, Rest};
use mochi::semantic::ir::{Doc, NodeId};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// What one control did.
pub struct Did<'a> {
    control: &'a str,
    hovered: bool,
    within: Option<usize>,
    /// The element something is added to, the one it stands before, and its markup.
    adds: Vec<(&'a str, Option<&'a str>, &'a str)>,
    removes: Vec<&'a str>,
    changes: Vec<(&'a str, &'a str, Option<&'a str>)>,
    says: Vec<(&'a str, &'a str)>,
    ticks: Vec<(&'a str, bool)>,
    ends: Value,
    by: Option<&'a str>,
    closes: bool,
    copied: Option<&'a str>,
    away: Vec<&'a str>,
}

pub fn click(control: &str) -> Did<'_> {
    Did {
        control,
        hovered: false,
        within: None,
        adds: Vec::new(),
        removes: Vec::new(),
        changes: Vec::new(),
        says: Vec::new(),
        ticks: Vec::new(),
        ends: json!("again"),
        by: None,
        closes: false,
        copied: None,
        away: Vec::new(),
    }
}

pub fn hover(control: &str) -> Did<'_> {
    Did {
        hovered: true,
        ends: json!("leave"),
        ..click(control)
    }
}

// Every test program says of a control what it needs to.
#[allow(dead_code)]
impl<'a> Did<'a> {
    /// `html` goes to the end of an element.
    pub fn adds(mut self, into: &'a str, html: &'a str) -> Self {
        self.adds.push((into, None, html));
        self
    }

    pub fn adds_before(mut self, into: &'a str, before: &'a str, html: &'a str) -> Self {
        self.adds.push((into, Some(before), html));
        self
    }

    pub fn removes(mut self, element: &'a str) -> Self {
        self.removes.push(element);
        self
    }

    /// An attribute has this value then.
    pub fn sets(mut self, element: &'a str, attribute: &'a str, value: &'a str) -> Self {
        self.changes.push((element, attribute, Some(value)));
        self
    }

    pub fn drops(mut self, element: &'a str, attribute: &'a str) -> Self {
        self.changes.push((element, attribute, None));
        self
    }

    /// The first text of an element is another one.
    pub fn says(mut self, element: &'a str, text: &'a str) -> Self {
        self.says.push((element, text));
        self
    }

    /// A box of the browser's own is ticked then.
    pub fn ticks(mut self, element: &'a str) -> Self {
        self.ticks.push((element, true));
        self
    }

    pub fn ends(mut self, how: &str) -> Self {
        self.ends = json!(how);
        self
    }

    /// It is over by itself.
    pub fn for_a_while(mut self, milliseconds: u32) -> Self {
        self.ends = json!({ "itself": milliseconds });
        self
    }

    /// Another control ends it.
    pub fn ended_by(mut self, control: &'a str) -> Self {
        self.by = Some(control);
        self
    }

    /// The control stands in what the state with this number shows.
    pub fn within(mut self, state: usize) -> Self {
        self.within = Some(state);
        self
    }

    pub fn closes(mut self) -> Self {
        self.closes = true;
        self
    }

    /// Seen on a narrow page, where this element was out of sight before.
    pub fn slides_in(mut self, element: &'a str) -> Self {
        self.away.push(element);
        self
    }

    pub fn copies(mut self, text: &'a str) -> Self {
        self.copied = Some(text);
        self
    }
}

/// Nodes as a capture has them, with one style for each.
#[derive(Default)]
struct Nodes {
    nodes: Vec<Value>,
    styles: Vec<Value>,
    ids: HashMap<String, usize>,
}

impl Nodes {
    fn style(&mut self, css: &str) -> usize {
        let all = css.split(';').filter_map(|d| d.split_once(':'));
        let mut style = json!({"display": "block", "position": "static"});
        for (name, value) in all {
            style[name.trim()] = json!(value.trim());
        }
        let known = self.styles.iter().position(|s| *s == style);
        known.unwrap_or_else(|| {
            self.styles.push(style);
            self.styles.len() - 1
        })
    }

    /// Add what stands in `html` under `parent`, and return its outermost nodes. A whole page
    /// has no parent.
    fn add(&mut self, html: &str, parent: Option<usize>) -> Vec<usize> {
        let doc = Doc::from_html(html);
        let skipped = |n: NodeId| {
            parent.is_some() && matches!(doc.node(n).tag.as_str(), "html" | "head" | "body")
        };
        let mut place: HashMap<NodeId, usize> = HashMap::new();
        let mut tops = Vec::new();
        for n in doc.nodes.iter().filter(|n| !skipped(n.id)) {
            let at = self.nodes.len();
            place.insert(n.id, at);
            let around = n.parent.and_then(|p| place.get(&p).copied());
            if around.is_none() {
                tops.push(at);
            }
            let around = around.or(parent);
            if let Some(text) = &n.text {
                self.nodes
                    .push(json!({"parent": around, "kind": "text", "value": text}));
                continue;
            }
            let ours = ["css", "box", "ref"];
            let own = n.attrs.iter().filter(|(k, _)| !ours.contains(&k.as_str()));
            let attributes: Vec<Value> = own
                .map(|(name, value)| json!({"name": name, "namespace": null, "value": value}))
                .collect();
            let measured = n.attr("box").unwrap_or("0 0 200 20");
            let measured: Vec<f64> = (measured.split(' ')).map(|v| v.parse().unwrap()).collect();
            let [x, y, width, height] = measured[..] else {
                panic!("a box has four numbers: {measured:?}");
            };
            let style = self.style(n.attr("css").unwrap_or(""));
            self.nodes.push(json!({
                "parent": around, "kind": "element", "tag": n.tag,
                "namespace": "http://www.w3.org/1999/xhtml", "attributes": attributes,
                "style": style, "pseudo": {}, "control": null,
                "bounds": {"x": x, "y": y, "width": width, "height": height},
            }));
            if let Some(id) = n.attr("id").or_else(|| n.attr("ref")) {
                self.ids.entry(id.to_owned()).or_insert(at);
            }
        }
        tops
    }

    fn attribute(&self, node: usize, name: &str) -> Value {
        let mut all = self.nodes[node]["attributes"].as_array().unwrap().iter();
        let own = all.find(|a| a["name"] == name);
        own.map_or(Value::Null, |a| a["value"].clone())
    }

    /// The first text in an element.
    fn text(&self, node: usize) -> usize {
        let mut within = vec![false; self.nodes.len()];
        within[node] = true;
        for at in node + 1..self.nodes.len() {
            let parent = self.nodes[at]["parent"].as_u64();
            within[at] = parent.is_some_and(|p| within[p as usize]);
            if within[at] && self.nodes[at]["kind"] == "text" {
                return at;
            }
        }
        panic!("node {node} has no text");
    }
}

/// The page with everything that was seen, as the converter has it after loading a capture.
pub fn operated(html: &str, states: &[Did<'_>]) -> Doc {
    let mut all = Nodes::default();
    all.add(html, None);
    let at_rest = all.nodes.len();
    let mut away = std::collections::BTreeSet::new();
    let mut written = Vec::new();
    for did in states {
        let id = |all: &Nodes, name: &str| match all.ids.get(name) {
            Some(id) => *id,
            None => panic!("no element #{name}"),
        };
        let mut added = Vec::new();
        for (into, before, html) in &did.adds {
            let parent = id(&all, into);
            let next = before.map(|b| id(&all, b));
            let tops = all.add(html, Some(parent));
            for (at, top) in tops.iter().enumerate() {
                added.push(json!({"node": top, "before": tops.get(at + 1).copied().or(next)}));
            }
        }
        let changed = did.changes.iter().map(|(element, attribute, after)| {
            let node = id(&all, element);
            json!({"node": node, "attribute": attribute,
                   "before": all.attribute(node, attribute), "after": after})
        });
        let changed: Vec<Value> = changed.collect();
        let texts = did.says.iter().map(|(element, text)| {
            let node = all.text(id(&all, element));
            json!({"node": node, "before": all.nodes[node]["value"], "after": text})
        });
        let texts: Vec<Value> = texts.collect();
        let removed: Vec<usize> = did.removes.iter().map(|e| id(&all, e)).collect();
        let checked = did.ticks.iter();
        let checked = checked.map(|(e, on)| json!({"node": id(&all, e), "value": on}));
        let checked: Vec<Value> = checked.collect();
        away.extend((did.away.iter()).map(|e| (written.len(), id(&all, e))));
        let control = id(&all, did.control);
        let ends = match did.by {
            Some(other) => json!({ "by": id(&all, other) }),
            None => did.ends.clone(),
        };
        written.push(json!({
            "control": control, "action": if did.hovered { "hover" } else { "click" },
            "within": did.within, "added": added, "removed": removed, "changed": changed,
            "texts": texts, "checked": checked, "bounds": all.nodes[control]["bounds"], "ends": ends,
            "closes": did.closes, "copied": did.copied,
        }));
    }
    let shown = all.nodes.split_off(at_rest);
    let capture = json!({
        "schema_version": 1, "url": "https://example.test/",
        "metadata": {"title": "Fixture", "base_url": "https://example.test/", "lang": "en",
                     "doctype": "html", "canonical": null, "meta": []},
        "viewport": {"width": 1000, "height": 800}, "color_scheme": "light", "state": "initial",
        "scope": "light-dom-cssom-before-after", "nodes": all.nodes, "styles": all.styles,
        "stylesheets": [], "fonts": [], "resources": [],
        "screenshot": {"path": "reconstruction/screens/0-0.png", "sha256": "0".repeat(64)},
        "complete": true, "issues": [],
    });
    let capture: Capture = serde_json::from_value(capture).unwrap();
    let rest = Rest {
        parents: capture.nodes.iter().map(|n| n.parent).collect(),
        styles: capture.styles.len(),
    };
    let mut recorded = Recorded::none(at_rest);
    let nodes = shown
        .into_iter()
        .map(|v| serde_json::from_value(v).unwrap());
    let states = written
        .into_iter()
        .map(|v| serde_json::from_value(v).unwrap());
    let added = (nodes.collect(), capture.styles.clone(), states.collect());
    recorded.append(&rest, added, 1000);
    recorded.aloft_and_away = away;
    Doc::with_states(&capture, Arc::new(recorded)).unwrap()
}
