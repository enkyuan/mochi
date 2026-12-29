//! The controls a project rebuilds, as the style translation needs them.
//!
//! `styles::switches` can work out how an element looks while an accordion item is open or a tab
//! is selected, and write it behind the attribute that says so at run time. Which attribute that
//! is depends on the component that replaces the captured element: this module holds that
//! contract with the emitters (`emit::patterns`) and with Base UI, part by part. A control whose
//! component is not placed in the project stays plain markup in its captured state and is left
//! out.
use super::PageAnalysis;
use super::emit::{self, EmitOptions, StyleBridge, kebab};
use super::ir::{Doc, NodeId};
use super::patterns::{Match, NATIVE_DIALOG, Part, Primitive, is_shut};
use super::tokens::styles::switches::{Controls, Holder, Role, Switch, SwitchKind};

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
    /// What the looks depend on is not known yet: every control is taken to say it.
    fn asks_which(&self, _node: NodeId) -> bool {
        true
    }
}

/// Every control of the page that becomes a component, member by member.
pub fn collect(a: &PageAnalysis) -> Controls {
    let emitted = emit::emit(
        a,
        &EmitOptions {
            style: &States,
            page: true,
            ..Default::default()
        },
    );
    let there = |id: &usize| emitted.placed_matches.contains(id) || emitted.native.contains(id);
    let placed = a.recognition.matches.iter().filter(|m| there(&m.id));
    let placed: Vec<&Match> = placed.collect();
    // Two numbers for each: what it opens can hold a choice of its own.
    let all = placed.iter().enumerate().flat_map(|(at, m)| {
        let sign = emitted.signs.get(&m.id).copied();
        let mut all = members(&a.doc, m, 2 * at, sign);
        for holder in all.iter_mut().flat_map(|s| &mut s.holders) {
            holder.portal |= emitted.portaled.contains(&holder.node);
        }
        all.extend(options(&a.doc, m, 2 * at + 1));
        let mut components = emitted.components.iter();
        let component = components.find(|c| c.match_id == m.id || c.also_matches.contains(&m.id));
        // Nothing else on the page may go by the name that asks for this control.
        let called = component.map(|c| kebab(&c.name)).and_then(|name| {
            let mut names = [name.clone(), format!("{name}-control")].into_iter();
            names.find(|n| !is_a_class(&a.doc, n))
        });
        for switch in &mut all {
            switch.called.clone_from(&called);
        }
        all
    });
    Controls {
        switches: all.collect(),
        carried: placed.iter().flat_map(|m| carried(&a.doc, m)).collect(),
        portaled: emitted.portaled,
    }
}

/// The attributes that parts of a component carry at some time, whether a look asks for them or
/// not (Base UI 1.9).
fn carried(doc: &Doc, m: &Match) -> Vec<(NodeId, &'static str)> {
    const OPENS: &[&str] = &["data-popup-open", "aria-expanded=true"];
    const PRESSED: &[&str] = &["data-popup-open", "aria-expanded=true", "data-pressed"];
    let of = |p: &Part| -> &'static [&'static str] {
        match (m.primitive, p.part.as_str()) {
            (Primitive::Dialog | Primitive::AlertDialog, "Trigger") => OPENS,
            (
                Primitive::Combobox
                | Primitive::Menu
                | Primitive::Menubar
                | Primitive::NavigationMenu
                | Primitive::Popover
                | Primitive::Select,
                "Trigger" | "Input",
            ) => PRESSED,
            (Primitive::Accordion | Primitive::Collapsible, "Trigger") => {
                &["data-panel-open", "aria-expanded=true"]
            }
            (Primitive::Menu | Primitive::Menubar, "Item") => match doc.node(p.node).attr("role") {
                Some("menuitemcheckbox" | "menuitemradio") => &["data-checked"],
                // One that opens another menu.
                _ => OPENS,
            },
            (Primitive::NavigationMenu, "Link") => &["data-active"],
            _ => &[],
        }
    };
    let parts = m.parts.iter();
    let own = parts.flat_map(|p| of(p).iter().map(|attr| (p.node, *attr)));
    own.chain(m.tips.iter().map(|tip| (tip.control, "data-popup-open")))
        .collect()
}

/// Does an element of the page have a class of this name?
fn is_a_class(doc: &Doc, name: &str) -> bool {
    doc.nodes
        .iter()
        .any(|n| n.classes.iter().any(|c| c == name))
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

/// The options of a list that opens. One of them is chosen.
fn options(doc: &Doc, m: &Match, control: usize) -> Vec<Switch> {
    if !matches!(m.primitive, Primitive::Select | Primitive::Combobox) {
        return Vec::new();
    }
    let items = m.parts.iter().filter(|p| p.part == "Item");
    let option = |p: &Part| Switch {
        label: match &p.key {
            Some(key) => format!("{:?} option `{key}` (node {})", m.primitive, m.root),
            None => format!("{:?} option (node {})", m.primitive, m.root),
        },
        kind: SwitchKind::Select,
        control,
        key: p.key.clone(),
        on: doc.node(p.node).aria_bool("aria-selected") == Some(true),
        holders: vec![holder(p.node, Role::Control, "data-selected", "option")],
        state: None,
        sign: None,
        called: None,
    };
    items.map(option).collect()
}

/// The members of one control. Each lists its parts in the same order: members captured in
/// different states are compared part by part. `sign`: the element that says which one is on.
fn members(
    doc: &Doc,
    m: &Match,
    control: usize,
    sign: Option<(NodeId, &'static str)>,
) -> Vec<Switch> {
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
        state: (m.shown.iter())
            .find(|s| s.key.as_ref() == key)
            .map(|s| s.state),
        sign: sign
            .zip(key)
            .map(|((node, attribute), key)| (node, format!("{attribute}={key}"))),
        called: None,
    };
    let trigger = |t: &Part| holder(t.node, Role::Control, "data-panel-open", "trigger");
    // What is only there while the control is open looks as it was seen then.
    let panel = |p: &Part| {
        (p.node < doc.at_rest).then(|| holder(p.node, Role::Content, "data-open", "panel"))
    };
    match m.primitive {
        Primitive::Accordion => {
            let items = parts("Item");
            let own = parts("Trigger").into_iter().zip(parts("Panel")).enumerate();
            own.map(|(at, (t, p))| {
                // Questions and answers side by side have no elements around them.
                let item = items.get(at);
                let holds = item.map(|i| holder(i.node, Role::Root, "data-open", "item"));
                switch(
                    SwitchKind::Open,
                    item.map_or(&t.key, |i| &i.key).as_ref(),
                    m.is_on(doc, t),
                    holds
                        .into_iter()
                        .chain([trigger(t)])
                        .chain(panel(p))
                        .collect(),
                )
            })
            .collect()
        }
        Primitive::Collapsible => parts("Root")
            .into_iter()
            .zip(parts("Trigger"))
            .zip(parts("Panel"))
            .map(|((root, t), p)| {
                switch(
                    SwitchKind::Open,
                    None,
                    m.is_on(doc, t),
                    [
                        holder(root.node, Role::Root, "data-open", "collapsible"),
                        trigger(t),
                    ]
                    .into_iter()
                    .chain(panel(p))
                    .collect(),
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
                    switch(SwitchKind::Select, t.key.as_ref(), m.is_on(doc, t), holders)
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
                switch(SwitchKind::Select, t.key.as_ref(), m.is_on(doc, t), holders)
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
        Primitive::RadioGroup => parts("Radio")
            .iter()
            .map(|r| {
                switch(
                    SwitchKind::Select,
                    r.key.as_ref(),
                    on(r.node, "aria-checked"),
                    vec![holder(r.node, Role::Control, "data-checked", "radio")],
                )
            })
            .collect(),
        Primitive::Checkbox => parts("Root")
            .iter()
            .map(|r| {
                switch(
                    SwitchKind::Select,
                    None,
                    on(r.node, "aria-checked"),
                    vec![holder(r.node, Role::Control, "data-checked", "checkbox")],
                )
            })
            .collect(),
        // It opens what another control has: that one says how it looks then.
        Primitive::Button if m.opens.is_some() => Vec::new(),
        Primitive::Button => parts("")
            .iter()
            .map(|b| {
                let attr = emit::flag_attribute(doc, m);
                switch(
                    SwitchKind::Select,
                    None,
                    false,
                    vec![holder(b.node, Role::Control, attr, "button")],
                )
            })
            .collect(),
        Primitive::Field => Vec::new(),
        // The browser says it on the window it has itself.
        Primitive::Dialog if m.rule == NATIVE_DIALOG => {
            let popups = parts("Popup").into_iter().map(|p| {
                let is_open = doc.node(p.node).has_attr("open");
                let shown = vec![holder(p.node, Role::Content, "open", "dialog")];
                let mut all = switch(SwitchKind::Open, None, is_open, shown);
                all.sign = Some((p.node, "open".to_owned()));
                all
            });
            popups.collect()
        }
        // What opens a popup says so while that is open, and so does a popup that the page has all
        // the time.
        Primitive::AlertDialog
        | Primitive::Combobox
        | Primitive::Dialog
        | Primitive::Menu
        | Primitive::Menubar
        | Primitive::NavigationMenu
        | Primitive::Popover
        | Primitive::Select
        | Primitive::Tooltip => {
            let controls = m.parts.iter();
            // The button beside a field is no control of its own.
            let is_control = |p: &&Part| match m.primitive {
                Primitive::Combobox => p.part == "Input",
                _ => matches!(p.part.as_str(), "Trigger" | "Input"),
            };
            let controls = controls.filter(is_control);
            let of = |t: &Part| {
                let surface = |p: &&Part| {
                    let list = matches!(m.primitive, Primitive::Select | Primitive::Combobox);
                    p.key == t.key
                        && (matches!(p.part.as_str(), "Popup" | "Content")
                            || list && p.part == "List")
                };
                let popup = m
                    .parts
                    .iter()
                    .find(surface)
                    .filter(|p| p.node < doc.at_rest);
                let content = popup.map(|p| {
                    let noun = match m.primitive {
                        Primitive::AlertDialog | Primitive::Dialog => "dialog",
                        _ => "popup",
                    };
                    holder(p.node, Role::Content, "data-open", noun)
                });
                let behind = parts("Backdrop")
                    .into_iter()
                    .filter(|p| p.node < doc.at_rest);
                let behind = behind.map(|p| Holder {
                    portal: true,
                    ..holder(p.node, Role::Content, "data-open", "backdrop")
                });
                // Its tip sets the attribute as well.
                let tipped = m.tips.iter().any(|tip| tip.control == t.node);
                let says = match tipped {
                    true => "aria-expanded=true",
                    false => "data-popup-open",
                };
                let control = holder(t.node, Role::Control, says, "trigger");
                switch(
                    SwitchKind::Open,
                    t.key.as_ref(),
                    popup.is_some_and(|p| dialog_is_open(doc, p.node, t.node)),
                    content.into_iter().chain(behind).chain([control]).collect(),
                )
            };
            controls.map(of).collect()
        }
    }
}

/// Does the capture show the dialog open? Its trigger may say; otherwise a closed one is out of
/// reach, unseen or off the screen.
fn dialog_is_open(doc: &Doc, popup: NodeId, trigger: NodeId) -> bool {
    let expanded = doc.node(trigger).aria_bool("aria-expanded");
    expanded.unwrap_or_else(|| !is_shut(doc, popup))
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
        .switches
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
        // No class, label, id or word names it, so no component is written.
        assert!(
            switches(
                r#"<div><button aria-expanded="false">+</button><div hidden>text</div></div>"#
            )
            .is_empty()
        );
    }

    /// What asks for one control among others does so by the name of its component, which nothing
    /// else on the page may have.
    #[test]
    fn a_control_is_called_what_nothing_else_on_the_page_is() {
        let called = |around: &str| {
            let html = format!(
                r#"<div class="{around}"><button aria-expanded="false" aria-controls="a">More</button><div id="a" hidden>text</div></div>"#
            );
            switches(&html).remove(0).called
        };
        assert_eq!(called("about").as_deref(), Some("about-collapsible"));
        assert_eq!(
            called("about-collapsible").as_deref(),
            Some("about-collapsible-control")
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
