//! Candidate generation, scoring against the rule table, claiming, and the
//! inventory of controls no rule accepted.
use super::rules::{Candidate, Check, CheckKind, Ctx, RootSel, Rule, eval};
use super::{Evidence, Primitive, Recognition, Unrecognized, bind, linked, recorded, turns};
use crate::semantic::ir::{Doc, NodeId, is_interactive_role};
use crate::semantic::js::JsFacts;
use crate::semantic::patterns::{Links, RULES};
use std::collections::{BTreeMap, BTreeSet};

/// Roles owned by a container role (members of the candidate).
fn member_roles(root_role: &str) -> &'static [&'static str] {
    match root_role {
        "tablist" => &["tab"],
        "menu" | "menubar" => &["menuitem", "menuitemcheckbox", "menuitemradio"],
        "radiogroup" => &["radio"],
        _ => &[],
    }
}

/// Descendants with one of `roles` whose nearest ancestor with `owner_role` is `root`.
fn owned(doc: &Doc, root: NodeId, owner_role: &str, roles: &[&str]) -> Vec<NodeId> {
    doc.descendants(root)
        .into_iter()
        .filter(|d| doc.node(*d).role().is_some_and(|r| roles.contains(&r)))
        .filter(|d| {
            doc.ancestors(*d)
                .find(|a| doc.node(*a).role() == Some(owner_role))
                == Some(root)
        })
        .chain(
            doc.node(root)
                .id_refs("aria-owns")
                .into_iter()
                .filter_map(|r| doc.resolve(r))
                .filter(|d| doc.node(*d).role().is_some_and(|r| roles.contains(&r))),
        )
        .collect()
}

/// The panel of a disclosure trigger: what operating it was seen to show, `aria-controls` (not
/// an ancestor), a region that names the trigger via `aria-labelledby`, else the adjacent
/// sibling of the trigger (or of its heading wrapper).
fn disclosure_panel(doc: &Doc, trigger: NodeId) -> Option<(NodeId, &'static str)> {
    if let Some(p) = recorded::opens(doc, trigger) {
        return Some((p, "recorded"));
    }
    let named = named_panel(doc, trigger);
    named.filter(|(panel, _)| !recorded::leaves_alone(doc, trigger, *panel))
}

/// The panel that the page itself says belongs to a trigger, by an attribute or by its place.
fn named_panel(doc: &Doc, trigger: NodeId) -> Option<(NodeId, &'static str)> {
    if let Some(p) = doc
        .controlled(trigger)
        .into_iter()
        .find(|p| !doc.is_ancestor(*p, trigger) && *p != trigger)
    {
        return Some((p, "aria-controls"));
    }
    if let Some(id) = doc.node(trigger).attr("id")
        && let Some(p) = doc.nodes.iter().find(|n| {
            n.is_element() && n.id_refs("aria-labelledby").contains(&id) && n.id != trigger
        })
    {
        return Some((p.id, "labelledby"));
    }
    // Adjacent sibling of the trigger, or of its heading wrapper when the heading
    // holds only the trigger.
    let mut anchor = trigger;
    if let Some(parent) = doc.node(trigger).parent {
        let heading = matches!(doc.node(parent).role(), Some("heading"));
        let only_child = doc.element_children(parent).count() == 1;
        if heading && only_child {
            anchor = parent;
        }
    }
    let parent = doc.node(anchor).parent?;
    let siblings: Vec<NodeId> = doc.element_children(parent).collect();
    let pos = siblings.iter().position(|s| *s == anchor)?;
    let next = *siblings.get(pos + 1)?;
    // The sibling must not itself be a trigger of another disclosure.
    (doc.node(next).aria_bool("aria-expanded").is_none()).then_some((next, "adjacent-sibling"))
}

fn is_popup_trigger(doc: &Doc, n: NodeId) -> bool {
    let haspopup = doc.node(n).attr("aria-haspopup");
    haspopup.is_some_and(|v| v != "false") && !recorded::by_the_browser(doc, n)
}

/// Item wrapper of a disclosure: lowest ancestor holding both trigger and panel.
fn item_of(doc: &Doc, trigger: NodeId, panel: NodeId) -> Option<NodeId> {
    doc.lowest_common_ancestor(&[trigger, panel])
}

/// One question with its answer.
#[derive(Clone, Copy)]
struct Item {
    trigger: NodeId,
    panel: NodeId,
    via: &'static str,
    /// The lowest element around both.
    root: NodeId,
}

fn disclosures(doc: &Doc, claimed: &BTreeSet<NodeId>) -> Vec<Item> {
    let of = |trigger: NodeId, (panel, via): (NodeId, &'static str)| {
        let root = item_of(doc, trigger, panel)?;
        // The whole page belongs to no control.
        let page = matches!(doc.node(root).tag.as_str(), "html" | "body");
        Some(Item {
            trigger,
            panel,
            via,
            root: if page { trigger } else { root },
        })
    };
    let can = |n: NodeId| {
        let role = doc.node(n).role();
        !claimed.contains(&n)
            && !is_popup_trigger(doc, n)
            && !recorded::by_the_browser(doc, n)
            && !matches!(role, Some("combobox" | "tab" | "treeitem" | "row"))
    };
    let elements = doc.nodes.iter().filter(|n| n.is_element() && can(n.id));
    // One that was seen to show something needs no ARIA to say so.
    let told = |n: NodeId| {
        let says = doc.node(n).aria_bool("aria-expanded").is_some();
        says || recorded::opens(doc, n).is_some()
    };
    let items = elements.clone().filter(|n| told(n.id));
    let items = items.filter_map(|n| of(n.id, disclosure_panel(doc, n.id)?));
    let mut items: Vec<Item> = items.collect();
    // Nor does one whose answer is out while those of the others like it are not.
    let seen = items.iter().filter(|i| i.via == "recorded");
    let seen: Vec<(NodeId, NodeId)> = seen.map(|i| (i.trigger, i.panel)).collect();
    if !seen.is_empty() {
        let rest = elements.filter(|n| n.role() == Some("button") && !told(n.id));
        let out = rest.filter_map(|n| {
            let panel = turns::shown_at_rest(doc, n.id, &seen)?;
            of(n.id, (panel, "recorded"))
        });
        items.extend(out.collect::<Vec<Item>>());
        items.sort_by_key(|i| i.trigger);
    }
    items
}

/// More nodes than this around a trigger and its panel are the page, not an item.
const MAX_ITEM: usize = 400;

/// Which children of an element a question and its answer in it are, from the first to after the
/// last; an answer that is only there while it is out may stand behind the last one.
pub fn places_in(
    doc: &Doc,
    list: NodeId,
    trigger: NodeId,
    panel: NodeId,
) -> Option<(usize, usize)> {
    let children = &doc.node(list).children;
    let place = |node: NodeId| {
        let top = std::iter::once(node).chain(doc.ancestors(node));
        let top = top.take_while(|n| *n != list).last()?;
        children.iter().position(|c| *c == top)
    };
    let from = place(trigger)?;
    let to = place(panel).map(|at| at + 1).or_else(|| {
        let state = &doc.states()[doc.added_by(panel)?];
        let added = state.added.iter().find(|a| a.node == panel)?;
        let mut next = added.before;
        while let Some(more) = state.added.iter().find(|a| Some(a.node) == next) {
            next = more.before;
        }
        next.map_or(Some(children.len()), place)
    })?;
    (from < to).then_some((from, to))
}

/// Do questions and answers stand in one element, one pair after the other?
fn take_turns(doc: &Doc, list: NodeId, items: &[Item]) -> bool {
    // A table holds rows and nothing around them.
    if matches!(
        doc.node(list).tag.as_str(),
        "table" | "thead" | "tbody" | "tfoot" | "tr"
    ) {
        return false;
    }
    let mut end = 0;
    items.iter().all(|i| {
        let Some((from, to)) = places_in(doc, list, i.trigger, i.panel) else {
            return false;
        };
        let after = from >= end;
        end = to;
        let children = &doc.node(list).children[from..to];
        let size: usize = children.iter().map(|c| doc.descendants(*c).len() + 1).sum();
        after && size <= MAX_ITEM
    })
}

fn disclosure_candidates(doc: &Doc, claimed: &BTreeSet<NodeId>) -> Vec<Candidate> {
    let candidate = |root: NodeId, items: &[Item]| Candidate {
        root,
        members: items.iter().map(|i| i.trigger).collect(),
        panels: items.iter().map(|i| Some(i.panel)).collect(),
        panel_via: items.iter().map(|i| i.via).collect(),
        keys: Vec::new(),
    };
    let mut out = Vec::new();
    let mut by_root: BTreeMap<NodeId, Vec<Item>> = BTreeMap::new();
    for item in disclosures(doc, claimed) {
        by_root.entry(item.root).or_default().push(item);
    }
    // Items sharing a parent form a group; a lone item is a collapsible.
    let mut groups: BTreeMap<NodeId, Vec<Item>> = BTreeMap::new();
    for (root, items) in by_root {
        let [item] = items[..] else {
            // Several in one element: an accordion whose items are no elements. In another
            // order no component has them all, and each stays a button of its own.
            if take_turns(doc, root, &items) {
                out.push(candidate(root, &items));
            }
            continue;
        };
        // An item must stay small: a remote panel makes the element around both the page, or the
        // trigger is all that is known of it.
        let remote = root == item.trigger || doc.descendants(root).len() > MAX_ITEM;
        let key = match remote {
            true => item.trigger,
            false => doc.node(root).parent.unwrap_or(root),
        };
        groups.entry(key).or_default().push(item);
    }
    for (parent, items) in groups {
        out.push(match items[..] {
            // Its root is the item itself, not the shared parent; far from its panel only the
            // trigger is left for that.
            [one] if parent == one.trigger => candidate(one.trigger, &items),
            [one] => candidate(one.root, &items),
            _ => candidate(parent, &items),
        });
    }
    out.sort_by_key(|c| c.root);
    out
}

fn candidates(rule: &Rule, cx: &Ctx<'_>, claimed: &BTreeSet<NodeId>) -> Vec<Candidate> {
    let doc = cx.doc;
    let free = |n: NodeId| !claimed.contains(&n);
    match rule.root {
        RootSel::Role(roles) => doc
            .nodes
            .iter()
            .filter(|n| {
                n.is_element() && n.role().is_some_and(|r| roles.contains(&r)) && free(n.id)
            })
            .filter(|n| !recorded::is_opened_by_the_browser(doc, n.id))
            .map(|n| Candidate {
                root: n.id,
                members: owned(
                    doc,
                    n.id,
                    n.role().unwrap(),
                    member_roles(n.role().unwrap()),
                )
                .into_iter()
                .filter(|m| free(*m))
                .collect(),
                ..Default::default()
            })
            .collect(),
        RootSel::Disclosure => disclosure_candidates(doc, claimed),
        RootSel::PressedGroup => {
            let mut by_parent: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
            for n in &doc.nodes {
                if n.is_element()
                    && free(n.id)
                    && n.aria_bool("aria-pressed").is_some()
                    && n.role() == Some("button")
                    && let Some(p) = n.parent
                {
                    by_parent.entry(p).or_default().push(n.id);
                }
            }
            by_parent
                .into_iter()
                .map(|(root, members)| Candidate {
                    root,
                    members,
                    ..Default::default()
                })
                .collect()
        }
        RootSel::PopupTrigger => {
            let triggers: Vec<NodeId> = doc
                .nodes
                .iter()
                .filter(|n| n.is_element() && free(n.id) && is_popup_trigger(doc, n.id))
                .map(|n| n.id)
                .collect();
            if rule.primitive == Primitive::NavigationMenu {
                let mut by_nav: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
                for t in triggers {
                    if let Some(nav) = doc
                        .ancestors(t)
                        .find(|a| doc.node(*a).role() == Some("navigation"))
                    {
                        by_nav.entry(nav).or_default().push(t);
                    }
                }
                by_nav
                    .into_iter()
                    .map(|(root, members)| Candidate {
                        root,
                        members,
                        ..Default::default()
                    })
                    .collect()
            } else {
                triggers
                    .into_iter()
                    .map(|t| Candidate {
                        root: t,
                        members: vec![t],
                        ..Default::default()
                    })
                    .collect()
            }
        }
        RootSel::RadioNames => {
            let mut by_name: BTreeMap<String, Vec<NodeId>> = BTreeMap::new();
            for n in &doc.nodes {
                if n.is_element()
                    && free(n.id)
                    && n.tag == "input"
                    && n.attr("type") == Some("radio")
                    && let Some(name) = n.attr("name")
                {
                    by_name.entry(name.to_owned()).or_default().push(n.id);
                }
            }
            by_name
                .into_values()
                .filter_map(|members| {
                    let root = doc.lowest_common_ancestor(&members)?;
                    Some(Candidate {
                        root,
                        members,
                        ..Default::default()
                    })
                })
                .collect()
        }
        RootSel::FormField => doc
            .nodes
            .iter()
            .filter(|n| {
                n.is_element()
                    && free(n.id)
                    && match n.tag.as_str() {
                        "input" => !matches!(
                            n.attr("type").unwrap_or("text"),
                            "hidden"
                                | "checkbox"
                                | "radio"
                                | "button"
                                | "submit"
                                | "reset"
                                | "image"
                        ),
                        "textarea" | "select" => true,
                        _ => false,
                    }
            })
            .map(|n| Candidate {
                root: n.id,
                ..Default::default()
            })
            .collect(),
        RootSel::HoverMenu => {
            use crate::semantic::js::{Ex, Lit, StateEffect};
            let mut groups: BTreeMap<(usize, usize), Vec<(NodeId, String)>> = BTreeMap::new();
            for (node, l) in cx.links.all() {
                if claimed.contains(&node) {
                    continue;
                }
                let site = &cx.js[l.file].sites[l.site];
                for h in site.handlers.iter().filter(|h| h.event == "onMouseEnter") {
                    for e in &h.effects {
                        if let StateEffect::Set {
                            state,
                            value: Ex::Lit { value: Lit::Str(k) },
                        } = e
                        {
                            groups
                                .entry((l.file, *state))
                                .or_default()
                                .push((node, k.clone()));
                        }
                    }
                }
            }
            groups
                .into_values()
                .filter_map(|mut v| {
                    v.sort();
                    v.dedup_by_key(|(n, _)| *n);
                    let keys: std::collections::BTreeSet<&String> =
                        v.iter().map(|(_, k)| k).collect();
                    if keys.len() != v.len() {
                        return None;
                    }
                    let members: Vec<NodeId> = v.iter().map(|(n, _)| *n).collect();
                    let root = doc.lowest_common_ancestor(&members)?;
                    Some(Candidate {
                        root,
                        members,
                        keys: v.into_iter().map(|(_, k)| k).collect(),
                        ..Default::default()
                    })
                })
                .collect()
        }
        RootSel::ButtonLike => doc
            .nodes
            .iter()
            .filter(|n| n.is_element() && free(n.id) && n.role() == Some("button"))
            .map(|n| Candidate {
                root: n.id,
                ..Default::default()
            })
            .collect(),
    }
}

/// Score a candidate: `None` when a required check fails or a contra check vetoes.
fn score(rule: &Rule, cx: &Ctx<'_>, cand: &Candidate) -> (Option<f32>, Vec<Evidence>, Vec<String>) {
    let mut evidence = Vec::new();
    let mut missing = Vec::new();
    let mut sup_total = 0.0f32;
    let mut net = 0.0f32;
    let mut vetoed = false;
    let mut required_ok = true;
    for Check {
        name,
        kind,
        weight,
        pred,
    } in rule.checks
    {
        let hit = eval(*pred, cx, cand);
        match (kind, hit) {
            (CheckKind::Required, Some((source, detail))) => evidence.push(Evidence {
                rule: format!("{}: {name}", rule.id),
                source,
                detail,
                node: Some(cand.root),
                weight: 0.0,
            }),
            (CheckKind::Required, None) => {
                required_ok = false;
                missing.push(format!("required check failed: {name}"));
            }
            (CheckKind::Supporting, hit) => {
                sup_total += weight;
                match hit {
                    Some((source, detail)) => {
                        net += weight;
                        evidence.push(Evidence {
                            rule: format!("{}: {name}", rule.id),
                            source,
                            detail,
                            node: Some(cand.root),
                            weight: *weight,
                        });
                    }
                    None => missing.push(format!("no evidence for: {name}")),
                }
            }
            (CheckKind::Contra, Some((source, detail))) => {
                if *weight >= 1.0 {
                    vetoed = true;
                    missing.push(format!("vetoed by: {name}"));
                }
                net -= weight;
                evidence.push(Evidence {
                    rule: format!("{}: {name}", rule.id),
                    source,
                    detail,
                    node: Some(cand.root),
                    weight: -*weight,
                });
            }
            (CheckKind::Contra, None) => {}
        }
    }
    if !required_ok || vetoed {
        return (None, evidence, missing);
    }
    let conf = if sup_total > 0.0 {
        0.5 + 0.5 * (net / sup_total)
    } else {
        0.5
    };
    (Some(conf.clamp(0.0, 1.0)), evidence, missing)
}

pub fn recognize(doc: &Doc, js: &[JsFacts]) -> Recognition {
    let links = Links::build(doc, js);
    let cx = Ctx {
        doc,
        js,
        links: &links,
    };
    // Nobody operates what only speaks for another control.
    let all = doc.nodes.iter().filter(|n| n.is_element());
    let mut claimed: BTreeSet<NodeId> = all.filter_map(|n| bind::spokesman(doc, n.id)).collect();
    let mut out = Recognition {
        ambiguous_links: links.ambiguous,
        ..Default::default()
    };
    // The keys and the state of hover menus come from the bundle where it has them.
    let told: BTreeSet<NodeId> = (RULES.iter())
        .filter(|rule| matches!(rule.root, RootSel::HoverMenu))
        .flat_map(|rule| candidates(rule, &cx, &claimed))
        .filter(|cand| cand.members.len() > 1)
        .flat_map(|cand| cand.members)
        .flat_map(|item| doc.descendants(item).into_iter().chain([item]))
        .collect();
    let (seen, tips) = recorded::bind(&cx, &told, &mut claimed);
    out.matches = seen;
    let turns = turns::bind(doc, &mut claimed);
    out.matches.extend(turns);
    out.matches.sort_by_key(|m| m.root);
    for (id, m) in out.matches.iter_mut().enumerate() {
        m.id = id;
    }
    let mut near: BTreeMap<NodeId, Vec<(String, String)>> = BTreeMap::new();
    for rule in RULES {
        for cand in candidates(rule, &cx, &claimed) {
            let (conf, evidence, missing) = score(rule, &cx, &cand);
            match conf {
                Some(c) if c >= rule.threshold => {
                    let mut m = bind::bind(rule, &cx, &cand, c, evidence);
                    m.id = out.matches.len();
                    for p in &m.parts {
                        claimed.insert(p.node);
                    }
                    claimed.insert(m.root);
                    claimed.extend(cand.members.iter().copied());
                    out.matches.push(m);
                }
                other => {
                    let why = match other {
                        Some(c) => {
                            format!("confidence {c:.2} below threshold {:.2}", rule.threshold)
                        }
                        None => missing.join("; "),
                    };
                    for n in std::iter::once(cand.root).chain(cand.members.iter().copied()) {
                        near.entry(n)
                            .or_default()
                            .push((rule.id.to_owned(), why.clone()));
                    }
                }
            }
        }
    }
    recorded::attach(doc, &mut out.matches, tips);
    recorded::hand_out(doc, &mut out.matches);
    linked::link(doc, &mut out.matches);
    inventory(doc, &claimed, &near, &mut out);
    out
}

/// Count every interactive element and report the unclaimed ones.
fn inventory(
    doc: &Doc,
    claimed: &BTreeSet<NodeId>,
    near: &BTreeMap<NodeId, Vec<(String, String)>>,
    out: &mut Recognition,
) {
    // Nodes that are parts of a recognized match, by primitive.
    let mut owner: BTreeMap<NodeId, Primitive> = BTreeMap::new();
    for m in &out.matches {
        owner.insert(m.root, m.primitive);
        for p in &m.parts {
            owner.insert(p.node, m.primitive);
        }
    }
    for n in &doc.nodes {
        if !n.is_element() {
            continue;
        }
        let role = n.role();
        let interactive = role.is_some_and(is_interactive_role);
        let clickable_plain = !interactive
            && n.style("cursor") == Some("pointer")
            && n.has_attr("tabindex")
            && !doc
                .ancestors(n.id)
                .any(|a| doc.node(a).role().is_some_and(is_interactive_role));
        if !interactive && !clickable_plain {
            continue;
        }
        out.controls += 1;
        if let Some(p) = owner.get(&n.id) {
            *out.controls_by_primitive.entry(*p).or_default() += 1;
            continue;
        }
        if role == Some("link") {
            out.native += 1;
            continue;
        }
        let reason = if clickable_plain {
            "pointer cursor and tabindex without an interactive role: behavior only in script"
                .to_owned()
        } else if claimed.contains(&n.id) {
            "claimed as an inner node of a pattern, but not bound to a part".to_owned()
        } else {
            format!("no rule accepted role `{}`", role.unwrap_or(""))
        };
        out.unrecognized.push(Unrecognized {
            node: n.id,
            tag: n.tag.clone(),
            role: role.map(str::to_owned),
            name: n.name.clone(),
            reason,
            near_misses: near.get(&n.id).cloned().unwrap_or_default(),
        });
    }
}
