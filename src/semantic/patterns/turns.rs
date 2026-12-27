//! Buttons that take turns although nothing in the page says that they belong together: one of
//! them is on, and what another one did was undone by operating that one again.
//!
//! They are tabs when each shows an element of its own, else toggles of which one is pressed: a
//! filter, two ways to pay. When the one that is on can be turned off as well they are the
//! questions of an accordion, which the rules know; [`shown_at_rest`] tells them which answer is
//! out already.
use super::recorded::{apart, does, is_in_sight, is_shut, seen, shows_something, values};
use super::{Match, Part, Primitive, StateModel, TURNS, bind};
use crate::evidence::operated::{Action, Ends, State};
use crate::semantic::ir::{Doc, NodeId, is_blank};
use std::collections::{BTreeMap, BTreeSet};

struct Turns {
    /// All of the buttons, as they stand in the page.
    members: Vec<NodeId>,
    /// The one that is on at rest.
    on: NodeId,
    /// The lowest element around them.
    list: NodeId,
}

/// The states that operating `on` ended, each with the control it is of.
fn ended_by(doc: &Doc, on: NodeId) -> impl Iterator<Item = &State> {
    doc.states().iter().filter(move |s| {
        let click = s.action == Action::Click && !s.closes && shows_something(s);
        click && s.ends == Ends::By(on)
    })
}

/// The tags from below `around` down to a node.
fn way(doc: &Doc, around: NodeId, node: NodeId) -> Vec<&str> {
    let up = std::iter::once(node).chain(doc.ancestors(node));
    let mut tags: Vec<&str> = up
        .take_while(|n| *n != around)
        .map(|n| doc.node(n).tag.as_str())
        .collect();
    tags.reverse();
    tags
}

/// A button that says nothing about a state: the rules know better about the others.
fn is_plain(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    let states = [
        "aria-expanded",
        "aria-pressed",
        "aria-selected",
        "aria-checked",
        "aria-haspopup",
    ];
    n.role() == Some("button") && !states.iter().any(|a| n.has_attr(a))
}

fn groups(doc: &Doc) -> Vec<Turns> {
    let on = doc.states().iter().filter_map(|s| match s.ends {
        Ends::By(on) => Some(on),
        _ => None,
    });
    let on: BTreeSet<NodeId> = on.collect();
    let group = |on: NodeId| {
        let others = ended_by(doc, on).map(|s| s.control);
        let members: BTreeSet<NodeId> = others.chain([on]).collect();
        let members: Vec<NodeId> = members.into_iter().collect();
        let list = doc.lowest_common_ancestor(&members)?;
        // The button that closes what another one opened is not one of them.
        let there = members
            .iter()
            .all(|m| doc.added_by(*m) == doc.added_by(on) && is_plain(doc, *m));
        let like = |m: &NodeId| way(doc, list, *m) == way(doc, list, on);
        let group = members.len() > 1 && there && members.iter().all(like);
        let always = does(doc, on).is_none() && !is_shut(doc, on);
        (group && always && !members.contains(&list)).then_some(Turns { members, on, list })
    };
    on.into_iter().filter_map(group).collect()
}

/// The element of the page that operating `control`, or one that takes turns with it, takes out
/// of sight, and that stands to it as the panels of `others` stand to their triggers.
pub(super) fn shown_at_rest(
    doc: &Doc,
    control: NodeId,
    others: &[(NodeId, NodeId)],
) -> Option<NodeId> {
    let ways = |trigger: NodeId, panel: NodeId| {
        let around = doc.lowest_common_ancestor(&[trigger, panel])?;
        Some((way(doc, around, trigger), way(doc, around, panel)))
    };
    let like: Vec<_> = others.iter().filter_map(|(t, p)| ways(*t, *p)).collect();
    let own = does(doc, control).into_iter();
    let states = own.chain(ended_by(doc, control));
    let mut found: BTreeSet<NodeId> = BTreeSet::new();
    for state in states {
        let changed = state.changed.iter().map(|c| c.node);
        for node in changed.chain(state.removed.iter().copied()) {
            let panel = apart(doc, node, &[control]);
            found.extend(panel.filter(|p| {
                let told = ways(control, *p).is_some_and(|w| like.contains(&w));
                told && is_in_sight(doc, *p) && !others.iter().any(|(_, other)| other == p)
            }));
        }
    }
    let mut found = found.into_iter();
    found.next().filter(|_| found.next().is_none())
}

/// What each button shows, when that is an element of its own that the page has all the time.
fn panels(doc: &Doc, turns: &Turns) -> Option<Vec<NodeId>> {
    let mut away: Option<BTreeSet<NodeId>> = None;
    let mut own: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    for state in ended_by(doc, turns.on) {
        if !(state.added.is_empty() && state.removed.is_empty() && state.texts.is_empty()) {
            return None;
        }
        let changed = state.changed.iter().map(|c| c.node);
        let changed = changed.filter_map(|n| apart(doc, n, &turns.members));
        let inside = |n: &NodeId| turns.members.iter().any(|m| doc.is_ancestor(*m, *n));
        let changed: BTreeSet<NodeId> = changed.filter(|n| !inside(n)).collect();
        let (seen, unseen): (BTreeSet<NodeId>, BTreeSet<NodeId>) =
            changed.into_iter().partition(|n| is_in_sight(doc, *n));
        let mut unseen = unseen.into_iter();
        let (Some(panel), None) = (unseen.next(), unseen.next()) else {
            return None;
        };
        own.insert(state.control, panel);
        away = Some(match away {
            Some(away) => &away & &seen,
            None => seen,
        });
    }
    let of = |panel: NodeId| (doc.node(panel).parent, &doc.node(panel).tag);
    let like = own.values().next().map(|p| of(*p))?;
    let mut away = away.into_iter().flatten().filter(|p| of(*p) == like);
    let (Some(shown), None) = (away.next(), away.next()) else {
        return None;
    };
    own.insert(turns.on, shown);
    let all: Vec<NodeId> = own.into_values().collect();
    let distinct: BTreeSet<NodeId> = all.iter().copied().collect();
    let good = all.iter().all(|p| of(*p) == like) && distinct.len() == turns.members.len();
    good.then_some(all)
}

/// Does an element hold the buttons and nothing else that says something?
fn holds_them_alone(doc: &Doc, turns: &Turns) -> bool {
    let of_them = |n: NodeId| turns.members.iter().any(|m| doc.is_ancestor(*m, n));
    let mut others = doc
        .descendants(turns.list)
        .into_iter()
        .filter(|n| !of_them(*n));
    !others.any(|n| {
        let n = doc.node(n);
        let said = n.text.as_deref().is_some_and(|t| !is_blank(t));
        said || n.role() == Some("link")
    })
}

/// Every group of such buttons. `claimed`: what is known already.
pub(super) fn bind(doc: &Doc, claimed: &mut BTreeSet<NodeId>) -> Vec<Match> {
    let mut out: Vec<Match> = Vec::new();
    for turns in groups(doc) {
        let mut all = turns.members.iter().chain([&turns.list]);
        if all.any(|n| claimed.contains(n)) {
            continue;
        }
        let list = turns.list;
        let beside = |all: &Vec<NodeId>| !all.iter().any(|p| doc.is_ancestor(list, *p));
        let tabs = panels(doc, &turns).filter(beside);
        let tabs = tabs.filter(|_| holds_them_alone(doc, &turns));
        let (keys, source) = values(doc, &turns.members);
        let parts = |name: &str, nodes: &[NodeId]| {
            let of = |(node, key): (&NodeId, &String)| Part {
                key: Some(key.clone()),
                key_source: Some(source.to_owned()),
                ..bind::part(name, *node)
            };
            nodes.iter().zip(&keys).map(of).collect::<Vec<Part>>()
        };
        let primitive = match tabs {
            Some(_) => Primitive::Tabs,
            None => Primitive::ToggleGroup,
        };
        let mut m = seen(TURNS, primitive, list, doc.node(list).name.clone());
        if let Some(panels) = &tabs {
            let around: Vec<NodeId> = panels.iter().copied().chain([list]).collect();
            m.root = doc.lowest_common_ancestor(&around).unwrap_or(list);
            m.parts.push(bind::part("Root", m.root));
            m.parts.push(bind::part("List", list));
            m.parts.extend(parts("Tab", &turns.members));
            m.parts.extend(parts("Panel", panels));
        } else {
            m.parts.push(bind::part("", list));
            m.parts.extend(parts("Toggle", &turns.members));
        }
        let on = turns.members.iter().position(|m| *m == turns.on);
        let on = on.map(|at| keys[at].clone());
        m.props
            .extend(on.clone().map(|on| ("defaultValue".into(), on)));
        m.state = StateModel::Uncontrolled {
            default: on,
            observed_from: "the button that undid what the others did".into(),
        };
        claimed.extend(m.parts.iter().map(|p| p.node));
        out.push(m);
    }
    out
}
