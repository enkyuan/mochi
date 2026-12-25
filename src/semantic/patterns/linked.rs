//! Content that tabs or toggles switch although no ARIA says so.
//!
//! `role=tab` without a `tabpanel`, and any row of `aria-pressed` buttons, leaves open what the
//! buttons show. The capture often holds it all the same: near the buttons sits a group of like
//! siblings, one per button and in the same order, all hidden but the one at the selected
//! button's place. [`link`] looks for such groups once every control of the page is bound.
//!
//! Position is the only tie, so a group counts only when nothing else explains it: as many
//! siblings as buttons, one tag, the same classes apart from words of state, and exactly the
//! right one shown.
use super::{Evidence, EvidenceSource, Match, Primitive};
use crate::semantic::components::words;
use crate::semantic::ir::{Doc, NodeId};
use crate::semantic::tokens::styles::switches::says_state;
use serde::Serialize;
use std::collections::BTreeSet;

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

/// The group among `kids` that the control switches, with what hides the others.
fn group(
    doc: &Doc,
    kids: &[NodeId],
    keys: &[Option<String>],
    selected: usize,
) -> Option<(Vec<NodeId>, &'static str)> {
    let mut alike: Vec<Vec<NodeId>> = Vec::new();
    for &k in kids {
        let like =
            |o: NodeId| doc.node(o).tag == doc.node(k).tag && identity(doc, o) == identity(doc, k);
        match alike.iter_mut().find(|g| like(g[0])) {
            Some(g) => g.push(k),
            None => alike.push(vec![k]),
        }
    }
    let found = alike
        .into_iter()
        .filter(|g| g.len() == keys.len())
        .find_map(|g| singled_out(doc, &g, selected).map(|by| (g, by)));
    found.or_else(|| {
        let one_tag = kids.len() == keys.len()
            && kids
                .iter()
                .all(|k| doc.node(*k).tag == doc.node(kids[0]).tag);
        (one_tag && named_apart(doc, kids, keys))
            .then(|| singled_out(doc, kids, selected).map(|by| (kids.to_vec(), by)))
            .flatten()
    })
}

/// The groups nearest to the buttons, with the element that holds both.
fn find(
    doc: &Doc,
    buttons: NodeId,
    keys: &[Option<String>],
    selected: usize,
) -> Option<(Linked, &'static str)> {
    let mut below = buttons;
    for scope in doc.ancestors(buttons).take(LEVELS) {
        if matches!(doc.node(scope).tag.as_str(), "main" | "body" | "html") {
            return None;
        }
        let mut groups = Vec::new();
        let mut by = None;
        let mut open = vec![scope];
        while let Some(at) = open.pop() {
            // Everything beside the branch that holds the buttons.
            let mut kids: Vec<NodeId> = doc
                .element_children(at)
                .filter(|k| *k != below)
                .filter(|k| {
                    !matches!(
                        doc.node(*k).tag.as_str(),
                        "svg" | "script" | "style" | "template" | "noscript" | "iframe"
                    )
                })
                .collect();
            if let Some((found, how)) = group(doc, &kids, keys, selected) {
                // What is inside the content belongs to it.
                kids.retain(|k| !found.contains(k));
                by.get_or_insert(how);
                groups.push(found);
            }
            open.extend(kids.into_iter().rev());
        }
        if let Some(by) = by {
            return Some((Linked { scope, groups }, by));
        }
        below = scope;
    }
    None
}

/// Why the found content cannot be rendered by this control's component.
fn conflict(doc: &Doc, matches: &[Match], at: usize, found: &Linked) -> Option<String> {
    let mine: Vec<NodeId> = std::iter::once(found.scope)
        .chain(found.groups.iter().flatten().copied())
        .collect();
    for (_, other) in matches.iter().enumerate().filter(|(i, _)| *i != at) {
        let theirs: Vec<NodeId> =
            std::iter::once(other.root)
                .chain(other.parts.iter().map(|p| p.node))
                .chain(other.linked.iter().flat_map(|l| {
                    std::iter::once(l.scope).chain(l.groups.iter().flatten().copied())
                }))
                .collect();
        if let Some(n) = mine.iter().find(|n| theirs.contains(n)) {
            return Some(format!(
                "node {n} already belongs to the {:?} at node {}",
                other.primitive, other.root
            ));
        }
        // These take props from the page, so only the page can call them.
        if matches!(
            other.primitive,
            Primitive::Dialog | Primitive::AlertDialog | Primitive::NavigationMenu
        ) && theirs.iter().any(|n| doc.is_ancestor(found.scope, *n))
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
    for at in 0..matches.len() {
        let m = &matches[at];
        let (buttons, member, state) = match m.primitive {
            Primitive::Tabs if !m.parts.iter().any(|p| p.part == "Panel") => {
                ("List", "Tab", "aria-selected")
            }
            Primitive::ToggleGroup if m.props.get("multiple").is_none_or(|v| v != "true") => {
                ("", "Toggle", "aria-pressed")
            }
            _ => continue,
        };
        let Some(buttons) = m.parts.iter().find(|p| p.part == buttons).map(|p| p.node) else {
            continue;
        };
        let members: Vec<_> = m.parts.iter().filter(|p| p.part == member).collect();
        let on: Vec<usize> = members
            .iter()
            .enumerate()
            .filter(|(_, p)| doc.node(p.node).aria_bool(state) == Some(true))
            .map(|(i, _)| i)
            .collect();
        let &[selected] = on.as_slice() else {
            continue;
        };
        if members.len() < 2 {
            continue;
        }
        let keys: Vec<Option<String>> = members.iter().map(|p| p.key.clone()).collect();
        let Some((found, by)) = find(doc, buttons, &keys, selected) else {
            continue;
        };
        let what = format!(
            "{} group(s) of {} like elements under node {}, all but number {} hidden by {by}",
            found.groups.len(),
            keys.len(),
            found.scope,
            selected + 1
        );
        let refused = conflict(doc, matches, at, &found);
        let m = &mut matches[at];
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
            node: Some(found.scope),
            weight: 0.0,
        });
        m.linked = Some(found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::patterns::recognize;

    fn linked(html: &str) -> Option<Vec<Vec<String>>> {
        let doc = Doc::from_html(html);
        let r = recognize(&doc, &[]);
        let m = r
            .matches
            .iter()
            .find(|m| matches!(m.primitive, Primitive::Tabs | Primitive::ToggleGroup))
            .unwrap();
        m.linked.as_ref().map(|l| {
            l.groups
                .iter()
                .map(|g| g.iter().map(|n| doc.text_content(*n, 40)).collect())
                .collect()
        })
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
}
