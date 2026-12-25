//! The controls a project rebuilds, as the style translation needs them.
//!
//! `styles::switches` can work out how an element looks while an accordion item is open or a tab
//! is selected, and write it behind the attribute that says so at run time. Which attribute that
//! is depends on the component that replaces the captured element: this module holds that
//! contract with the emitters (`emit::patterns`) and with Base UI, part by part. A control whose
//! component is not placed in the project stays plain markup in its captured state and is left
//! out.
use super::PageAnalysis;
use super::emit::{self, EmitOptions, StyleBridge};
use super::ir::{Doc, NodeId};
use super::patterns::{Match, Part, Primitive};
use super::tokens::styles::switches::{Holder, Role, Switch, SwitchKind};

/// Stands in for the style translation, which needs the switches first: where a component goes
/// depends on whether states are translated, not on the classes.
struct States;

impl StyleBridge for States {
    fn class_name(&self, _doc: &Doc, _node: NodeId, original: &[String]) -> String {
        original.join(" ")
    }
    fn translates_states(&self) -> bool {
        true
    }
}

/// Every control of the page that becomes a component, member by member.
pub fn collect(a: &PageAnalysis) -> Vec<Switch> {
    let emitted = emit::emit(
        a,
        &EmitOptions {
            style: &States,
            page: true,
            ..Default::default()
        },
    );
    a.recognition
        .matches
        .iter()
        .filter(|m| emitted.placed_matches.contains(&m.id))
        .enumerate()
        .flat_map(|(control, m)| members(&a.doc, m, control))
        .collect()
}

fn holder(node: NodeId, role: Role, attr: &'static str, noun: &'static str) -> Holder {
    Holder {
        node,
        role,
        attr,
        inverted: false,
        portal: false,
        noun,
    }
}

/// The members of one control. Each lists its parts in the same order: members captured in
/// different states are compared part by part.
fn members(doc: &Doc, m: &Match, control: usize) -> Vec<Switch> {
    let parts = |name: &str| -> Vec<&Part> { m.parts.iter().filter(|p| p.part == name).collect() };
    let on = |node: NodeId, attr: &str| doc.node(node).aria_bool(attr) == Some(true);
    let switch = |kind: SwitchKind, key: Option<&String>, on: bool, holders: Vec<Holder>| Switch {
        label: match key {
            Some(key) => format!("{:?} `{key}` (node {})", m.primitive, m.root),
            None => format!("{:?} (node {})", m.primitive, m.root),
        },
        kind,
        control,
        key: key.cloned(),
        on,
        holders,
    };
    let trigger = |t: &Part| holder(t.node, Role::Control, "data-panel-open", "trigger");
    let panel = |p: &Part| holder(p.node, Role::Content, "data-open", "panel");
    match m.primitive {
        Primitive::Accordion => parts("Item")
            .into_iter()
            .zip(parts("Trigger"))
            .zip(parts("Panel"))
            .map(|((item, t), p)| {
                switch(
                    SwitchKind::Open,
                    item.key.as_ref(),
                    on(t.node, "aria-expanded"),
                    vec![
                        holder(item.node, Role::Root, "data-open", "item"),
                        trigger(t),
                        panel(p),
                    ],
                )
            })
            .collect(),
        Primitive::Collapsible => parts("Root")
            .into_iter()
            .zip(parts("Trigger"))
            .zip(parts("Panel"))
            .map(|((root, t), p)| {
                switch(
                    SwitchKind::Open,
                    None,
                    on(t.node, "aria-expanded"),
                    vec![
                        holder(root.node, Role::Root, "data-open", "collapsible"),
                        trigger(t),
                        panel(p),
                    ],
                )
            })
            .collect(),
        Primitive::Tabs => {
            let tabs = parts("Tab");
            // A panel says when it is *not* shown.
            let panel = |node: NodeId| Holder {
                inverted: true,
                ..holder(node, Role::Content, "data-hidden", "panel")
            };
            let own: Vec<Option<NodeId>> = tabs
                .iter()
                .map(|t| {
                    parts("Panel")
                        .iter()
                        .find(|p| p.key == t.key)
                        .map(|p| p.node)
                })
                .collect();
            // Without a panel for every tab the component leaves the content to its caller.
            let own = own.iter().all(Option::is_some).then_some(own);
            tabs.iter()
                .enumerate()
                .map(|(i, t)| {
                    let mut holders = vec![holder(t.node, Role::Control, "data-active", "tab")];
                    match (&m.linked, &own) {
                        (Some(linked), _) => {
                            holders.extend(linked.groups.iter().map(|g| panel(g[i])));
                        }
                        (None, Some(own)) => holders.extend(own[i].map(panel)),
                        (None, None) => {}
                    }
                    switch(
                        SwitchKind::Select,
                        t.key.as_ref(),
                        on(t.node, "aria-selected"),
                        holders,
                    )
                })
                .collect()
        }
        Primitive::ToggleGroup => parts("Toggle")
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut holders = vec![holder(t.node, Role::Control, "data-pressed", "toggle")];
                if let Some(linked) = &m.linked {
                    // The component writes this one itself (`emit::patterns::switching_group`).
                    holders.extend(
                        linked
                            .groups
                            .iter()
                            .map(|g| holder(g[i], Role::Content, "data-active", "content")),
                    );
                }
                switch(
                    SwitchKind::Select,
                    t.key.as_ref(),
                    on(t.node, "aria-pressed"),
                    holders,
                )
            })
            .collect(),
        Primitive::Toggle => parts("")
            .iter()
            .map(|t| {
                switch(
                    SwitchKind::Select,
                    None,
                    on(t.node, "aria-pressed"),
                    vec![holder(t.node, Role::Control, "data-pressed", "toggle")],
                )
            })
            .collect(),
        Primitive::Switch => parts("Root")
            .iter()
            .map(|r| {
                let checked = doc
                    .node(r.node)
                    .aria_bool("aria-checked")
                    .unwrap_or_else(|| doc.node(r.node).has_attr("checked"));
                switch(
                    SwitchKind::Select,
                    None,
                    checked,
                    vec![holder(r.node, Role::Control, "data-checked", "switch")],
                )
            })
            .collect(),
        Primitive::Dialog => parts("Popup")
            .into_iter()
            .zip(parts("Trigger"))
            .map(|(popup, t)| {
                switch(
                    SwitchKind::Open,
                    None,
                    dialog_is_open(doc, popup.node, t.node),
                    vec![
                        Holder {
                            portal: true,
                            ..holder(popup.node, Role::Content, "data-open", "dialog")
                        },
                        holder(t.node, Role::Control, "data-popup-open", "trigger"),
                    ],
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Does the capture show the dialog open? Its trigger may say; otherwise a closed one is out of
/// reach, unseen or off the screen.
fn dialog_is_open(doc: &Doc, popup: NodeId, trigger: NodeId) -> bool {
    if let Some(expanded) = doc.node(trigger).aria_bool("aria-expanded") {
        return expanded;
    }
    let n = doc.node(popup);
    let unseen = n
        .style("opacity")
        .is_some_and(|o| o.parse::<f64>().is_ok_and(|o| o < 0.01));
    let off_screen = match (n.bounds, doc.viewport) {
        (Some(b), Some((width, _))) => b.x >= f64::from(width) || b.x + b.width <= 0.0,
        _ => false,
    };
    !(doc.inert(popup) || doc.hidden(popup) || unseen || off_screen)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn switches(html: &str) -> Vec<Switch> {
        collect(&PageAnalysis::from_parts(
            "test",
            Doc::from_html(html),
            Vec::new(),
        ))
    }

    fn attrs(s: &Switch) -> Vec<&str> {
        s.holders.iter().map(|h| h.attr).collect()
    }

    #[test]
    fn accordion_items_say_which_part_carries_what() {
        let all = switches(
            r#"<ul class="faq"><li><button aria-expanded="true" aria-controls="a">Billing</button><div id="a">x</div></li><li><button aria-expanded="false" aria-controls="b">Support</button><div id="b" hidden>y</div></li></ul>"#,
        );
        assert_eq!(all.len(), 2);
        assert_eq!(all.iter().map(|s| s.on).collect::<Vec<_>>(), [true, false]);
        assert_eq!(all[0].control, all[1].control);
        assert_eq!(all[0].key.as_deref(), Some("billing"));
        assert_eq!(
            attrs(&all[0]),
            ["data-open", "data-panel-open", "data-open"]
        );
        assert_eq!(all[0].holders[0].role, Role::Root);
    }

    #[test]
    fn a_control_that_stays_plain_markup_is_left_out() {
        // No class, label or id names it, so no component is written.
        assert!(
            switches(
                r#"<div><button aria-expanded="false">More</button><div hidden>text</div></div>"#
            )
            .is_empty()
        );
    }

    #[test]
    fn tabs_and_toggles_bring_what_they_switch() {
        let tabs = switches(
            r#"<div class="docs"><div role="tablist" class="docs-tabs"><button role="tab" aria-selected="true">npm</button><button role="tab" aria-selected="false">bun</button></div><pre class="code">npm i</pre><pre class="code" hidden>bun add</pre></div>"#,
        );
        assert_eq!(attrs(&tabs[1]), ["data-active", "data-hidden"]);
        assert!(tabs[1].holders[1].inverted && !tabs[1].on);
        let toggles = switches(
            r#"<div class="flows"><div class="flows-buttons"><button type="button" aria-pressed="true">Hold</button><button type="button" aria-pressed="false">Move</button></div><img class="shot" alt="a"><img class="shot" alt="b" aria-hidden="true"></div>"#,
        );
        assert_eq!(attrs(&toggles[0]), ["data-pressed", "data-active"]);
        assert!(toggles[0].on && !toggles[0].holders[1].inverted);
    }

    #[test]
    fn a_shared_panel_belongs_to_no_tab() {
        let tabs = switches(
            r#"<div class="docs"><div role="tablist" class="docs-tabs"><button role="tab" aria-selected="true" aria-controls="p">npm</button><button role="tab" aria-selected="false" aria-controls="p">bun</button></div><div role="tabpanel" id="p">npm i</div></div>"#,
        );
        assert_eq!(attrs(&tabs[0]), ["data-active"]);
    }
}
