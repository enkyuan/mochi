//! What the page showed when its controls were operated (`Doc::states`), as patterns.
//!
//! A menu that a script adds when its button is clicked is in no snapshot. The rules read the
//! page at rest and would take whatever stands beside the button for the menu, so [`bind`] goes
//! before them: a control that was seen to add something floating is bound to what it added. What
//! stands in the page and is only shown, or added where it takes up room, is left to the rules,
//! which ask [`panel`] for it. Once every control is bound, [`attach`] hands each pattern the
//! states of its members; the emitters and the style translation read everything else from there.
use super::bind::{self, part, unique_keys};
use super::rules::Ctx;
use super::{Evidence, EvidenceSource, Match, Part, Primitive, StateModel};
use crate::evidence::operated::{Action, Ends, State};
use crate::semantic::ir::{Doc, NodeId, Rect, collapse_ws, is_blank, is_interactive_role};
use crate::semantic::tokens::css;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// What a control of a pattern did when it was operated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shown {
    /// The member of the pattern; `None` for one with a single control.
    pub key: Option<String>,
    /// Its place in [`Doc::states`].
    pub state: usize,
}

/// Attributes a script keeps for itself, for the browser or for what Base UI does by itself. The
/// look they stand for is in the classes the project writes.
fn is_bookkeeping(attribute: &str) -> bool {
    matches!(
        attribute,
        "class"
            | "style"
            | "tabindex"
            | "sizes"
            | "loading"
            | "decoding"
            | "fetchpriority"
            | "role"
            | "aria-controls"
            | "aria-owns"
            | "aria-labelledby"
            | "aria-describedby"
            | "aria-activedescendant"
            | "aria-haspopup"
            | ":popover-open"
            | ":modal"
    ) || attribute.starts_with("data-")
}

/// Attributes that say the state of a control, which its component says as well.
fn is_own_state(attribute: &str) -> bool {
    matches!(
        attribute,
        "aria-expanded" | "aria-selected" | "aria-pressed" | "aria-checked" | "aria-current"
    )
}

/// The changed attributes of a state that a project has to write itself: neither a look nor the
/// state of a control nor bookkeeping.
pub fn told(state: &State) -> impl Iterator<Item = &crate::evidence::operated::Changed> {
    let own = |a: &str| is_bookkeeping(a) || is_own_state(a);
    state.changed.iter().filter(move |c| !own(&c.attribute))
}

/// Does a state show a visitor anything? A pointer that leaves a trace behind, such as a height
/// set on a closed menu, does not; nor does a control that leads to another page.
pub fn shows_something(state: &State) -> bool {
    let changes = !state.added.is_empty()
        || !state.removed.is_empty()
        || !state.texts.is_empty()
        || !state.checked.is_empty();
    let looks = !state.changed.is_empty();
    state.left.is_none()
        && match (state.action, &state.ends) {
            (Action::Hover, Ends::Never) => false,
            _ => changes || looks,
        }
}

/// The elements a state adds that hold anything: no scripts, no empty places for messages.
fn added(doc: &Doc, state: &State) -> Vec<NodeId> {
    let nodes = state.added.iter().map(|a| a.node);
    nodes
        .filter(|n| doc.node(*n).is_element())
        .filter(|n| {
            !matches!(
                doc.node(*n).tag.as_str(),
                "script" | "style" | "link" | "template"
            )
        })
        .collect()
}

/// Anything a visitor could see or use in an element.
fn holds_something(doc: &Doc, node: NodeId) -> bool {
    std::iter::once(node).chain(doc.descendants(node)).any(|n| {
        let n = doc.node(n);
        n.text.as_deref().is_some_and(|t| !is_blank(t))
            || matches!(
                n.tag.as_str(),
                "img" | "svg" | "video" | "canvas" | "iframe" | "input" | "button" | "a"
            )
    })
}

/// Out of the flow of the page: it takes up no room where it stands.
pub fn floats(doc: &Doc, node: NodeId) -> bool {
    matches!(doc.node(node).style("position"), Some("absolute" | "fixed"))
}

/// Did a script write the place of an element, in pixels it measured?
pub fn placed_by_script(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    if n.has_attr("data-radix-popper-content-wrapper") {
        return true;
    }
    let Some(style) = n.attr("style").filter(|_| floats(doc, node)) else {
        return false;
    };
    css::parse_declarations(style).iter().any(|d| {
        let value = d.value_css();
        let place = matches!(
            d.name.as_str(),
            "top" | "left" | "right" | "bottom" | "inset" | "transform" | "translate"
        );
        place && value.contains("px") && value.contains(|c: char| ('1'..='9').contains(&c))
    })
}

/// Does the element lie over the whole window?
fn covers(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    if n.style("display") == Some("none") {
        // It has no box, and all the same its styles say where it would be.
        let mut sides = ["top", "right", "bottom", "left"].iter();
        return n.style("position") == Some("fixed") && sides.all(|s| n.style(s) == Some("0px"));
    }
    let (Some(b), Some((width, height))) = (n.bounds, doc.viewport) else {
        return false;
    };
    floats(doc, node) && b.width >= 0.95 * f64::from(width) && b.height >= 0.95 * f64::from(height)
}

/// Does the browser open and close what the control names, without a script? Then it does so in
/// the project as well, as long as both stay the elements they are.
pub(super) fn by_the_browser(doc: &Doc, control: NodeId) -> bool {
    let n = doc.node(control);
    // `--name` is a command for a script of the page.
    let command = n.attr("command").is_some_and(|c| !c.starts_with("--"));
    n.has_attr("popovertarget") || n.has_attr("interestfor") || command && n.has_attr("commandfor")
}

/// Is the element one that [`by_the_browser`] opens?
pub(super) fn is_opened_by_the_browser(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    let Some(id) = n
        .attr("id")
        .filter(|_| n.has_attr("popover") || n.tag == "dialog")
    else {
        return false;
    };
    let names = |a: &str| ["popovertarget", "interestfor", "commandfor"].contains(&a);
    doc.nodes.iter().any(|c| {
        c.attrs
            .iter()
            .any(|(name, value)| names(name) && value == id)
            && by_the_browser(doc, c.id)
    })
}

/// The element that a control shows: what it adds, or what it adds to where that stands apart
/// from the control, or what stands in the page and changes. `None` when that is not one element.
pub(super) fn panel(doc: &Doc, control: NodeId) -> Option<NodeId> {
    let state = doc
        .states()
        .iter()
        .find(|s| s.control == control && !s.closes && shows_something(s))?;
    // The outermost element around a change that does not hold the control as well.
    let apart = |node: NodeId| {
        let around = std::iter::once(node).chain(doc.ancestors(node));
        around
            .take_while(|a| !doc.is_ancestor(*a, control))
            .last()
            .filter(|a| *a != control)
    };
    let added = added(doc, state);
    let changed = state.changed.iter().filter(|c| {
        // The look of the button, and what a script sets on the page around both.
        let around = c.node == control || doc.is_ancestor(c.node, control);
        !around && !doc.is_ancestor(control, c.node)
    });
    let of_added: BTreeSet<Option<NodeId>> = added.iter().map(|n| apart(*n)).collect();
    if !added.is_empty() {
        let mut one = of_added.into_iter();
        return one.next().flatten().filter(|_| one.next().is_none());
    }
    let of_changed: BTreeSet<NodeId> = changed.filter_map(|c| apart(c.node)).collect();
    let mut shown = of_changed.into_iter().filter(|n| !is_in_sight(doc, *n));
    shown.next().filter(|_| shown.next().is_none())
}

/// What a click on the control opens, to stay until it is closed again.
pub(super) fn opens(doc: &Doc, control: NodeId) -> Option<NodeId> {
    let mut states = doc.states().iter().filter(|s| s.control == control);
    let state = states.find(|s| !s.closes && shows_something(s))?;
    let stays = !matches!(state.ends, Ends::Itself(_) | Ends::Never | Ends::Leave);
    (state.action == Action::Click && stays)
        .then(|| panel(doc, control))
        .flatten()
}

/// Does the page at rest keep an element out of sight or out of reach?
pub fn is_shut(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    let unseen = |n: NodeId| {
        let opacity = doc
            .node(n)
            .style("opacity")
            .and_then(|o| o.parse::<f64>().ok());
        opacity.is_some_and(|o| o < 0.01)
    };
    let away = match (n.bounds, doc.viewport) {
        (Some(b), Some((width, height))) => {
            let (right, bottom) = (b.x + b.width, b.y + b.height);
            let fixed = n.style("position") == Some("fixed");
            b.x >= f64::from(width)
                || right <= 0.0
                || bottom <= 0.0
                || fixed && b.y >= f64::from(height)
        }
        _ => false,
    };
    doc.inert(node)
        || doc.hidden(node)
        || away
        || std::iter::once(node).chain(doc.ancestors(node)).any(unseen)
}

/// Does the page at rest show an element? Where nothing is known of its box, nothing says so.
pub fn is_in_sight(doc: &Doc, node: NodeId) -> bool {
    let flat = |b: Rect| b.width < 1.0 || b.height < 1.0;
    let cuts_it_off = |n: NodeId| {
        let n = doc.node(n);
        let cuts = |side: &str| n.style(side).is_some_and(|v| v != "visible");
        n.bounds.is_some_and(flat) && (cuts("overflow-x") || cuts("overflow-y"))
    };
    !is_shut(doc, node)
        && !doc.node(node).bounds.is_none_or(flat)
        && !doc.ancestors(node).any(cuts_it_off)
}

/// The controls that were seen to bring an element of the page into sight, which is out of it at
/// rest.
pub(super) fn openers(doc: &Doc, node: NodeId) -> Vec<NodeId> {
    if !is_shut(doc, node) {
        return Vec::new();
    }
    let shows = |s: &&State| {
        let around = |n: NodeId| n == node || doc.is_ancestor(n, node);
        let of_page = |n: NodeId| n == s.control || doc.is_ancestor(n, s.control);
        let shown = s.changed.iter().any(|c| around(c.node) && !of_page(c.node));
        s.action == Action::Click && !s.closes && shown && shows_something(s)
    };
    let mut out: Vec<NodeId> = doc
        .states()
        .iter()
        .filter(shows)
        .map(|s| s.control)
        .collect();
    out.retain(|c| !doc.is_ancestor(node, *c));
    out.sort_unstable();
    out.dedup();
    out
}

/// The part of the page a state adds that is about its control: the element with a role of its
/// own, else the first that holds anything.
fn surface(doc: &Doc, roots: &[NodeId]) -> Option<(NodeId, Option<&'static str>)> {
    const ROLES: &[&str] = &["menu", "listbox", "dialog", "alertdialog", "tooltip"];
    let role = |n: NodeId| {
        ROLES
            .iter()
            .copied()
            .find(|r| doc.node(n).role() == Some(r))
    };
    let all = roots
        .iter()
        .flat_map(|r| std::iter::once(*r).chain(doc.descendants(*r)));
    let with_role = all.clone().find(|n| role(*n).is_some());
    with_role.map(|n| (n, role(n))).or_else(|| {
        let mut shown = roots.iter().copied().filter(|r| holds_something(doc, *r));
        let mut surface = shown.next()?;
        // An element that only has a place is around the popup.
        while placed_by_script(doc, surface) {
            let mut children = doc.element_children(surface);
            match (children.next(), children.next()) {
                (Some(one), None) => surface = one,
                _ => break,
            }
        }
        Some((surface, None))
    })
}

fn editable(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    matches!(n.tag.as_str(), "input" | "textarea") || n.attr("contenteditable") == Some("true")
}

/// Does a state keep the visitor inside what it shows?
fn is_modal(doc: &Doc, state: &State, roots: &[NodeId], surface: NodeId) -> bool {
    let out_of_reach = |a: &str| matches!(a, "inert" | "aria-hidden");
    let covered = || {
        let mut all = roots
            .iter()
            .flat_map(|r| std::iter::once(*r).chain(doc.descendants(*r)));
        all.any(|n| covers(doc, n))
    };
    doc.node(surface).aria_bool("aria-modal") == Some(true)
        || covered()
        || state
            .changed
            .iter()
            .any(|c| out_of_reach(&c.attribute) && c.after.as_deref().is_some_and(|v| v != "false"))
}

/// What one control adds.
struct Popup {
    state: usize,
    control: NodeId,
    /// The outermost elements that were added.
    roots: Vec<NodeId>,
    surface: NodeId,
    primitive: Primitive,
}

fn popup(doc: &Doc, index: usize) -> Option<Popup> {
    let state = &doc.states()[index];
    if state.closes || !shows_something(state) || by_the_browser(doc, state.control) {
        return None;
    }
    let control = state.control;
    let mut roots = added(doc, state);
    if roots.is_empty() {
        // Nothing but its button says what a list is for that the page has all the time.
        roots.extend(panel(doc, control));
        if surface(doc, &roots)?.1 != Some("listbox") {
            return None;
        }
    }
    let (surface, role) = surface(doc, &roots)?;
    let holds = |roles: &[&str]| {
        let mut all = doc.descendants(surface).into_iter();
        all.any(|n| doc.node(n).role().is_some_and(|r| roles.contains(&r)))
    };
    let modal = || is_modal(doc, state, &roots, surface);
    let hovered = state.action == Action::Hover;
    // Whether what holds no role takes up room is for the element that comes into sight.
    let aloft = || {
        let place = panel(doc, control).unwrap_or(surface);
        let top = std::iter::once(place).chain(doc.descendants(place));
        let within = top.take_while(|n| *n <= surface);
        within
            .filter(|n| doc.node(*n).is_element())
            .any(|n| floats(doc, n))
    };
    let primitive = match role {
        Some("listbox") if holds(&["option"]) => match editable(doc, control) {
            true => Primitive::Combobox,
            false => Primitive::Select,
        },
        _ if editable(doc, control) => return None,
        Some("menu") if holds(&["menuitem", "menuitemcheckbox", "menuitemradio"]) => {
            Primitive::Menu
        }
        Some("alertdialog") => Primitive::AlertDialog,
        Some("dialog") if modal() => Primitive::Dialog,
        Some("tooltip") => Primitive::Tooltip,
        _ if hovered && !holds(&["link", "button"]) => Primitive::Tooltip,
        _ if hovered => Primitive::Popover,
        // A window of its own that nothing calls one.
        None if roots.iter().any(|r| covers(doc, *r)) => Primitive::Dialog,
        None if !aloft() => return None,
        _ => Primitive::Popover,
    };
    Some(Popup {
        state: index,
        control,
        roots,
        surface,
        primitive,
    })
}

/// How sure a pattern is that was seen working.
const SEEN: f32 = 1.0;

fn seen(rule: &str, primitive: Primitive, root: NodeId, label: Option<String>) -> Match {
    Match {
        id: 0,
        primitive,
        rule: format!("recorded.{rule}"),
        root,
        label: label.filter(|l| !l.is_empty()),
        parts: Vec::new(),
        props: BTreeMap::new(),
        state: StateModel::Uncontrolled {
            default: Some("closed".into()),
            observed_from: "the page before the control was operated".into(),
        },
        confidence: SEEN,
        evidence: Vec::new(),
        gaps: Vec::new(),
        js: None,
        linked: None,
        shown: Vec::new(),
    }
}

/// What was seen, as evidence.
fn testify(doc: &Doc, m: &mut Match, state: usize) {
    let s = &doc.states()[state];
    let did = match s.action {
        Action::Hover => "hovering",
        Action::Click => "clicking",
    };
    let what = match (s.added.is_empty(), &s.ends) {
        (false, _) => "adds what it shows to the page",
        (true, Ends::Itself(_)) => "changes the page for a moment",
        (true, _) => "changes what the page shows",
    };
    m.evidence.push(Evidence {
        rule: m.rule.clone(),
        source: EvidenceSource::Recorded,
        detail: format!("{did} the control {what}"),
        node: Some(s.control),
        weight: 0.0,
    });
}

fn keyed(name: &str, node: NodeId, (key, source): (String, &str)) -> Part {
    Part {
        key: Some(key),
        key_source: Some(source.to_owned()),
        ..part(name, node)
    }
}

/// The value each option or item goes by: what the page calls it, else what it says.
fn values(doc: &Doc, nodes: &[NodeId]) -> (Vec<String>, &'static str) {
    let told = |attribute: &str| -> Option<Vec<String>> {
        let all = nodes.iter().map(|n| {
            let value = doc.node(*n).attr(attribute)?.trim();
            (!value.is_empty()).then(|| value.to_owned())
        });
        let all: Vec<String> = all.collect::<Option<_>>()?;
        let distinct: BTreeSet<&String> = all.iter().collect();
        (distinct.len() == all.len()).then_some(all)
    };
    if let Some(all) = told("data-value").or_else(|| told("value")) {
        return (all, "the value the page gives it");
    }
    let said = nodes.iter().enumerate().map(|(at, n)| {
        let label = bind::short_label(doc, *n);
        let slug = label.as_deref().map(bind::slug).filter(|s| !s.is_empty());
        slug.unwrap_or_else(|| format!("item-{}", at + 1))
    });
    (unique_keys(said.collect()), "slug of the accessible name")
}

fn within<'d>(doc: &'d Doc, node: NodeId, role: &'d str) -> impl Iterator<Item = NodeId> + 'd {
    let all = doc.descendants(node).into_iter();
    all.filter(move |n| doc.node(*n).role() == Some(role))
}

/// The options of a list, with the headings of their groups.
fn options(doc: &Doc, list: NodeId, m: &mut Match) {
    let nodes: Vec<NodeId> = within(doc, list, "option").collect();
    let (keys, source) = values(doc, &nodes);
    let selected = nodes
        .iter()
        .position(|n| doc.node(*n).aria_bool("aria-selected") == Some(true));
    if let Some(at) = selected {
        m.props.insert("defaultValue".into(), keys[at].clone());
    }
    for (node, key) in nodes.iter().zip(keys) {
        m.parts.push(keyed("Item", *node, (key, source)));
    }
    for group in within(doc, list, "group") {
        m.parts.push(part("Group", group));
        let named = doc.node(group).id_refs("aria-labelledby");
        if let Some(label) = named.into_iter().find_map(|id| doc.resolve(id)) {
            m.parts.push(part("GroupLabel", label));
        }
    }
}

/// The text of a button that says which option is chosen: the text node with nothing but the
/// label of the option, or the last one that ends with it.
fn value_text(doc: &Doc, control: NodeId, m: &Match) -> Option<(NodeId, String)> {
    let said = |n: NodeId| {
        let text = doc.node(n).text.as_deref().map(collapse_ws)?;
        Some(text.trim().to_owned()).filter(|t| !t.is_empty())
    };
    let items = m.parts.iter().filter(|p| p.part == "Item");
    let labels: Vec<(String, String)> = items
        .filter_map(|p| Some((p.key.clone()?, collapse_ws(&doc.text_content(p.node, 200)))))
        .map(|(key, label)| (key, label.trim().to_owned()))
        .collect();
    let chosen = m.props.get("defaultValue");
    let texts: Vec<NodeId> = doc.descendants(control);
    let mut found = texts.iter().rev().filter_map(|n| {
        let text = said(*n)?;
        let is = |(key, label): &&(String, String)| {
            *label == text && chosen.is_none_or(|chosen| chosen == key)
        };
        labels.iter().find(is).map(|(key, _)| (*n, key.clone()))
    });
    found.next()
}

/// The options of a list, and the text of its button that says which one is chosen.
pub(super) fn choice(doc: &Doc, control: NodeId, list: NodeId, m: &mut Match) {
    options(doc, list, m);
    if m.primitive == Primitive::Select
        && let Some((text, key)) = value_text(doc, control, m)
    {
        m.parts.push(part("Value", text));
        m.props.entry("defaultValue".into()).or_insert(key);
    }
}

/// Everything a menu lists, but for what stands in a menu within it.
pub(super) fn menu_items(doc: &Doc, menu: NodeId, m: &mut Match) {
    let inside = |n: NodeId| {
        let mut around = doc.ancestors(n);
        around.find(|a| doc.node(*a).role() == Some("menu")) == Some(menu)
    };
    let nodes: Vec<NodeId> = doc
        .descendants(menu)
        .into_iter()
        .filter(|n| inside(*n))
        .collect();
    let is_item = |n: &NodeId| {
        doc.node(*n)
            .role()
            .is_some_and(|r| r.starts_with("menuitem"))
    };
    let items: Vec<NodeId> = nodes.iter().copied().filter(is_item).collect();
    let (keys, source) = values(doc, &items);
    let mut keys = keys.into_iter();
    for node in nodes {
        let n = doc.node(node);
        let name = match n.role() {
            Some("menuitem") if n.tag == "a" && n.has_attr("href") => "LinkItem",
            Some("menuitem") => "Item",
            Some("menuitemcheckbox") => "CheckboxItem",
            Some("menuitemradio") => "RadioItem",
            Some("separator") => {
                m.parts.push(part("Separator", node));
                continue;
            }
            _ => continue,
        };
        let key = keys.next().unwrap_or_default();
        m.parts.push(keyed(name, node, (key, source)));
    }
}

/// Buttons that close the dialog or popup they stand in: seen to, or called that.
fn closers(doc: &Doc, state: Option<usize>, surface: NodeId) -> Vec<NodeId> {
    let states = doc.states();
    let mut out: Vec<NodeId> = states
        .iter()
        .filter(|s| s.closes && state.is_some() && s.within == state)
        .map(|s| s.control)
        .collect();
    if let Some(Ends::By(control)) = state.map(|s| &states[s].ends) {
        out.push(*control);
    }
    let called = |n: &NodeId| {
        let name = doc.node(*n).name.as_deref().unwrap_or("").to_lowercase();
        matches!(
            name.trim(),
            "close" | "cancel" | "dismiss" | "×" | "✕" | "not now" | "no thanks"
        ) || name.starts_with("close ")
    };
    out.extend(within(doc, surface, "button").filter(called));
    out.retain(|n| doc.is_ancestor(surface, *n));
    out.sort_unstable();
    out.dedup();
    out
}

/// The parts of a dialog or a popup with a title. `roots`: what comes and goes with it.
pub(super) fn window(
    doc: &Doc,
    (surface, roots): (NodeId, &[NodeId]),
    state: Option<usize>,
    m: &mut Match,
) {
    if matches!(m.primitive, Primitive::Dialog | Primitive::AlertDialog) {
        let mut all = roots
            .iter()
            .flat_map(|r| std::iter::once(*r).chain(doc.descendants(*r)));
        let cover = all.find(|n| {
            let apart = *n != surface && !doc.is_ancestor(*n, surface);
            apart && !doc.is_ancestor(surface, *n) && covers(doc, *n) && !holds_something(doc, *n)
        });
        if let Some(cover) = cover {
            m.parts.push(part("Backdrop", cover));
            m.gaps.retain(|g| !g.starts_with(bind::NO_BACKDROP));
        }
    }
    let named = |attribute: &str| {
        let ids = doc.node(surface).id_refs(attribute);
        let found = ids.into_iter().find_map(|id| {
            // The same dialog can have been seen more than once, each time with the same ids.
            let mut own = doc.descendants(surface).into_iter();
            own.find(|n| doc.node(*n).attr("id") == Some(id))
        });
        found.filter(|n| !is_interactive_role(doc.node(*n).role().unwrap_or("")))
    };
    let heading = || within(doc, surface, "heading").next();
    let labelled = doc.node(surface).has_attr("aria-label");
    let title = named("aria-labelledby").or_else(|| heading().filter(|_| !labelled));
    if let Some(title) = title {
        m.parts.push(part("Title", title));
    }
    if let Some(text) = named("aria-describedby").filter(|n| Some(*n) != title) {
        m.parts.push(part("Description", text));
    }
    for close in closers(doc, state, surface) {
        m.parts.push(part("Close", close));
    }
}

/// What to call a control that shows its value as well: its name without that.
fn label(doc: &Doc, popup: &Popup, m: &Match) -> Option<String> {
    let name = doc.node(popup.control).name.clone();
    let Some((value, _)) = value_text(doc, popup.control, m) else {
        return name.or_else(|| doc.node(popup.surface).name.clone());
    };
    let value = collapse_ws(doc.node(value).text.as_deref().unwrap_or(""));
    let name = name.unwrap_or_default();
    let rest = name.trim().strip_suffix(value.trim()).unwrap_or(&name);
    let rest = rest.trim().trim_end_matches(':').trim();
    let list = || doc.node(popup.surface).name.clone();
    Some(rest.to_owned())
        .filter(|r| !r.is_empty())
        .or_else(list)
}

fn bind_popup(doc: &Doc, popup: &Popup) -> Match {
    let rule = match popup.primitive {
        Primitive::Menu => "menu",
        Primitive::Select => "select",
        Primitive::Combobox => "combobox",
        Primitive::Dialog => "dialog",
        Primitive::AlertDialog => "alert-dialog",
        Primitive::Tooltip => "tooltip",
        _ => "popover",
    };
    let mut m = seen(rule, popup.primitive, popup.control, None);
    let trigger = match popup.primitive {
        Primitive::Combobox => "Input",
        _ => "Trigger",
    };
    m.parts.push(part(trigger, popup.control));
    m.parts.push(part("Popup", popup.surface));
    match popup.primitive {
        Primitive::Select | Primitive::Combobox => {
            choice(doc, popup.control, popup.surface, &mut m);
            m.gaps.push(
                "what choosing an option changes on the page was not recorded: bind it through `onValueChange`".into(),
            );
        }
        Primitive::Menu => menu_items(doc, popup.surface, &mut m),
        Primitive::Tooltip => {}
        _ => {
            let shown = (popup.surface, &popup.roots[..]);
            window(doc, shown, Some(popup.state), &mut m);
        }
    }
    if doc.states()[popup.state].action == Action::Hover {
        m.props.insert("openOnHover".into(), "true".into());
    }
    if matches!(popup.primitive, Primitive::Dialog) {
        m.props.insert("modal".into(), "true".into());
    }
    m.label = label(doc, popup, &m);
    m.shown.push(Shown {
        key: None,
        state: popup.state,
    });
    testify(doc, &mut m, popup.state);
    m
}

/// Menus that open while the pointer is on their buttons, in one navigation.
fn bind_navigation(doc: &Doc, popups: &[&Popup]) -> Option<Match> {
    let triggers: Vec<NodeId> = popups.iter().map(|p| p.control).collect();
    // The buttons stand side by side, each by itself or in an element of its own.
    let list = match triggers[..] {
        [one] => {
            let parent = doc.node(one).parent?;
            let alone = doc.element_children(parent).count() == 1;
            alone
                .then(|| doc.node(parent).parent)
                .flatten()
                .unwrap_or(parent)
        }
        _ => doc.lowest_common_ancestor(&triggers)?,
    };
    let items = triggers.iter().map(|t| {
        let around = std::iter::once(*t).chain(doc.ancestors(*t));
        around.take_while(|a| *a != list).last()
    });
    let items: Vec<NodeId> = items.collect::<Option<_>>()?;
    let mut m = seen("navigation-menu", Primitive::NavigationMenu, list, None);
    let around = std::iter::once(list).chain(doc.ancestors(list));
    let nav = around
        .take(4)
        .find(|a| doc.node(*a).role() == Some("navigation"));
    m.label = nav.and_then(|n| doc.node(n).name.clone());
    m.parts.push(part("Root", list));
    m.parts.push(part("List", list));
    let (keys, source) = values(doc, &triggers);
    for ((popup, item), key) in popups.iter().zip(items).zip(keys) {
        m.parts.push(keyed("Item", item, (key.clone(), source)));
        m.parts
            .push(keyed("Trigger", popup.control, (key.clone(), source)));
        m.parts
            .push(keyed("Content", popup.surface, (key.clone(), source)));
        m.shown.push(Shown {
            key: Some(key),
            state: popup.state,
        });
        testify(doc, &mut m, popup.state);
    }
    Some(m)
}

/// The menus of a menu bar.
fn bind_menubar(doc: &Doc, bar: NodeId, popups: &[&Popup]) -> Match {
    let mut m = seen(
        "menubar",
        Primitive::Menubar,
        bar,
        doc.node(bar).name.clone(),
    );
    m.parts.push(part("", bar));
    let triggers: Vec<NodeId> = popups.iter().map(|p| p.control).collect();
    let (keys, source) = values(doc, &triggers);
    for (popup, key) in popups.iter().zip(keys) {
        m.parts
            .push(keyed("Trigger", popup.control, (key.clone(), source)));
        m.parts
            .push(keyed("Popup", popup.surface, (key.clone(), source)));
        menu_items(doc, popup.surface, &mut m);
        m.shown.push(Shown {
            key: Some(key),
            state: popup.state,
        });
        testify(doc, &mut m, popup.state);
    }
    m
}

/// Everything a rule would otherwise take for a pattern of its own.
fn claim(doc: &Doc, m: &Match, claimed: &mut BTreeSet<NodeId>) {
    claimed.insert(m.root);
    claimed.extend(m.parts.iter().map(|p| p.node));
    // Items of a list that opens are bound to it, also where they are no parts of their own.
    for popup in m.parts.iter().filter(|p| p.part == "Popup") {
        let owned = |n: &NodeId| {
            let role = doc.node(*n).role().unwrap_or("");
            matches!(role, "option" | "separator" | "group") || role.starts_with("menuitem")
        };
        claimed.extend(doc.descendants(popup.node).into_iter().filter(owned));
    }
}

/// Bind every control that was seen to add something floating. `theirs`: controls another way of
/// recognizing them knows more about.
pub(super) fn bind(
    cx: &Ctx<'_>,
    theirs: &BTreeSet<NodeId>,
    claimed: &mut BTreeSet<NodeId>,
) -> Vec<Match> {
    let doc = cx.doc;
    let popups: Vec<Popup> = (0..doc.states().len())
        .filter_map(|index| popup(doc, index))
        .filter(|p| !theirs.contains(&p.control))
        .collect();
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    let mut out: Vec<Match> = Vec::new();
    // Several that open on hover, side by side in one navigation or in one place.
    let hovered = |p: &&Popup| {
        doc.states()[p.state].action == Action::Hover && p.primitive == Primitive::Popover
    };
    let landmark = |p: &Popup| {
        let mut around = doc.ancestors(p.control);
        around.find(|a| doc.node(*a).role() == Some("navigation"))
    };
    let place = |p: &Popup| doc.node(p.roots[0]).parent;
    let mut navigations: Vec<Vec<&Popup>> = Vec::new();
    for popup in popups.iter().filter(hovered) {
        let same = |group: &&mut Vec<&Popup>| {
            landmark(group[0]).is_some() && landmark(group[0]) == landmark(popup)
                || place(group[0]) == place(popup)
        };
        match navigations.iter_mut().find(same) {
            Some(group) => group.push(popup),
            None => navigations.push(vec![popup]),
        }
    }
    for group in navigations {
        if (group.len() > 1 || landmark(group[0]).is_some())
            && let Some(m) = bind_navigation(doc, &group)
        {
            taken.extend(group.iter().map(|p| p.state));
            out.push(m);
        }
    }
    let mut bars: BTreeMap<NodeId, Vec<&Popup>> = BTreeMap::new();
    for popup in popups.iter().filter(|p| p.primitive == Primitive::Menu) {
        let mut around = doc.ancestors(popup.control);
        if let Some(bar) = around.find(|a| doc.node(*a).role() == Some("menubar")) {
            bars.entry(bar).or_default().push(popup);
        }
    }
    for (bar, group) in bars {
        taken.extend(group.iter().map(|p| p.state));
        out.push(bind_menubar(doc, bar, &group));
    }
    let mut bound: BTreeSet<NodeId> = BTreeSet::new();
    for popup in popups.iter().filter(|p| !taken.contains(&p.state)) {
        // One that opens on hover opens the same on a click.
        if bound.insert(popup.control) {
            out.push(bind_popup(doc, popup));
        }
    }
    out.sort_by_key(|m| m.root);
    for m in &out {
        claim(doc, m, claimed);
    }
    out
}

/// Give every pattern what operating its controls showed.
pub(super) fn attach(doc: &Doc, matches: &mut [Match]) {
    let used: BTreeSet<usize> = matches
        .iter()
        .flat_map(|m| m.shown.iter().map(|s| s.state))
        .collect();
    for (index, state) in doc.states().iter().enumerate() {
        let native = by_the_browser(doc, state.control);
        if used.contains(&index) || state.closes || native || !shows_something(state) {
            continue;
        }
        let of = |m: &Match| {
            let operated = ["Tab", "Toggle", "Radio", "Trigger", "Root", ""];
            let at = m
                .parts
                .iter()
                .position(|p| p.node == state.control && operated.contains(&p.part.as_str()))?;
            // The trigger of an accordion goes by the key of its item.
            let triggers = m.parts[..at].iter().filter(|p| p.part == "Trigger");
            let nth = triggers.count();
            let item = m.parts.iter().filter(|p| p.part == "Item").nth(nth);
            let key = m.parts[at].key.clone();
            Some(key.or_else(|| item.and_then(|i| i.key.clone())))
        };
        // A control with a pattern of its own is no plain button, although it is one as well.
        let found = matches
            .iter()
            .enumerate()
            .filter_map(|(at, m)| Some((at, of(m)?)))
            .min_by_key(|(at, _)| matches[*at].primitive == Primitive::Button);
        let Some((at, key)) = found else {
            continue;
        };
        let m = &mut matches[at];
        if m.shown.iter().any(|s| s.key == key) {
            continue;
        }
        if m.rule == "navigation-menu.hover-state" {
            let Some(popup) = popup(doc, index) else {
                continue;
            };
            m.parts.push(Part {
                key: key.clone(),
                ..part("Content", popup.surface)
            });
            m.gaps.retain(|g| !g.starts_with(bind::NO_MENUS));
        }
        m.shown.push(Shown { key, state: index });
        testify(doc, m, index);
    }
    // What a window of the page holds is known best once it was seen open.
    for m in matches {
        let window_of_its_own = matches!(
            m.primitive,
            Primitive::Dialog | Primitive::AlertDialog | Primitive::Popover
        );
        let written = m.js.as_ref().is_some_and(|js| js.state.is_some());
        let surface = m.parts.iter().find(|p| p.part == "Popup").map(|p| p.node);
        let bound = |p: &Part| matches!(p.part.as_str(), "Title" | "Description" | "Close");
        if let Some(surface) = surface.filter(|n| *n < doc.at_rest)
            && window_of_its_own
            && !written
            && !m.parts.iter().any(bound)
        {
            let state = m.shown.first().map(|s| s.state);
            // What lies over the page behind it changes with it.
            let changed = state.into_iter().flat_map(|s| &doc.states()[s].changed);
            let mut roots: Vec<NodeId> = changed
                .map(|c| c.node)
                .filter(|n| covers(doc, *n))
                .collect();
            roots.push(surface);
            window(doc, (surface, &roots), state, m);
        }
    }
}
