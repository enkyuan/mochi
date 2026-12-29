//! Where motions are measured from: elements that stand still in the page while it is scrolled, so
//! that the same share of a window says where something happens at every size.
use super::NEAR;
use super::course::{Change, Course};
use super::value::Value;
use crate::evidence::{Capture, Content, motion::Motion};
use crate::semantic::ir::{Doc, NodeId};
use std::collections::{BTreeMap, BTreeSet};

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
    /// All of a page that can be scrolled so far.
    pub fn whole(end: Option<f64>) -> Place {
        Place {
            window: end.unwrap_or(1.0),
            ..Place::page()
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
    /// How far the page was scrolled, if that is its end.
    pub end: Option<f64>,
    /// The nodes of the project's page that this size has.
    pub has: BTreeSet<NodeId>,
}

/// So close to its top, a page changes because it is scrolled at all.
const AT_TOP: f64 = 60.0;

/// How much further down a box is than its element stands, for one that is moved or scaled at
/// rest: scripts and `scroll.ts` measure from where it stands. `None` where that is not known.
fn offset(style: impl Fn(&str) -> Option<String>, height: f64) -> Option<f64> {
    let has = |name: &str| style(name).filter(|v| v != "none");
    if has("rotate").is_some_and(|v| v != "0deg") {
        return None;
    }
    let mut scale = 1.0;
    let mut moved = 0.0;
    if let Some(matrix) = has("transform") {
        match Value::parse(&matrix) {
            Value { form, numbers } if form.starts_with("matrix(") => match numbers[..] {
                [_, 0.0, 0.0, d, _, y] if d > 0.0 => (scale, moved) = (d, y),
                _ => return None,
            },
            _ => return None,
        }
    }
    if let Some(own) = has("scale") {
        let numbers = Value::parse(&own).numbers;
        scale *= numbers.get(1).or(numbers.first()).filter(|n| **n > 0.0)?;
    }
    if let Some(own) = has("translate") {
        let y = own.split_whitespace().nth(1).unwrap_or("0px");
        moved += match (y.strip_suffix("px"), y.strip_suffix('%')) {
            (Some(n), _) => n.parse::<f64>().ok()?,
            (_, Some(n)) => n.parse::<f64>().ok()? / 100.0 * height / scale,
            _ => return None,
        };
    }
    if (scale - 1.0).abs() > 1e-4 {
        let origin = style("transform-origin").and_then(|v| {
            let y = v.split_whitespace().nth(1)?.strip_suffix("px")?;
            y.parse::<f64>().ok()
        });
        moved += origin.unwrap_or(height / scale / 2.0) * (1.0 - scale);
    }
    Some(moved)
}

impl Seen {
    /// `to`: which node of the project's page each node of this size is.
    pub fn of(motion: &Motion, capture: &Capture, to: &[Option<usize>], doc: &Doc) -> Seen {
        let window = f64::from(capture.viewport.height);
        let boxes: BTreeMap<usize, _> = motion.boxes.iter().map(|b| (b.node, b)).collect();
        let offset_of = |node: usize| {
            let style = |name: &str| {
                let mut tracks = motion.tracks.iter();
                let track = tracks.find(|t| t.node == node && t.property == name);
                match (track, &capture.nodes[node].content) {
                    (Some(track), _) => track.down.first().map(|(_, v)| v.clone()),
                    (_, Content::Element { style, .. }) => {
                        capture.styles[*style].get(name).cloned()
                    }
                    _ => None,
                }
            };
            offset(style, boxes[&node].height)
        };
        // How much further down the box of each is that can be measured from.
        let mut stands: BTreeMap<usize, Option<f64>> = BTreeMap::new();
        let mut places = BTreeMap::new();
        for (node, at) in &boxes {
            // Parents come first in a page.
            let parent = capture.nodes[*node].parent;
            let above = parent.map_or(Some(0.0), |p| stands.get(&p).copied().unwrap_or(Some(0.0)));
            let html = matches!(&capture.nodes[*node].content,
                Content::Element { namespace, .. } if namespace.ends_with("xhtml"));
            let held = matches!(at.position.as_str(), "fixed" | "sticky");
            let own = above.filter(|_| html && !held).zip(offset_of(*node));
            let own = own.map(|(above, own)| above + own);
            stands.insert(*node, own);
            if let Some((offset, own)) = own.zip(to[*node].filter(|n| *n < doc.at_rest)) {
                let top = at.top - offset;
                places.insert(own, Place { top, window });
            }
        }
        Seen {
            places,
            end: motion.whole.then_some(motion.bottom).filter(|b| *b > 0.0),
            has: to.iter().flatten().copied().collect(),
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

/// What places are counted from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scene {
    /// The top of the page, in pixels.
    Page,
    /// All of the page, as a share of how far it can be scrolled.
    WholePage,
    Element(NodeId),
}

/// What each of the elements is measured from that all move at the same places.
pub fn scenes_of(
    doc: &Doc,
    members: &[NodeId],
    seen: &[(u32, Seen)],
    change: &BTreeMap<u32, Change>,
) -> Vec<Scene> {
    let all = |scene: Scene| vec![scene; members.len()];
    let seen: Vec<(&Seen, &Change, Vec<f64>)> = (change.iter())
        .filter_map(|(w, change)| {
            let (_, seen) = seen.iter().find(|(width, _)| width == w)?;
            let places = change.places.iter().map(|p| f64::from(*p)).collect();
            Some((seen, change, places))
        })
        .collect();
    if seen.iter().all(|(.., places)| places[0] <= AT_TOP) {
        let whole = seen.iter().all(|(seen, change, places)| {
            let end = seen
                .end
                .is_some_and(|end| places[places.len() - 1] >= end - 1.0);
            end && matches!(change.course, Course::Follows(_))
        });
        // What ends alike at every size is about how much of the page is left. The rest moves with
        // the pixels.
        let ends: Vec<Value> = seen
            .iter()
            .map(|(_, change, _)| change.last().clone())
            .collect();
        let whole = whole
            && ends.iter().all(|end| end.is_near(&ends[0]))
            && (ends.len() > 1 || !ends[0].form.contains("px"));
        return all(if whole { Scene::WholePage } else { Scene::Page });
    }
    // Those around some elements that every size has, from the inside out. Nobody measures from
    // `<html>`.
    let candidates = |of: &[NodeId]| -> Vec<NodeId> {
        let Some(from) = doc.lowest_common_ancestor(of) else {
            return Vec::new();
        };
        (std::iter::once(from).chain(doc.ancestors(from)))
            .filter(|n| !matches!(doc.node(*n).tag.as_str(), "html" | "body"))
            .filter(|n| seen.iter().all(|(seen, ..)| seen.places.contains_key(n)))
            .collect()
    };
    // Where something begins and ends at every size, measured from an element.
    let at = |node: NodeId, last: bool| -> Vec<f64> {
        let at = |(seen, _, places): &(&Seen, &Change, Vec<f64>)| {
            seen.places[&node].at(places[if last { places.len() - 1 } else { 0 }])
        };
        seen.iter().map(at).collect()
    };
    // How far apart the sizes are.
    let spread = |node: NodeId| -> f64 {
        let spread = |at: Vec<f64>| {
            let most = at.iter().copied().fold(f64::MIN, f64::max);
            most - at.iter().copied().fold(f64::MAX, f64::min)
        };
        spread(at(node, false)).max(spread(at(node, true)))
    };
    // Something far below its scene would come too late in a higher window: it begins when the
    // scene itself comes into sight.
    let begins = |node: NodeId| at(node, false).iter().all(|at| (-1.1..=0.1).contains(at));
    let fits = |n: &NodeId| spread(*n) <= NEAR;
    let around = candidates(members);
    if let Some(one) = around.iter().copied().find(|n| fits(n) && begins(*n)) {
        return all(Scene::Element(one));
    }
    let own = |member: &NodeId| {
        let around = candidates(&[*member]);
        let mut near = around.iter().copied().filter(|n| begins(*n));
        near.find(fits)
    };
    if let Some(own) = members.iter().map(own).collect::<Option<Vec<_>>>() {
        return own.into_iter().map(Scene::Element).collect();
    }
    let least = |a: &NodeId, b: &NodeId| spread(*a).total_cmp(&spread(*b));
    let best = (around.iter().copied().find(fits)).or_else(|| around.into_iter().min_by(least));
    all(best.map_or(Scene::Page, Scene::Element))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_moved_at_rest_stands_where_it_would_be() {
        let of = |style: &[(&str, &str)], height: f64| {
            let get = |name: &str| {
                let found = style.iter().find(|(n, _)| *n == name);
                found.map(|(_, v)| (*v).to_owned())
            };
            offset(get, height)
        };
        assert_eq!(of(&[("transform", "none")], 100.0), Some(0.0));
        let moved = [
            ("transform", "matrix(1, 0, 0, 1, 0, 40)"),
            ("translate", "0px 50%"),
        ];
        assert_eq!(of(&moved, 100.0), Some(90.0));
        // Half as high around its middle: the box begins a quarter further down.
        let small = [("scale", "0.5"), ("transform-origin", "10px 100px")];
        assert_eq!(of(&small, 100.0), Some(50.0));
        assert_eq!(of(&small[..1], 100.0), Some(50.0));
        assert_eq!(of(&[("rotate", "20deg")], 100.0), None);
        assert_eq!(of(&[("transform", "matrix(0, 1, -1, 0, 0, 0)")], 1.0), None);
    }
}
