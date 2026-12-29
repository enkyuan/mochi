//! What becomes of each recognized control: whether a component is written for it, for how much
//! of the page that stands, and what of the things that were seen when it was operated it does.
//!
//! A project is emitted twice, first to learn which controls are components (see `switches`), so
//! nothing here asks how something looks: class names differ between the two.
use super::choice::field_of;
use super::effects::{Effects, Own};
use super::patterns::{Cx, is_seed, parts, root_of};
use super::popup::{self, Popup, popups};
use super::region::{Plan, Region, is_page, settle};
use crate::evidence::operated::{Ends, State};
use crate::semantic::ir::{Doc, NodeId};
use crate::semantic::patterns::{Match, Primitive, Shown, spokesman, told};
use crate::semantic::tokens::styles::switches::gate_value;
use std::collections::{BTreeMap, BTreeSet};

/// Is it an element that the browser draws and operates by itself? A component's element would
/// have no look at all.
fn is_form_control(doc: &Doc, m: &Match) -> bool {
    let tag = match m.primitive {
        Primitive::Switch | Primitive::Checkbox | Primitive::RadioGroup => "input",
        Primitive::Select => "select",
        _ => return false,
    };
    let mut parts = m.parts.iter();
    doc.node(m.root).tag == tag || parts.any(|p| doc.node(p.node).tag == tag)
}

/// Why no component is written for a match that has no plan.
pub(super) fn left_as_it_is(cx: &Cx<'_>, m: &Match) -> String {
    let why = match m.primitive {
        _ if m.opens.is_some() => "what it opens is no component here",
        _ if is_form_control(cx.doc, m) => {
            "a native control works without a component and stays one"
        }
        Primitive::Button if only_ticks(cx.doc, m) => {
            "it ticks the boxes of the browser's own, which is not written"
        }
        Primitive::Button => "a plain button: it needs no component of its own",
        Primitive::NavigationMenu => {
            "popup-links navigation: the structure around the triggers is not preserved by the emitter yet"
        }
        Primitive::Tooltip => "nobody saw it open: the page shows it by its styles, if at all",
        Primitive::Field => "no label stands beside it",
        _ if popup::opens(m) && !popups(cx.doc, m).is_empty() => {
            "nobody operated it, and the page shows what it opens all the time"
        }
        _ if popup::opens(m) => "nobody operated it and nothing in the page says what it opens",
        _ => "its element is not known",
    };
    why.to_owned()
}

/// The boxes and buttons of the browser's own that get ticked, or not, when a control is
/// operated.
fn ticked(doc: &Doc, m: &Match) -> usize {
    let own = |n: NodeId| {
        n == m.root
            || m.parts
                .iter()
                .any(|p| p.node == n || spokesman(doc, p.node) == Some(n))
    };
    let states = m.shown.iter().map(|s| &doc.states()[s.state]);
    let nodes: BTreeSet<NodeId> = states
        .flat_map(|s| s.checked.iter().map(|c| c.node))
        .collect();
    nodes.into_iter().filter(|n| !own(*n)).count()
}

/// Does a button do nothing but tick boxes?
fn only_ticks(doc: &Doc, m: &Match) -> bool {
    let idle = |s: &State| {
        let look = s
            .changed
            .iter()
            .any(|c| matches!(c.attribute.as_str(), "class" | "style"));
        s.added.is_empty()
            && s.removed.is_empty()
            && s.texts.is_empty()
            && s.copied.is_none()
            && !look
            && told(s).next().is_none()
    };
    ticked(doc, m) > 0 && m.shown.iter().all(|s| idle(&doc.states()[s.state]))
}

/// Can a component be written for a match?
fn is_written(doc: &Doc, m: &Match) -> bool {
    let native = is_form_control(doc, m);
    match m.primitive {
        Primitive::Button if m.opens.is_some() => true,
        Primitive::Button | Primitive::Tooltip if m.shown.is_empty() => false,
        Primitive::Button if only_ticks(doc, m) => false,
        Primitive::Dialog if popup::is_native(m) => false,
        Primitive::NavigationMenu if !popup::opens(m) => m.rule == "navigation-menu.hover-state",
        _ if popup::opens(m) => {
            let popups = popups(doc, m);
            !native && !popups.is_empty() && !popups.iter().any(|p| p.is_out_already(doc))
        }
        _ => !native,
    }
}

/// The element a component stands for at least.
fn least(cx: &Cx<'_>, m: &Match) -> Option<NodeId> {
    let first = |names: &[&str]| {
        let mut parts = m.parts.iter();
        parts
            .find(|p| names.contains(&p.part.as_str()))
            .map(|p| p.node)
    };
    match m.primitive {
        Primitive::NavigationMenu if popup::opens(m) => first(&["List"]),
        Primitive::NavigationMenu => first(&["Root"]),
        Primitive::Menubar => first(&[""]),
        Primitive::Field => field_of(cx.doc, m).map(|f| f.root),
        _ if popup::opens(m) || !is_seed(m) => first(&["Trigger", "Input"]),
        _ => root_of(cx, m),
    }
}

/// The nodes of a control and of what stands in the page to be shown by it.
fn own_nodes(cx: &Cx<'_>, m: &Match) -> BTreeSet<NodeId> {
    let linked = cx.linked(m).into_iter();
    let linked = linked.flat_map(|l| l.groups.iter().flatten().copied());
    m.parts.iter().map(|p| p.node).chain(linked).collect()
}

/// What the component of a control shows and hides by itself, each with its member.
fn shown_by(cx: &Cx<'_>, m: &Match, popups: &[Popup]) -> Vec<(Option<String>, NodeId)> {
    let popups = popups.iter().filter(|p| p.at_rest(cx.doc));
    let popups = popups.flat_map(|p| p.roots.iter().map(|r| (p.key.clone(), *r)));
    let linked = cx.linked(m).into_iter().flat_map(|l| &l.groups);
    let keys = m.parts.iter().filter(|p| {
        let member = if m.primitive == Primitive::Tabs {
            "Tab"
        } else {
            "Toggle"
        };
        p.part == member
    });
    let keys: Vec<Option<String>> = keys.map(|p| p.key.clone()).collect();
    let linked = linked.flat_map(|group| keys.iter().cloned().zip(group.iter().copied()));
    let panels = m.panels().into_iter().map(|(key, n)| (key.cloned(), n));
    popups.chain(linked).chain(panels).collect()
}

/// The members of a control of which one is on.
fn members(m: &Match) -> Vec<&str> {
    let name = match m.primitive {
        Primitive::Tabs => "Tab",
        Primitive::ToggleGroup => "Toggle",
        Primitive::RadioGroup => "Radio",
        _ => return Vec::new(),
    };
    let all = parts(m, name).into_iter();
    all.map(|p| p.key.as_deref().unwrap_or("")).collect()
}

/// The element that says which member is on, when something else on the page looks different
/// with each.
fn sign(cx: &Cx<'_>, m: &Match, own: &BTreeSet<NodeId>, gaps: &mut Vec<String>) -> Option<NodeId> {
    let keys = members(m);
    if keys.len() < 2 {
        return None;
    }
    let several = m.props.get("multiple").is_some_and(|v| v == "true");
    if cx.states() && !several && keys.iter().all(|k| gate_value(k)) {
        let holder = match m.primitive {
            Primitive::Tabs => "List",
            _ => "",
        };
        let holder = parts(m, holder).first().map(|p| p.node);
        return holder.filter(|n| cx.asks_which(*n));
    }
    let states = m.shown.iter().map(|s| &cx.doc.states()[s.state]);
    let mut changed = states.flat_map(|s| &s.changed);
    let elsewhere = changed.any(|c| {
        let look = matches!(c.attribute.as_str(), "class" | "style" | "hidden")
            || c.attribute.starts_with("data-");
        look && !own.contains(&c.node)
    });
    if elsewhere {
        gaps.push(
            "what looks different elsewhere on the page with each choice is not written".into(),
        );
    }
    None
}

/// The attribute in which an element says which member of a control is on: one that nothing on
/// the page has.
pub(super) fn sign_attribute(doc: &Doc) -> &'static str {
    let names = ["data-value", "data-choice", "data-chosen", "data-selection"];
    let used = |name: &str| doc.nodes.iter().any(|n| n.has_attr(name));
    let free = names.into_iter().find(|name| !used(name));
    free.unwrap_or("data-mochi-value")
}

/// Do these emitters write what a control changes besides what it shows?
fn follows(m: &Match) -> bool {
    match m.primitive {
        Primitive::Dialog | Primitive::NavigationMenu => popup::opens(m),
        Primitive::Switch | Primitive::Field => false,
        _ => is_seed(m),
    }
}

fn plan(cx: &Cx<'_>, m: &Match) -> Option<Plan> {
    let doc = cx.doc;
    let popups = match popup::opens(m) {
        true => popups(doc, m),
        false => Vec::new(),
    };
    let own = own_nodes(cx, m);
    let does_itself = |node: NodeId, attribute: Option<&str>| match attribute {
        None => own.contains(&node) || popups.iter().any(|p| p.roots.contains(&node)),
        Some("aria-hidden" | "inert" | "hidden") => {
            // Base UI keeps the rest of the page out of reach while something is open over it.
            let inside = |p: &Popup| doc.is_ancestor(p.trigger, node) || p.trigger == node;
            own.contains(&node) || (!popups.is_empty() && !popups.iter().any(inside))
        }
        Some("open") => own.contains(&node),
        Some(_) => false,
    };
    let mut gaps = Vec::new();
    let itself = Own {
        does: &does_itself,
        shows: shown_by(cx, m, &popups),
    };
    let all = Effects::of(doc, m, &itself);
    let effects = match follows(m) {
        true => all,
        false => {
            if !all.is_empty() && !needs_page(m) {
                gaps.push("what operating it changes besides what it shows is not written".into());
            }
            Effects::default()
        }
    };
    if ticked(doc, m) > 0 {
        gaps.push("the boxes of the browser's own that it ticks as well are not ticked".into());
    }
    let states = m.shown.iter().map(|s| &doc.states()[s.state]);
    match states.map(|s| s.unplaced).sum::<usize>() {
        0 => {}
        lost => gaps.push(format!(
            "{lost} more changes were seen beside elements that the page at rest does not have"
        )),
    }
    let sign = sign(cx, m, &own, &mut gaps);
    let written = own
        .iter()
        .copied()
        .filter(|n| *n < doc.at_rest || popups.is_empty());
    let tips = m.tips.iter().filter_map(|t| popup::tip(doc, t));
    // What is only there while the state lasts is not what a button starts again with.
    let ends = m.shown.first().map(|s| &doc.states()[s.state].ends);
    let closer = match ends {
        Some(Ends::By(other)) if m.primitive == Primitive::Button => Some(*other),
        _ => None,
    };
    // What stands around its members can be a part of another control, such as the panel of an
    // accordion: that one writes it, and this one what is in it.
    let least = least(cx, m)?;
    let around_all = match m.primitive {
        Primitive::Accordion | Primitive::Collapsible | Primitive::Tabs => {
            let mut parts = m.parts.iter().filter(|p| p.node == least);
            parts.all(|p| p.part == "Root")
        }
        _ => false,
    };
    let mut others = cx.a.recognition.matches.iter().filter(|o| o.id != m.id);
    let bare =
        around_all && others.any(|o| o.parts.iter().any(|p| p.node == least) && is_written(doc, o));
    Some(Plan {
        region: match bare {
            true => Region::Span(least, 0..doc.node(least).children.len()),
            false => Region::Element(least),
        },
        written: written.filter(|n| !bare || *n != least).collect(),
        popups,
        tips: tips.collect(),
        effects,
        sign,
        closer: closer.filter(|c| *c != m.root),
        gaps,
        needs_page: needs_page(m),
        hands_on: hands_on(m),
    })
}

/// The component needs something that only the page has: the address the visitor is at, or what
/// its menus hold.
pub(super) fn needs_page(m: &Match) -> bool {
    matches!(m.primitive, Primitive::Dialog | Primitive::NavigationMenu) && !popup::opens(m)
}

/// Is what a component needs from the page handed on by this one around it?
fn hands_on(m: &Match) -> bool {
    popup::opens(m) || matches!(m.primitive, Primitive::RadioGroup | Primitive::Button)
}

/// A plan for every match that gets a component, but for those that are `left` as they are.
pub(super) fn plans(cx: &Cx<'_>, left: &BTreeMap<usize, String>) -> BTreeMap<usize, Plan> {
    let all = cx.a.recognition.matches.iter();
    let written = all.filter(|m| !left.contains_key(&m.id) && is_written(cx.doc, m));
    let mut plans: BTreeMap<usize, Plan> =
        written.filter_map(|m| Some((m.id, plan(cx, m)?))).collect();
    let openers = cx.a.recognition.matches.iter();
    for m in openers {
        if m.opens.is_some_and(|of| !plans.contains_key(&of)) {
            plans.remove(&m.id);
        }
    }
    settle(cx.doc, &mut plans);
    let jsx = cx.jsx();
    for plan in plans.values_mut() {
        plan.gaps.extend(plan.effects.unwritten_inside(&jsx));
    }
    plans
}

/// Do the controls do the same when they are operated?
pub(super) fn do_the_same(doc: &Doc, a: &Match, b: &Match) -> bool {
    let alike = |a: &State, b: &State| {
        let changes = |s: &State| -> Vec<(String, Option<String>, Option<String>)> {
            let changed = told(s).filter(|c| !is_page(doc, c.node)).cloned();
            changed.map(|c| (c.attribute, c.before, c.after)).collect()
        };
        let texts = |s: &State| -> Vec<(String, String)> {
            let texts = s.texts.iter().cloned();
            texts.map(|t| (t.before, t.after)).collect()
        };
        a.action == b.action
            && a.copied == b.copied
            && a.added.len() == b.added.len()
            && a.removed.len() == b.removed.len()
            && matches!(a.ends, Ends::Itself(_)) == matches!(b.ends, Ends::Itself(_))
            && changes(a) == changes(b)
            && texts(a) == texts(b)
    };
    let state = |s: &Shown| &doc.states()[s.state];
    let mut pairs = a.shown.iter().zip(&b.shown);
    a.shown.len() == b.shown.len()
        && pairs.all(|(x, y)| x.key == y.key && alike(state(x), state(y)))
}
