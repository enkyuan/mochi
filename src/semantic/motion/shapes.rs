//! Drawings whose geometry a script works out for the size of the window: the markup has the
//! shapes of one size, `src/data/<page>-shapes.json` what they are at the others. `shapes.ts`
//! writes them.
use crate::evidence::{Capture, Content, Node};
use crate::semantic::ir::{Doc, NodeId};
use crate::semantic::tokens::css::parse_declarations;
use std::collections::BTreeMap;

type Attributes = BTreeMap<String, String>;
/// By shape: `path 3` is the third path of a drawing.
pub type Shapes = BTreeMap<String, Attributes>;

/// A drawing whose shapes differ between sizes.
pub struct Shaped {
    pub page: usize,
    pub node: NodeId,
    /// By the width of the window: what the shapes have there.
    pub sizes: BTreeMap<u32, Shapes>,
}

fn element(node: &Node) -> Option<(&str, &[crate::evidence::Attribute])> {
    match &node.content {
        Content::Element {
            tag, attributes, ..
        } => Some((tag, attributes)),
        Content::Text { .. } => None,
    }
}

/// Where a shape is and how large. Its colours and strokes are styles.
fn is_geometry(name: &str) -> bool {
    matches!(
        name,
        "viewBox"
            | "d"
            | "points"
            | "cx"
            | "cy"
            | "r"
            | "rx"
            | "ry"
            | "x"
            | "y"
            | "x1"
            | "y1"
            | "x2"
            | "y2"
            | "width"
            | "height"
            | "transform"
            | "mask"
            | "clip-path"
    )
}

/// What an inline style says of how far a line is drawn.
pub fn is_drawn(property: &str) -> bool {
    property.starts_with("stroke-") || property == "fill-opacity"
}

fn geometry(attributes: &[crate::evidence::Attribute]) -> Attributes {
    let mut out = Attributes::new();
    for a in attributes {
        if is_geometry(&a.name) {
            out.insert(a.name.clone(), a.value.clone());
        } else if a.name == "style" {
            let dashes = parse_declarations(&a.value)
                .into_iter()
                .filter(|d| is_drawn(&d.name));
            out.extend(dashes.map(|d| {
                let value = d.raw.clone().unwrap_or_else(|| d.value_css());
                (d.name.clone(), value.trim().to_owned())
            }));
        }
    }
    out
}

/// The drawing that a node is part of.
fn drawing_of(doc: &Doc, node: NodeId) -> Option<NodeId> {
    let own = (doc.nodes[node].tag == "svg").then_some(node);
    let around = doc.ancestors(node).filter(|n| doc.nodes[*n].tag == "svg");
    around.last().or(own)
}

/// What `shapes.ts` calls a shape: its tag, and the how many-th in its drawing it is.
pub fn name_in(doc: &Doc, drawing: NodeId, at: NodeId) -> String {
    let tag = &doc.nodes[at].tag;
    if at == drawing {
        return tag.clone();
    }
    let same = (drawing + 1..=at)
        .filter(|n| doc.nodes[*n].tag == *tag)
        .filter(|n| doc.ancestors(*n).any(|a| a == drawing));
    format!("{tag} {}", same.count())
}

/// What differs at another size: `to` says which node of the primary each of its nodes is.
pub fn compare(
    doc: &Doc,
    primary: &Capture,
    other: &Capture,
    to: &[Option<NodeId>],
) -> BTreeMap<NodeId, Shapes> {
    let mut out: BTreeMap<NodeId, Shapes> = BTreeMap::new();
    for (node, own) in other.nodes.iter().enumerate() {
        let Some(at) = to[node].filter(|n| *n < doc.at_rest) else {
            continue;
        };
        let (Some((_, has)), Some((_, had))) = (element(own), element(&primary.nodes[at])) else {
            continue;
        };
        let Some(drawing) = drawing_of(doc, at) else {
            continue;
        };
        let (has, had) = (geometry(has), geometry(had));
        // What a shape does not have at this size is empty.
        let gone = had.keys().filter(|name| !has.contains_key(*name));
        let gone = gone.map(|name| (name.clone(), String::new()));
        let mut differs: Attributes = gone.collect();
        differs.extend(has.into_iter().filter(|(n, v)| had.get(n) != Some(v)));
        if differs.is_empty() {
            continue;
        }
        out.entry(drawing)
            .or_default()
            .insert(name_in(doc, drawing, at), differs);
    }
    out
}

/// The pictures for which another size has a `<source>` that the primary does not have.
pub fn pictures(
    primary: &Capture,
    other: &Capture,
    to: &[Option<NodeId>],
) -> Vec<(NodeId, String)> {
    let source = |capture: &Capture, picture: NodeId| {
        let inside = capture.nodes.iter().skip(picture + 1);
        let mut inside = inside.take_while(|n| n.parent.is_some_and(|p| p >= picture));
        inside.find_map(|n| {
            let (tag, attributes) = element(n)?;
            let mut srcset = attributes.iter().filter(|a| a.name == "srcset");
            (tag == "source").then(|| srcset.next().map(|a| a.value.clone()))?
        })
    };
    let all = other.nodes.iter().enumerate();
    all.filter(|(_, n)| element(n).is_some_and(|(tag, _)| tag == "picture"))
        .filter_map(|(node, _)| {
            let here = to[node]?;
            let files = source(other, node)?;
            source(primary, here).is_none().then_some((here, files))
        })
        .collect()
}

/// The file of one page: by drawing, then from which width of the window on. `primary` is the
/// width from which the markup says it.
pub fn json(drawings: &[(String, BTreeMap<u32, &Shapes>)]) -> String {
    let mut out = String::from("{\n");
    for (i, (name, sizes)) in drawings.iter().enumerate() {
        out.push_str(&format!("  {name:?}: {{\n"));
        for (j, (width, shapes)) in sizes.iter().enumerate() {
            out.push_str(&format!("    \"{width}\": {{"));
            for (k, (shape, attributes)) in shapes.iter().enumerate() {
                let attributes = serde_json::to_string(attributes).unwrap_or_default();
                let comma = if k == 0 { "" } else { "," };
                out.push_str(&format!("{comma}\n      {shape:?}: {attributes}"));
            }
            let end = if shapes.is_empty() { "}" } else { "\n    }" };
            let comma = if j + 1 < sizes.len() { "," } else { "" };
            out.push_str(&format!("{end}{comma}\n"));
        }
        let comma = if i + 1 < drawings.len() { "," } else { "" };
        out.push_str(&format!("  }}{comma}\n"));
    }
    out + "}\n"
}
