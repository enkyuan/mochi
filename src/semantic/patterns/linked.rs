//! Content that tabs or toggles switch although no ARIA says so.
//!
//! `role=tab` without a `tabpanel`, and any row of `aria-pressed` buttons, leaves open what the
//! buttons show. The capture often holds it all the same: near the buttons sits a group of like
//! siblings, one per button and in the same order, all hidden but the one at the selected
//! button's place. [`link`] looks for such groups once every control of the page is bound.
//!
//! Position is the only tie, so a group counts only when nothing else explains it: as many
//! siblings as buttons, one tag, the same classes apart from words of state, and exactly the
//! right one shown; in the same section, with no heading in between and not inside another
//! control. A group goes to the control nearest to it.
use super::{Evidence, EvidenceSource, Match, Primitive};
use crate::semantic::components::words;
use crate::semantic::ir::{Doc, NodeId, is_interactive_role};
use crate::semantic::tokens::styles::switches::says_state;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// How many ancestors of the buttons are searched. Beyond that the nearest common element is a
/// page section or the page, and a match says little.
const LEVELS: usize = 4;

/// What the members of a control show, member by member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Linked {
    /// The lowest element that holds the buttons and what they show.
    pub scope: NodeId,
    /// Groups of like siblings, each with one element per member in member order.
    pub groups: Vec<Vec<NodeId>>,
}

/// Words of a class that tell the size of the screen, not the state of a control.
const VIEWPORT_WORDS: &[&str] = &[
    "mobile", "desktop", "tablet", "phone", "small", "medium", "large", "sm", "md", "lg", "xl",
];

/// Utilities that say whether and where an element shows: the ones a script swaps to show one
/// of several. A variant (`md:block`) is about the viewport and stays part of the identity.
fn says_shown(class: &str) -> bool {
    let class = class.strip_prefix('-').unwrap_or(class);
    matches!(
        class,
        "block"
            | "flex"
            | "grid"
            | "inline"
            | "inline-block"
            | "inline-flex"
            | "contents"
            | "visible"
            | "absolute"
            | "relative"
            | "static"
    ) || [
        "opacity-",
        "translate-",
        "scale-",
        "rotate-",
        "blur-",
        "z-",
        "pointer-events-",
    ]
    .iter()
    .any(|p| class.starts_with(p) && !class.contains(':'))
}

/// The classes that say what the element is, without the ones that say whether it shows.
fn identity(doc: &Doc, node: NodeId) -> BTreeSet<&str> {
    doc.node(node)
        .classes
        .iter()
        .map(String::as_str)
        .filter(|c| !says_state(c) && !says_shown(c))
        .collect()
}

/// Everything on the element itself that hides it in the capture.
fn hidden_by(doc: &Doc, node: NodeId) -> Vec<&'static str> {
    let n = doc.node(node);
    let style = |key: &str| n.style(key).unwrap_or("");
    let mut out = Vec::new();
    if n.has_attr("hidden") {
        out.push("`hidden`");
    }
    if n.attr("inert").is_some_and(|v| v != "false") {
        out.push("`inert`");
    }
    if n.aria_bool("aria-hidden") == Some(true) {
        out.push("`aria-hidden`");
    }
    if style("display") == "none" {
        out.push("`display: none`");
    }
    if matches!(style("visibility"), "hidden" | "collapse") {
        out.push("`visibility: hidden`");
    }
    if style("opacity").parse::<f64>().is_ok_and(|o| o < 0.01) {
        out.push("`opacity: 0`");
    }
    if style("display") != "none" && n.bounds.is_some_and(|b| b.width == 0.0 || b.height == 0.0) {
        out.push("no size");
    }
    out
}

/// What hides every element but the one at `selected`; `None` when the capture does not single
/// that one out.
fn singled_out(doc: &Doc, nodes: &[NodeId], selected: usize) -> Option<&'static str> {
    let shown = hidden_by(doc, nodes[selected]);
    let mut others = nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != selected)
        .map(|(_, n)| hidden_by(doc, *n));
    let first = others.next()?;
    let rest: Vec<Vec<&str>> = others.collect();
    // One thing they all share and the shown one lacks, or anything at all when it has nothing.
    first
        .iter()
        .find(|by| !shown.contains(by) && rest.iter().all(|r| r.contains(by)))
        .or_else(|| {
            first
                .first()
                .filter(|_| shown.is_empty() && rest.iter().all(|r| !r.is_empty()))
        })
        .copied()
}

/// Do the siblings differ only by a class of their own (`pane-codex`, `pane-sdk`)? With two of
/// them the class has to name its button: `desktop` and `mobile` are two like that as well.
fn named_apart(doc: &Doc, nodes: &[NodeId], keys: &[Option<String>]) -> bool {
    let sets: Vec<BTreeSet<&str>> = nodes.iter().map(|n| identity(doc, *n)).collect();
    let own: Vec<Vec<&str>> = sets
        .iter()
        .enumerate()
        .map(|(i, set)| {
            set.iter()
                .copied()
                .filter(|c| {
                    !sets
                        .iter()
                        .enumerate()
                        .any(|(j, other)| j != i && other.contains(c))
                })
                .collect()
        })
        .collect();
    let shared = |i: usize| sets[i].len() - own[i].len();
    own.iter().enumerate().all(|(i, classes)| {
        let own_words: Vec<String> = classes.iter().flat_map(|c| words(c)).collect();
        !classes.is_empty()
            && shared(i) == shared(0)
            && !classes.iter().any(|c| c.contains(':'))
            && !own_words
                .iter()
                .any(|w| VIEWPORT_WORDS.contains(&w.as_str()))
            && (nodes.len() > 2
                || keys[i]
                    .as_deref()
                    .is_some_and(|k| words(k).iter().any(|w| own_words.contains(w))))
    })
}

/// The groups among `kids` that a control with these members can switch, with what hides all but
/// the selected one.
fn groups_among(
    doc: &Doc,
    kids: &[NodeId],
    keys: &[Option<String>],
    selected: usize,
) -> Vec<(Vec<NodeId>, &'static str)> {
    let mut alike: Vec<Vec<NodeId>> = Vec::new();
    for &k in kids {
        let like =
            |o: NodeId| doc.node(o).tag == doc.node(k).tag && identity(doc, o) == identity(doc, k);
        match alike.iter_mut().find(|g| like(g[0])) {
            Some(g) => g.push(k),
            None => alike.push(vec![k]),
        }
    }
    let mut found = Vec::new();
    for like in alike.iter().filter(|g| g.len() % keys.len() == 0) {
        // Two prices, each per month and per year, are four of a kind.
        let sets: Option<Vec<_>> = like
            .chunks(keys.len())
            .map(|set| singled_out(doc, set, selected).map(|by| (set.to_vec(), by)))
            .collect();
        found.extend(
            sets.filter(|s| s.iter().all(|(_, by)| *by == s[0].1))
                .unwrap_or_default(),
        );
    }
    let one_tag = || {
        kids.len() == keys.len()
            && kids
                .iter()
                .all(|k| doc.node(*k).tag == doc.node(kids[0]).tag)
    };
    if found.is_empty()
        && one_tag()
        && named_apart(doc, kids, keys)
        && let Some(by) = singled_out(doc, kids, selected)
    {
        found.push((kids.to_vec(), by));
    }
    found
}

/// Tabs without panels or single-choice toggles: what the search needs to know of them.
struct Control {
    at: usize,
    buttons: NodeId,
    keys: Vec<Option<String>>,
    selected: usize,
}

/// The element with the buttons, the name of a button's part and the attribute that selects it.
fn buttons(m: &Match) -> Option<(NodeId, &'static str, &'static str)> {
    let (part, member, state) = match m.primitive {
        Primitive::Tabs => ("List", "Tab", "aria-selected"),
        Primitive::ToggleGroup => ("", "Toggle", "aria-pressed"),
        _ => return None,
    };
    let node = m.parts.iter().find(|p| p.part == part)?.node;
    Some((node, member, state))
}

fn control(doc: &Doc, at: usize, m: &Match) -> Option<Control> {
    let (node, member, state) = buttons(m)?;
    if m.parts.iter().any(|p| p.part == "Panel")
        || m.props.get("multiple").is_some_and(|v| v == "true")
    {
        return None;
    }
    let members: Vec<_> = m.parts.iter().filter(|p| p.part == member).collect();
    let on: Vec<usize> = (0..members.len())
        .filter(|i| doc.node(members[*i].node).aria_bool(state) == Some(true))
        .collect();
    let &[selected] = on.as_slice() else {
        return None;
    };
    (members.len() > 1).then(|| Control {
        at,
        buttons: node,
        keys: members.iter().map(|p| p.key.clone()).collect(),
        selected,
    })
}

/// A group of like siblings, one per member.
struct Group {
    nodes: Vec<NodeId>,
    by: &'static str,
    /// Steps through the tree to the buttons; whether it stands before them; elements in between.
    distance: (usize, bool, usize),
}

struct Found {
    scope: NodeId,
    groups: Vec<Group>,
}

/// Not a piece of content that a script shows and hides.
const NOT_CONTENT: &[&str] = &[
    "main", "svg", "script", "style", "template", "noscript", "iframe",
];

/// A control of its own: what is inside does not hang on buttons outside.
fn is_control(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    matches!(n.tag.as_str(), "label" | "summary")
        || n.role()
            .is_some_and(|r| r != "link" && is_interactive_role(r))
}

/// A part of the page that is about one thing. Buttons in it do not switch what is beyond it.
fn is_section(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    matches!(n.tag.as_str(), "section" | "article" | "aside" | "dialog")
        || matches!(
            n.role(),
            Some("region" | "banner" | "contentinfo" | "complementary" | "dialog" | "alertdialog")
        )
}

/// The last node of a subtree; nodes are numbered in page order.
fn end(doc: &Doc, node: NodeId) -> NodeId {
    let last = std::iter::successors(Some(node), |n| doc.node(*n).children.last().copied());
    last.last().unwrap_or(node)
}

/// The groups nearest to the buttons, with the element that holds both. `theirs` is what belongs
/// to another control.
fn find(doc: &Doc, c: &Control, theirs: &dyn Fn(NodeId) -> bool) -> Option<Found> {
    let mut below = c.buttons;
    for (up, scope) in doc.ancestors(c.buttons).take(LEVELS).enumerate() {
        if matches!(doc.node(scope).tag.as_str(), "main" | "body" | "html") || theirs(scope) {
            return None;
        }
        let mut groups: Vec<Group> = Vec::new();
        let mut open = vec![(scope, up + 2)];
        while let Some((at, steps)) = open.pop() {
            // Everything beside the branch that holds the buttons.
            let mut kids: Vec<NodeId> = doc
                .element_children(at)
                .filter(|k| *k != below && !theirs(*k))
                .filter(|k| !NOT_CONTENT.contains(&doc.node(*k).tag.as_str()))
                .collect();
            for (nodes, by) in groups_among(doc, &kids, &c.keys, c.selected) {
                // What is inside the content belongs to it.
                kids.retain(|k| !nodes.contains(k));
                let (first, last) = (nodes[0], end(doc, nodes[nodes.len() - 1]));
                let distance = match first > c.buttons {
                    true => (steps, false, first - c.buttons),
                    false => (steps, true, c.buttons - last),
                };
                groups.push(Group {
                    nodes,
                    by,
                    distance,
                });
            }
            let inside = kids.into_iter().rev().filter(|k| !is_control(doc, *k));
            open.extend(inside.map(|k| (k, steps + 1)));
        }
        // A heading in between starts something else, unless it is switched as well.
        let switched: BTreeSet<NodeId> = groups
            .iter()
            .flat_map(|g| g.nodes.iter().copied())
            .collect();
        groups.retain(|g| {
            let between = match g.distance.1 {
                false => end(doc, c.buttons) + 1..g.nodes[0],
                true => end(doc, g.nodes[g.nodes.len() - 1]) + 1..c.buttons,
            };
            !between.into_iter().any(|n| {
                doc.node(n).role() == Some("heading")
                    && !doc.is_ancestor(n, c.buttons)
                    && !std::iter::once(n)
                        .chain(doc.ancestors(n))
                        .any(|a| switched.contains(&a))
            })
        });
        if !groups.is_empty() {
            return Some(Found { scope, groups });
        }
        if is_section(doc, scope) {
            return None;
        }
        below = scope;
    }
    None
}

/// Why the found content cannot be rendered by this control's component.
fn conflict(doc: &Doc, matches: &[Match], c: &Control, found: &Linked) -> Option<String> {
    // Is `inner` a component inside `outer` that takes the buttons or a piece of the content?
    let splits = |inner: NodeId, outer: &Linked, buttons: NodeId| {
        doc.is_ancestor(outer.scope, inner)
            && std::iter::once(buttons)
                .chain(outer.groups.iter().flatten().copied())
                .any(|n| n == inner || doc.is_ancestor(inner, n))
    };
    for (_, other) in matches.iter().enumerate().filter(|(i, _)| *i != c.at) {
        if let (Some(theirs), Some((node, ..))) = (&other.linked, buttons(other))
            && (theirs.scope == found.scope
                || splits(theirs.scope, found, c.buttons)
                || splits(found.scope, theirs, node))
        {
            return Some(format!(
                "the component of the {:?} at node {} already holds a part of it",
                other.primitive, other.root
            ));
        }
        // These take props from the page, so only the page can call them.
        if matches!(
            other.primitive,
            Primitive::Dialog | Primitive::AlertDialog | Primitive::NavigationMenu
        ) && std::iter::once(other.root)
            .chain(other.parts.iter().map(|p| p.node))
            .any(|n| doc.is_ancestor(found.scope, n))
        {
            return Some(format!(
                "the element that holds both (node {}) also holds the {:?} at node {}, which the page has to place",
                found.scope, other.primitive, other.root
            ));
        }
    }
    None
}

/// Find what tabs without panels and single-choice toggles switch, for every match of the page.
pub fn link(doc: &Doc, matches: &mut [Match]) {
    let controls: Vec<Control> = matches
        .iter()
        .enumerate()
        .filter_map(|(at, m)| control(doc, at, m))
        .collect();
    // Which controls a node belongs to.
    let mut owners: BTreeMap<NodeId, BTreeSet<usize>> = BTreeMap::new();
    let rebuilt = |m: &&Match| m.primitive != Primitive::Button;
    for (at, m) in matches.iter().enumerate().filter(|(_, m)| rebuilt(m)) {
        for node in std::iter::once(m.root).chain(m.parts.iter().map(|p| p.node)) {
            owners.entry(node).or_default().insert(at);
        }
    }
    let look = |c: &Control, owners: &BTreeMap<NodeId, BTreeSet<usize>>| {
        let theirs = |n: NodeId| {
            let owners = owners.get(&n);
            owners.is_some_and(|o| o.iter().any(|at| *at != c.at))
        };
        find(doc, c, &theirs)
    };
    let mut found: Vec<Option<Found>> = controls.iter().map(|c| look(c, &owners)).collect();
    // The nearest first: what one control switches is out of reach for the others.
    let nearest = |f: &Found| f.groups.iter().map(|g| g.distance).min();
    while let Some((_, i)) = found
        .iter()
        .enumerate()
        .filter_map(|(i, f)| Some((nearest(f.as_ref()?)?, i)))
        .min()
    {
        let Some(mut mine) = found[i].take() else {
            break;
        };
        // Of its groups it leaves the ones that are nearer to another control.
        mine.groups.retain(|g| {
            !found
                .iter()
                .flatten()
                .flat_map(|f| &f.groups)
                .any(|o| o.distance < g.distance && o.nodes.iter().any(|n| g.nodes.contains(n)))
        });
        let (c, by) = (&controls[i], mine.groups[0].by);
        let linked = Linked {
            scope: mine.scope,
            groups: mine.groups.into_iter().map(|g| g.nodes).collect(),
        };
        let what = format!(
            "{} group(s) of {} like elements under node {}, all but number {} hidden by {by}",
            linked.groups.len(),
            c.keys.len(),
            linked.scope,
            c.selected + 1
        );
        let refused = conflict(doc, matches, c, &linked);
        let m = &mut matches[c.at];
        if let Some(why) = refused {
            m.gaps.push(format!(
                "what these buttons switch was found by position ({what}) and is not linked: {why}"
            ));
            continue;
        }
        m.gaps.retain(|g| !g.contains(super::bind::UNLINKED));
        m.gaps.push(format!(
            "what each button shows is linked by position ({what}); no ARIA ties the two together"
        ));
        m.evidence.push(Evidence {
            rule: "linked-content.position".into(),
            source: EvidenceSource::Structure,
            detail: what,
            node: Some(linked.scope),
            weight: 0.0,
        });
        let taken: BTreeSet<NodeId> = linked.groups.iter().flatten().copied().collect();
        for node in &taken {
            owners.entry(*node).or_default().insert(c.at);
        }
        m.linked = Some(linked);
        for (c, f) in controls.iter().zip(&mut found) {
            let lost = |f: &Found| {
                f.groups
                    .iter()
                    .any(|g| g.nodes.iter().any(|n| taken.contains(n)))
            };
            if f.as_ref().is_some_and(lost) {
                *f = look(c, &owners);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::patterns::recognize;

    /// What each tab set and toggle group switches, in page order.
    fn all(html: &str) -> Vec<Option<Vec<Vec<String>>>> {
        let doc = Doc::from_html(html);
        let r = recognize(&doc, &[]);
        let switching = |m: &&Match| buttons(m).is_some();
        let mut matches: Vec<&Match> = r.matches.iter().filter(switching).collect();
        matches.sort_by_key(|m| m.root);
        matches
            .iter()
            .map(|m| {
                let text = |g: &Vec<NodeId>| {
                    g.iter()
                        .map(|n| doc.text_content(*n, 40))
                        .collect::<Vec<_>>()
                };
                m.linked
                    .as_ref()
                    .map(|l| l.groups.iter().map(text).collect())
            })
            .collect()
    }

    fn linked(html: &str) -> Option<Vec<Vec<String>>> {
        all(html).remove(0)
    }

    /// The texts that show nothing are the hidden ones.
    fn shows(groups: &[&[&str]]) -> Option<Vec<Vec<String>>> {
        let own = |g: &&[&str]| g.iter().map(|t| (*t).to_owned()).collect();
        Some(groups.iter().map(own).collect())
    }

    fn toggles(label: &str, first: &str, second: &str) -> String {
        format!(
            r#"<div role="group" aria-label="{label}"><button aria-pressed="true">{first}</button><button aria-pressed="false">{second}</button></div>"#
        )
    }

    const TABS: &str = r#"<div role="tablist" class="tabs"><button role="tab" aria-selected="false">One</button><button role="tab" aria-selected="true">Two</button><button role="tab" aria-selected="false">Three</button></div>"#;

    #[test]
    fn a_group_with_the_selected_place_shown_is_the_content() {
        let html = format!(
            r#"<section class="docs">{TABS}<div class="body"><i class="line"></i><div class="pane" hidden>a</div><div class="pane pane--active">b</div><div class="pane" hidden>c</div></div></section>"#
        );
        assert_eq!(
            linked(&html),
            Some(vec![vec!["".into(), "b".into(), "".into()]])
        );
    }

    #[test]
    fn content_beside_the_buttons_and_a_second_group_are_both_found() {
        let html = format!(
            r#"<section class="docs">{TABS}<p class="t" inert>1</p><p class="t">2</p><p class="t" inert>3</p><ul><li inert>x</li><li>y</li><li inert>z</li></ul></section>"#
        );
        assert_eq!(
            linked(&html),
            Some(vec![
                vec!["1".into(), "2".into(), "3".into()],
                vec!["x".into(), "y".into(), "z".into()]
            ])
        );
    }

    #[test]
    fn the_wrong_place_another_number_and_unlike_siblings_are_not_content() {
        for body in [
            // The first is shown, the second is selected.
            r#"<div class="pane">a</div><div class="pane" hidden>b</div><div class="pane" hidden>c</div>"#,
            // Four of them.
            r#"<div class="pane" hidden>a</div><div class="pane">b</div><div class="pane" hidden>c</div><div class="pane" hidden>d</div>"#,
            // Different things that happen to be three.
            r#"<div class="banner" hidden>a</div><div class="card">b</div><p hidden>c</p>"#,
            // Nothing hidden.
            r#"<div class="pane">a</div><div class="pane pane--active">b</div><div class="pane">c</div>"#,
        ] {
            assert_eq!(linked(&format!("<section>{TABS}{body}</section>")), None);
        }
    }

    #[test]
    fn two_variants_for_two_screens_are_not_the_content_of_two_buttons() {
        let pair = |a: &str, b: &str| {
            linked(&format!(
                r#"<div class="box"><div class="view"><button type="button" aria-pressed="true">Grid</button><button type="button" aria-pressed="false">List</button></div><div class="{a}">a</div><div class="{b}" hidden>b</div></div>"#
            ))
        };
        assert_eq!(pair("nav-desktop", "nav-mobile"), None);
        assert_eq!(pair("hidden md:block", "md:hidden"), None);
        assert_eq!(pair("hero", "footer"), None);
        // Named after the buttons, or alike.
        assert!(pair("view-grid", "view-list").is_some());
        assert!(pair("results", "results").is_some());
    }

    #[test]
    fn content_far_away_or_owned_by_another_control_is_left_alone() {
        let far = format!(
            "<main><div><div><div><div><div>{TABS}</div></div></div></div></div><p inert>1</p><p>2</p><p inert>3</p></main>"
        );
        assert_eq!(linked(&far), None);
        // The three elements are the items of an accordion.
        let owned = format!(
            r#"<section>{TABS}<div class="faq"><div class="row" inert><button aria-expanded="false" aria-controls="p1">a</button><div id="p1">a</div></div><div class="row"><button aria-expanded="false" aria-controls="p2">b</button><div id="p2">b</div></div><div class="row" inert><button aria-expanded="false" aria-controls="p3">c</button><div id="p3">c</div></div></div></section>"#
        );
        assert_eq!(linked(&owned), None);
    }
    #[test]
    fn everything_that_changes_together_under_one_parent_is_found() {
        let period = toggles("Billing", "Monthly", "Yearly");
        let pair = |class: &str, a: &str, b: &str| {
            format!(r#"<p class="{class}">{a}</p><p class="{class}" hidden>{b}</p>"#)
        };
        let two = pair("price", "$10", "$96") + &pair("note", "a month", "a year");
        assert_eq!(
            linked(&format!("<section>{period}{two}</section>")),
            shows(&[&["$10", ""], &["a month", ""]])
        );
        // The prices of two plans are four of a kind.
        let plans = pair("price", "$10", "$96") + &pair("price", "$20", "$196");
        assert_eq!(
            linked(&format!("<section>{period}{plans}</section>")),
            shows(&[&["$10", ""], &["$20", ""]])
        );
    }

    #[test]
    fn the_nearest_control_gets_the_content() {
        let (theme, view) = (
            toggles("Theme", "Light", "Dark"),
            toggles("View", "Grid", "List"),
        );
        let results = r#"<div class="results">a</div><div class="results" hidden>b</div>"#;
        assert_eq!(
            all(&format!(
                "<section>{theme}<div class=\"view\">{view}{results}</div></section>"
            )),
            [None, shows(&[&["a", ""]])]
        );
        // Side by side, the content that follows a control is its own.
        let other = r#"<ul><li>x</li><li hidden>y</li></ul>"#;
        assert_eq!(
            all(&format!(
                "<section><div>{theme}{other}</div><div>{view}{results}</div></section>"
            )),
            [shows(&[&["x", ""]]), shows(&[&["a", ""]])]
        );
    }

    #[test]
    fn other_controls_and_other_sections_are_not_searched() {
        // The label of a copy button changes too.
        let copy = r#"<button><span class="icon">Copy</span><span class="icon" hidden>Copied</span></button>"#;
        let period = toggles("Install", "npm", "bun");
        let code = r#"<pre class="code">npm i</pre><pre class="code" hidden>bun add</pre>"#;
        assert_eq!(
            linked(&format!(
                "<div class=\"install\"><div>{period}{copy}</div>{code}</div>"
            )),
            shows(&[&["npm i", ""]])
        );
        // Another section, or the same one after another heading.
        let quotes =
            r#"<h2>Quotes</h2><blockquote>a</blockquote><blockquote hidden>b</blockquote>"#;
        for page in [
            format!("<div><section>{period}</section><section>{quotes}</section></div>"),
            format!("<div><div>{period}</div><div>{quotes}</div></div>"),
            format!("<div><header>{period}</header><div>{code}</div></div>"),
        ] {
            assert_eq!(linked(&page), None, "{page}");
        }
        // The panels of real tabs beside it have an owner.
        let tabs = r#"<div><div role="tablist"><button role="tab" id="t1" aria-controls="p1" aria-selected="true">Web</button><button role="tab" id="t2" aria-controls="p2" aria-selected="false">Mobile</button></div><div role="tabpanel" id="p1" class="spec">1</div><div role="tabpanel" id="p2" class="spec" hidden>2</div></div>"#;
        let prices = r#"<p class="price">$10</p><p class="price" hidden>$96</p>"#;
        assert_eq!(
            all(&format!("<section>{period}{prices}{tabs}</section>")),
            [shows(&[&["$10", ""]]), None]
        );
    }

    #[test]
    fn buttons_and_content_in_different_components_are_not_linked() {
        let view = toggles("View", "Grid", "List");
        let results = r#"<div class="results">a</div><div class="results" hidden>b</div>"#;
        let filters = |inside: &str| {
            format!(
                r#"<div class="filters"><button aria-expanded="true" aria-controls="f">Filters</button><div id="f"><div>{inside}</div></div></div>"#
            )
        };
        for page in [
            format!("<section>{}{results}</section>", filters(&view)),
            format!("<section>{view}{}</section>", filters(results)),
        ] {
            assert_eq!(linked(&page), None, "{page}");
        }
        // Both inside the same one.
        assert_eq!(
            linked(&filters(&format!("{view}{results}"))),
            shows(&[&["a", ""]])
        );
    }
}
