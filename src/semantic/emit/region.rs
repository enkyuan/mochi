//! How much of the page a component writes.
//!
//! Most components stand for one element: the list of tabs with their panels, a button. What a
//! control shows or changes can stand beside it, and is written by the component that holds its
//! state: the component then stands for the element around both, or for a few neighbours in it.
use super::effects::Effects;
use super::popup::Popup;
use crate::semantic::ir::{Doc, NodeId, is_blank};
use std::collections::BTreeMap;
use std::ops::Range;

/// The part of the page a component stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Region {
    /// An element with all it holds.
    Element(NodeId),
    /// Neighbours among the children of an element, by their places.
    Span(NodeId, Range<usize>),
}

/// Something a component writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Point {
    Node(NodeId),
    /// A place between the children of an element: before one of them, or after them all.
    Gap(NodeId, Option<NodeId>),
}

impl Point {
    /// The node it is, or is in.
    pub fn node(self) -> NodeId {
        match self {
            Point::Node(node) | Point::Gap(node, _) => node,
        }
    }

    fn describe(self, doc: &Doc) -> String {
        let n = doc.node(self.node());
        match self {
            Point::Gap(..) => format!("what stands in the <{}> at node {}", n.tag, n.id),
            Point::Node(_) if n.text.is_some() => format!("the text at node {}", n.id),
            Point::Node(_) => format!("the <{}> at node {}", n.tag, n.id),
        }
    }
}

impl Region {
    /// Its outermost nodes.
    pub fn nodes(&self, doc: &Doc) -> Vec<NodeId> {
        match self {
            Region::Element(node) => vec![*node],
            Region::Span(parent, places) => doc.node(*parent).children[places.clone()].to_vec(),
        }
    }

    /// The element whose place the call of the component takes.
    pub fn call(&self, doc: &Doc) -> Option<NodeId> {
        let mut nodes = self.nodes(doc).into_iter();
        nodes.find(|n| doc.node(*n).is_element())
    }

    pub fn holds(&self, doc: &Doc, node: NodeId) -> bool {
        match self {
            Region::Element(top) => node == *top || doc.is_ancestor(*top, node),
            Region::Span(parent, places) => {
                child_at(doc, *parent, node).is_some_and(|at| places.contains(&at))
            }
        }
    }

    /// Does the component write this, whatever other components in it do?
    pub fn writes(&self, doc: &Doc, point: Point) -> bool {
        match (self, point) {
            (Region::Span(parent, places), Point::Gap(p, before)) if p == *parent => {
                (places.start..=places.end).contains(&gap_at(doc, p, before))
            }
            _ => self.holds(doc, point.node()),
        }
    }

    fn within(&self, doc: &Doc, other: &Region) -> bool {
        self.nodes(doc).iter().all(|n| other.holds(doc, *n))
    }

    fn touches(&self, doc: &Doc, other: &Region) -> bool {
        self.nodes(doc).iter().any(|n| other.holds(doc, *n))
    }

    fn elements(&self, doc: &Doc) -> Vec<NodeId> {
        let tops = self.nodes(doc).into_iter();
        let all = tops.flat_map(|n| std::iter::once(n).chain(doc.descendants(n)));
        all.filter(|n| doc.node(*n).is_element()).collect()
    }
}

/// Which child of `parent` is or holds `node`.
fn child_at(doc: &Doc, parent: NodeId, node: NodeId) -> Option<usize> {
    let mut around = std::iter::once(node).chain(doc.ancestors(node));
    let child = around.find(|n| doc.node(*n).parent == Some(parent))?;
    doc.node(parent).children.iter().position(|c| *c == child)
}

/// After how many children of `parent` a gap is.
fn gap_at(doc: &Doc, parent: NodeId, before: Option<NodeId>) -> usize {
    let children = &doc.node(parent).children;
    let at = before.and_then(|b| children.iter().position(|c| *c == b));
    at.unwrap_or(children.len())
}

/// The regions that hold all these points, the best first: an element by itself reads better
/// than some of its children.
fn around(doc: &Doc, points: &[Point]) -> Vec<Region> {
    let nodes: Vec<NodeId> = points.iter().map(|p| p.node()).collect();
    let Some(top) = doc.lowest_common_ancestor(&nodes) else {
        return Vec::new();
    };
    if points.contains(&Point::Node(top)) {
        return vec![Region::Element(top)];
    }
    let places = points.iter().filter_map(|p| match p {
        Point::Gap(parent, before) if *parent == top => {
            let at = gap_at(doc, top, *before);
            Some(at..at)
        }
        _ => child_at(doc, top, p.node()).map(|at| at..at + 1),
    });
    let Some(places) = places.reduce(|a, b| a.start.min(b.start)..a.end.max(b.end)) else {
        return Vec::new();
    };
    let children = doc.node(top).children.iter().enumerate();
    let mut rest = children.filter(|(at, _)| !places.contains(at));
    let whole = rest.all(|(_, n)| doc.node(*n).text.as_deref().is_some_and(is_blank));
    let span = Region::Span(top, places);
    match whole && !is_page(doc, top) {
        true => vec![Region::Element(top), span],
        false => vec![span],
    }
}

/// The document itself is no part of a component.
pub(super) fn is_page(doc: &Doc, node: NodeId) -> bool {
    matches!(doc.node(node).tag.as_str(), "html" | "body" | "head")
}

/// What a match becomes.
#[derive(Debug, Clone)]
pub(super) struct Plan {
    pub region: Region,
    /// What its controls open.
    pub popups: Vec<Popup>,
    /// What stands beside them while the pointer is on them.
    pub tips: Vec<Popup>,
    /// What its controls change besides.
    pub effects: Effects,
    /// The element of a control with several members that says which one is on, because something
    /// outside them looks different with each.
    pub sign: Option<NodeId>,
    pub gaps: Vec<String>,
    /// The nodes that belong to the control and what it changes: no other component writes them.
    pub written: Vec<NodeId>,
    /// The other control that ends what this one started: a "Cancel" beside a form.
    pub closer: Option<NodeId>,
    /// The component needs something that only the page has.
    pub needs_page: bool,
    /// What a component inside it needs from the page it hands on.
    pub hands_on: bool,
}

/// More elements than this around a control are not made a part of its component for something
/// it does there.
const MAX_AROUND: usize = 150;

/// Give every component as much of the page as it needs for what its controls show and change.
/// No two write the same element: what would take one that another component writes is left out,
/// a popup is then put at the end of the page.
pub(super) fn settle(doc: &Doc, plans: &mut BTreeMap<usize, Plan>) {
    let ids: Vec<usize> = plans.keys().copied().collect();
    for id in &ids {
        let popups = plans[id].popups.len();
        for at in 0..popups + plans[id].tips.len() {
            let all = |plan: &Plan| plan.popups.iter().chain(&plan.tips).nth(at)?.place;
            let Some(place) = all(&plans[id]) else {
                continue;
            };
            let region = widened(doc, plans, *id, place);
            let plan = plans.get_mut(id).expect("a plan for every match");
            match region {
                Some(region) => plan.region = region,
                None if at < popups => plan.popups[at].place = None,
                None => plan.tips[at - popups].place = None,
            }
        }
    }
    for id in &ids {
        for (shown, at) in plans[id].effects.places_inside() {
            // What stands in what it shows and is a component by itself writes its own.
            let inside = |p: &Plan| {
                p.region
                    .nodes(doc)
                    .iter()
                    .all(|n| doc.is_ancestor(shown, *n))
            };
            let mut others = plans.iter().filter(|(other, _)| *other != id);
            if others.any(|(_, p)| inside(p) && p.region.writes(doc, at)) {
                let what = at.describe(doc);
                let plan = plans.get_mut(id).expect("a plan for every match");
                plan.effects.leave_inside(at);
                plan.gaps.push(format!(
                    "operating it also changes {what}, which another component writes: not written"
                ));
            }
        }
    }
    for id in &ids {
        for at in plans[id].effects.places() {
            // What a popup is written with stands where that is.
            let mut roots = plans[id].popups.iter().flat_map(|p| &p.roots);
            if roots.any(|r| *r == at.node() || doc.is_ancestor(*r, at.node())) {
                continue;
            }
            let region = match plans[id].effects.is_unseen(at) {
                // Not worth a larger component.
                true => Some(plans[id].region.clone()).filter(|r| r.writes(doc, at)),
                false => widened(doc, plans, *id, at),
            };
            let plan = plans.get_mut(id).expect("a plan for every match");
            match region {
                Some(region) => {
                    plan.region = region;
                    plan.written.push(at.node());
                }
                None => {
                    let unseen = plan.effects.is_unseen(at);
                    let what = at.describe(doc);
                    plan.effects.leave_out(at);
                    plan.gaps.push(match unseen {
                        true => format!("operating it also takes {what} from or gives it to a screen reader (`aria-hidden` or `inert`), and that stands outside the component: not written"),
                        false => format!("operating it also changes {what}, which stands too far from it or in another component: not written"),
                    });
                }
            }
        }
    }
    for id in &ids {
        let Some(closer) = plans[id].closer else {
            continue;
        };
        let region = with_closer(doc, plans, *id, closer);
        let plan = plans.get_mut(id).expect("a plan for every match");
        match region {
            Some(region) => {
                plan.region = region;
                plan.written.push(closer);
            }
            None => {
                plan.closer = None;
                plan.gaps.push("another control ends it on the original, and that stands too far from it or in another component: here a second click does".into());
            }
        }
    }
}

/// The region of a component that writes the control that ends what it does, too.
fn with_closer(
    doc: &Doc,
    plans: &BTreeMap<usize, Plan>,
    id: usize,
    closer: NodeId,
) -> Option<Region> {
    if closer < doc.at_rest {
        return widened(doc, plans, id, Point::Node(closer));
    }
    let mut others = plans.iter().filter(|(other, _)| **other != id);
    let own = &plans[&id];
    let free = !others.any(|(_, p)| p.region.holds(doc, closer));
    (free && own.effects.brings(doc, closer)).then(|| own.region.clone())
}

/// The region of a component that writes one more thing, if there is room for it beside the
/// other components.
fn widened(doc: &Doc, plans: &BTreeMap<usize, Plan>, id: usize, point: Point) -> Option<Region> {
    let own = &plans[&id];
    let others = || {
        plans
            .iter()
            .filter(|(other, _)| **other != id)
            .map(|(_, p)| p)
    };
    // Is it in a component that stands inside this one?
    let taken = |region: &Region| {
        let mut inside = others().filter(|p| p.region != *region && p.region.within(doc, region));
        inside.any(|p| p.region.writes(doc, point))
    };
    if own.region.writes(doc, point) {
        return (!taken(&own.region)).then(|| own.region.clone());
    }
    let fits = |region: &Region| {
        others().all(|p| {
            let holds = |r: &Region, nodes: &[NodeId]| nodes.iter().any(|n| r.holds(doc, *n));
            match (region.within(doc, &p.region), p.region.within(doc, region)) {
                (true, true) => false,
                (true, false) => !holds(region, &p.written),
                (false, true) => !holds(&p.region, &own.written) && (own.hands_on || !p.needs_page),
                (false, false) => !region.touches(doc, &p.region) && !p.region.touches(doc, region),
            }
        })
    };
    let small = |region: &Region| {
        let called =
            |n: NodeId| others().any(|p| p.region.within(doc, region) && p.region.holds(doc, n));
        let all = region.elements(doc).into_iter();
        // What the control shows is its own, however much that is.
        let shown = |n: NodeId| match point {
            Point::Node(top) => {
                let mut popups = own.popups.iter();
                popups.any(|p| p.surface == top) && (n == top || doc.is_ancestor(top, n))
            }
            Point::Gap(..) => false,
        };
        let more = all.filter(|n| !own.region.holds(doc, *n) && !called(*n) && !shown(*n));
        more.take(MAX_AROUND + 1).count() <= MAX_AROUND
    };
    let mut points = vec![point];
    match &own.region {
        Region::Element(node) => points.push(Point::Node(*node)),
        Region::Span(parent, places) => {
            let children = &doc.node(*parent).children;
            points.push(Point::Gap(*parent, children.get(places.start).copied()));
            points.push(Point::Gap(*parent, children.get(places.end).copied()));
        }
    }
    let mut regions = around(doc, &points).into_iter();
    regions.find(|r| small(r) && fits(r) && !taken(r))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<body><header><a href="/">Home</a><button id="b">Menu</button><div id="p"></div></header><main><div id="row"><button id="one">One</button><button id="two">Two</button><p id="said">x</p></div></main></body>"#;

    fn plan(region: Region) -> Plan {
        Plan {
            written: match &region {
                Region::Element(node) => vec![*node],
                Region::Span(..) => Vec::new(),
            },
            region,
            popups: Vec::new(),
            tips: Vec::new(),
            effects: Effects::default(),
            sign: None,
            closer: None,
            gaps: Vec::new(),
            needs_page: false,
            hands_on: true,
        }
    }

    #[test]
    fn a_component_grows_by_what_it_needs() {
        let doc = Doc::from_html(PAGE);
        let id = |name: &str| doc.by_id[name];
        let mut plans = BTreeMap::from([
            (0, plan(Region::Element(id("one")))),
            (1, plan(Region::Element(id("two")))),
        ]);
        let row = id("row");
        // Beside its button: the two and nothing else.
        let beside = widened(&doc, &plans, 1, Point::Node(id("said")));
        assert_eq!(beside, Some(Region::Span(row, 1..3)));
        // Around the other button, which is a component of its own.
        let around = widened(&doc, &plans, 0, Point::Node(id("said")));
        assert_eq!(around, Some(Region::Element(row)));
        // At the end of the row, which is no element.
        let end = Point::Gap(row, None);
        assert_eq!(widened(&doc, &plans, 1, end), Some(Region::Span(row, 1..3)));
        // The other component writes itself.
        assert_eq!(widened(&doc, &plans, 0, Point::Node(id("two"))), None);
        // Two components do not share an element.
        plans.get_mut(&1).unwrap().region = Region::Span(row, 1..3);
        assert_eq!(widened(&doc, &plans, 0, Point::Node(id("said"))), None);
        // The whole header is little enough for a menu, and the page is no element of anything.
        plans.insert(2, plan(Region::Element(id("b"))));
        let panel = widened(&doc, &plans, 2, Point::Gap(id("p"), None));
        assert_eq!(panel.map(|r| r.nodes(&doc).len()), Some(2));
        let main = widened(
            &doc,
            &plans,
            2,
            Point::Gap(doc.node(row).parent.unwrap(), None),
        );
        assert!(matches!(main, Some(Region::Span(..))));
    }
}
