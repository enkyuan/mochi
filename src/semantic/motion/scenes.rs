//! Where motions are measured from: elements that stand still in the page while it is scrolled, so
//! that the same share of a window says where something happens at every size.
use super::NEAR;
use super::course::Change;
use crate::evidence::{Capture, Content, motion::Motion};
use crate::semantic::ir::{Doc, NodeId};
use std::collections::BTreeMap;

/// Where an element stands in a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub top: f64,
    /// The height of the window; without one, places are pixels.
    pub window: f64,
}

impl Place {
    pub fn page() -> Place {
        Place {
            top: 0.0,
            window: 1.0,
        }
    }
    /// How far it has come when the page is scrolled to `y`.
    pub fn at(&self, y: f64) -> f64 {
        (y - self.top) / self.window
    }
}

/// The elements of a page at one size that can be measured from.
pub struct Seen {
    pub places: BTreeMap<NodeId, Place>,
}

/// So close to its top, a page changes because it is scrolled at all.
const AT_TOP: f64 = 60.0;

impl Seen {
    /// `to`: which node of the project's page each node of this size is.
    pub fn of(motion: &Motion, capture: &Capture, to: &[Option<usize>], doc: &Doc) -> Seen {
        let window = f64::from(capture.viewport.height);
        let boxes: BTreeMap<usize, _> = motion.boxes.iter().map(|b| (b.node, b)).collect();
        // What is scaled at rest does not stand where its box is.
        let scaled = |node: usize| {
            motion.tracks.iter().any(|t| {
                t.node == node
                    && matches!(t.property.as_str(), "transform" | "scale" | "rotate")
                    && t.down.first().is_some_and(|(_, v)| v != "none")
            })
        };
        let mut stands: BTreeMap<usize, bool> = BTreeMap::new();
        for node in boxes.keys() {
            // Parents come first in a page.
            let parent = capture.nodes[*node].parent;
            let above = parent.is_none_or(|p| stands.get(&p).copied().unwrap_or(true));
            let html = matches!(&capture.nodes[*node].content,
                Content::Element { namespace, .. } if namespace.ends_with("xhtml"));
            let held = matches!(boxes[node].position.as_str(), "fixed" | "sticky");
            stands.insert(*node, above && html && !held && !scaled(*node));
        }
        let places = stands
            .iter()
            .filter(|(_, stands)| **stands)
            .filter_map(|(node, _)| {
                let own = to[*node].filter(|n| *n < doc.at_rest)?;
                Some((
                    own,
                    Place {
                        top: boxes[node].top,
                        window,
                    },
                ))
            });
        Seen {
            places: places.collect(),
        }
    }
}

/// Those around a node that every size has, from the inside out. Nobody measures from `<html>`.
fn candidates(doc: &Doc, from: NodeId, seen: &[(u32, Seen)], widths: &[u32]) -> Vec<NodeId> {
    let sizes = || seen.iter().filter(|(w, _)| widths.contains(w));
    std::iter::once(from)
        .chain(doc.ancestors(from))
        .filter(|n| !matches!(doc.node(*n).tag.as_str(), "html" | "body"))
        .filter(|n| sizes().all(|(_, seen)| seen.places.contains_key(n)))
        .collect()
}

/// The nearest element around one that stands still.
pub fn around(doc: &Doc, node: NodeId, seen: &[(u32, Seen)], widths: &[u32]) -> Option<NodeId> {
    candidates(doc, node, seen, widths)
        .into_iter()
        .find(|n| *n != node)
}

/// What the elements are measured from that all move at the same places; `None`: the page.
pub fn scene_of(
    doc: &Doc,
    members: &[NodeId],
    seen: &[(u32, Seen)],
    change: &BTreeMap<u32, Change>,
) -> Option<NodeId> {
    let widths: Vec<u32> = change.keys().copied().collect();
    let places = |c: &Change| -> Vec<f64> { c.places.iter().map(|p| f64::from(*p)).collect() };
    let all: Vec<Vec<f64>> = change.values().map(places).collect();
    if all.iter().all(|p| p[0] <= AT_TOP) {
        return None;
    }
    let around = doc.lowest_common_ancestor(members)?;
    let candidates = candidates(doc, around, seen, &widths);
    // How far apart the sizes are, measured from an element: the first place, and the last.
    let spread = |node: NodeId| -> f64 {
        let at = |which: fn(&[f64]) -> f64| -> f64 {
            let at = widths.iter().zip(&all).filter_map(|(w, places)| {
                let (_, seen) = seen.iter().find(|(width, _)| width == w)?;
                Some(seen.places[&node].at(which(places)))
            });
            let at: Vec<f64> = at.collect();
            at.iter().copied().fold(f64::MIN, f64::max)
                - at.iter().copied().fold(f64::MAX, f64::min)
        };
        at(|p| p[0]).max(at(|p| p[p.len() - 1]))
    };
    let least = |a: &NodeId, b: &NodeId| spread(*a).total_cmp(&spread(*b));
    let fits = candidates.iter().copied().find(|n| spread(*n) <= NEAR);
    fits.or_else(|| candidates.iter().copied().min_by(least))
}
