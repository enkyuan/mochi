//! Questions with their answers: an accordion, or one button with what it shows.
use super::effects::{Says, Tables};
use super::jsx::{Insert, Jsx, attr_value, indented, prop};
use super::patterns::{
    Comp, Cx, Kind, button, element, frame, import_line, in_its_place, laid_out, part, parts,
    until_found, w,
};
use super::popup::after_added;
use super::ts::{ident, strings, type_name};
use crate::semantic::ir::NodeId;
use crate::semantic::patterns::{Match, Part, Primitive, places_in};
use std::collections::BTreeSet;

/// How the answers are kept that are not out: for the search of the browser, with their box
/// (collapsed or transparent), out of the reader's reach until then, or without any of it.
struct Closed {
    found: bool,
    kept: bool,
    boxed: bool,
    inert: bool,
}

impl Closed {
    fn of(cx: &Cx<'_>, m: &Match) -> Closed {
        let doc = cx.doc;
        let (triggers, panels) = (parts(m, "Trigger"), parts(m, "Panel"));
        // What the original adds when it opens is not there while it is closed.
        let closed = triggers
            .iter()
            .zip(panels)
            .filter(|(t, _)| !m.is_on(doc, t));
        let closed: Vec<NodeId> = closed.map(|(_, p)| p.node).collect();
        let closed: Vec<NodeId> = closed.into_iter().filter(|p| *p < doc.at_rest).collect();
        let out_of_reach = |n: &NodeId| {
            let n = doc.node(*n);
            n.has_attr("inert") || n.aria_bool("aria-hidden") == Some(true)
        };
        let kept = m.props.contains_key("keepMounted");
        let found = closed.iter().any(|n| until_found(doc, *n));
        let boxed = cx.states() && kept && !found && closed.iter().any(|n| laid_out(doc, *n));
        Closed {
            found,
            kept,
            boxed,
            inert: boxed && closed.iter().any(out_of_reach),
        }
    }

    /// The attributes of the part that an answer is.
    fn panel(&self, cx: &Cx<'_>, jsx: &Jsx<'_>, m: &Match, node: NodeId) -> Vec<String> {
        let mut attrs = part(cx, jsx, node, "div", Kind::Content);
        if self.inert {
            // The function form is told the state: `<section {...panel} inert={!open} />`.
            let element = match attrs.first().and_then(|a| a.strip_prefix("render={<")) {
                Some(_) => attrs.remove(0)["render={".len()..].to_owned(),
                None => "<div />}".to_owned(),
            };
            let element = element.trim_end_matches(" />}");
            let render = format!("{element} {{...panel}} inert={{!open}} />");
            attrs.insert(0, format!("render={{(panel, {{ open }}) => {render}}}"));
        }
        // Base UI makes an accordion panel a region and gives this one no role.
        let role = cx.doc.node(node).attr("role");
        let role = role.filter(|_| m.primitive != Primitive::Accordion);
        attrs.extend(role.map(|role| format!("role={}", attr_value(role))));
        if self.found {
            attrs.push("hiddenUntilFound".into());
        } else if self.kept {
            attrs.push("keepMounted".into());
        }
        if self.boxed {
            attrs.push("hidden={false}".into());
        }
        attrs
    }
}

/// Let `markup` stand where an element is, or where the page has it while a control shows it.
fn put(jsx: &mut Jsx<'_>, node: NodeId, markup: String) {
    let doc = jsx.doc;
    let state = doc.added_by(node).map(|s| &doc.states()[s]);
    let added = state.and_then(|s| Some((s, s.added.iter().find(|a| a.node == node)?)));
    match (added, doc.node(node).parent) {
        (Some((state, added)), Some(parent)) => {
            let at = (parent, after_added(state, added.before));
            let markup = Insert::Markup(markup);
            jsx.inserts.entry(at).or_default().push(markup);
        }
        _ => {
            jsx.overrides.insert(node, markup);
        }
    }
}

/// Write a question and its answer as parts where they stand.
fn put_both(
    cx: &Cx<'_>,
    m: &Match,
    jsx: &mut Jsx<'_>,
    (trigger, header, panel): (NodeId, Option<NodeId>, NodeId),
    closed: &Closed,
) {
    let p = m.primitive;
    let mut attrs = button(cx, jsx, trigger, Kind::Control);
    attrs.sort();
    let inside = jsx.children(trigger, 1);
    let control = element(&w(p, "Trigger"), &attrs, Some(&inside), 0);
    match header {
        Some(header) => {
            let attrs = part(cx, jsx, header, "h3", Kind::Frame);
            let inside = indented(&control, 1);
            let markup = element(&w(p, "Header"), &attrs, Some(&inside), 0);
            jsx.overrides.insert(header, markup);
        }
        None => {
            jsx.overrides.insert(trigger, control);
        }
    }
    let attrs = closed.panel(cx, jsx, m, panel);
    let inside = jsx.children(panel, 1);
    let markup = element(&w(p, "Panel"), &attrs, Some(&inside), 0);
    put(jsx, panel, markup);
}

pub(super) fn accordion(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let doc = cx.doc;
    let p = Primitive::Accordion;
    let plan = &cx.plans[&m.id];
    let (triggers, panels) = (parts(m, "Trigger"), parts(m, "Panel"));
    let (items, headers) = (parts(m, "Item"), parts(m, "Header"));
    if triggers.is_empty() || triggers.len() != panels.len() {
        return Err("unequal triggers and panels".into());
    }
    let holds = |around: &Part, node: NodeId| doc.is_ancestor(around.node, node);
    let mut each = items.iter().zip(triggers.iter().zip(&panels));
    if !each.all(|(item, (t, answer))| holds(item, t.node) && holds(item, answer.node)) {
        return Err("a question or an answer stands outside its item".into());
    }
    let keyed: &[&Part] = if items.is_empty() { &triggers } else { &items };
    let keys: Option<Vec<String>> = keyed.iter().map(|i| i.key.clone()).collect();
    let keys = keys.filter(|k| k.len() == triggers.len());
    let keys = keys.ok_or("accordion item without key")?;
    let on = triggers.iter().zip(&keys).filter(|(t, _)| m.is_on(doc, t));
    let on: Vec<String> = on.map(|(_, key)| key.clone()).collect();

    let mut jsx = cx.jsx_of(m);
    // Links in here close the enclosing dialog in the original: the dialog hands in `onNavigate`.
    let closers = cx.nested_closers.get(&m.id);
    for n in closers.into_iter().flatten() {
        let closes = vec!["onClick={onNavigate}".to_owned()];
        jsx.extra_attrs.insert(*n, closes);
    }
    let mut gaps: Vec<String> = m.gaps.iter().chain(&plan.gaps).cloned().collect();
    // Something besides the answers goes with them: the component keeps its state.
    let keeps = !plan.effects.is_empty();
    let mut tables = Tables::default();
    gaps.extend(
        plan.effects
            .write(&mut jsx, &Says::each(m, &on), &mut tables),
    );

    let closed = Closed::of(cx, m);
    let root = parts(m, "Root")[0].node;
    for (at, (t, answer)) in triggers.iter().zip(&panels).enumerate() {
        let header = headers.iter().map(|h| h.node);
        let header = header.clone().find(|h| doc.is_ancestor(*h, t.node));
        put_both(cx, m, &mut jsx, (t.node, header, answer.node), &closed);
        // The rest of an item (a wrapper, a visible link beside the button) stays.
        if let Some(item) = items.get(at) {
            let mut attrs = vec![prop("value", &keys[at])];
            attrs.extend(part(cx, &jsx, item.node, "div", Kind::Frame));
            let inside = jsx.children(item.node, 1);
            let markup = element(&w(p, "Item"), &attrs, Some(&inside), 0);
            jsx.overrides.insert(item.node, markup);
        }
    }
    let body = match items.is_empty() {
        false => jsx.children(root, 3),
        true => {
            let places = triggers.iter().zip(&panels);
            let places = places.map(|(t, answer)| places_in(doc, root, t.node, answer.node));
            let places: Option<Vec<(usize, usize)>> = places.collect();
            let places = places.ok_or("its questions and answers do not take turns")?;
            in_pairs(&jsx, root, &keys, &places)
        }
    };
    let mut names: BTreeSet<String> = ["Item", "Panel", "Root", "Trigger"]
        .map(|part| w(p, part))
        .into();
    match headers.is_empty() {
        false => {
            names.insert(w(p, "Header"));
        }
        true => gaps.push("the original has no heading around its triggers: Accordion.Header is omitted; runtime behavior of Accordion.Trigger without a Header is not exercised here".into()),
    }

    let mut attrs = frame(cx, &jsx, m, root);
    let multiple = m.props.get("multiple").map_or("false", String::as_str);
    attrs.push(format!("multiple={{{multiple}}}"));
    // Controlled by the caller when value/onValueChange are passed; the captured expansion is the
    // default either way.
    attrs.extend(match keeps {
        true => ["value={value}", "onValueChange={setValue}"].map(str::to_owned),
        false => ["defaultValue={defaultValue}", "{...props}"].map(str::to_owned),
    });
    let markup = element(&w(p, "Root"), &attrs, Some(&body), 2);
    let markup = in_its_place(cx, m, &mut jsx, root, markup);
    let (id, ty) = (ident(name), type_name(name));
    let navigate = closers.is_some();
    let handed = if navigate { "onNavigate, " } else { "" };
    let navigates = "{ onNavigate?: () => void }";
    let (react, props, takes, state) = match keeps {
        true => {
            let own = format!("{{ defaultValue?: {ty}Key[] }}");
            let props = match navigate {
                true => format!("{own} & {navigates}"),
                false => own,
            };
            (
                "import { useState } from 'react'",
                props,
                handed.trim_end_matches(", "),
                format!("  const [value, setValue] = useState<{ty}Key[]>(defaultValue)\n"),
            )
        }
        false => {
            let root = w(p, "Root");
            let own = format!("Omit<ComponentProps<typeof {root}>, 'children' | 'multiple'>");
            let props = match navigate {
                true => format!("{own} & {navigates}"),
                false => own,
            };
            let takes = if navigate {
                "onNavigate, ...props"
            } else {
                "...props"
            };
            let react = "import type { ComponentProps } from 'react'";
            (react, props, takes, String::new())
        }
    };
    let more = if takes.is_empty() { "" } else { ", " };
    let source = format!(
        "{react}\n{imports}{tables}\nexport const {id}Items = {keys} as const\nexport type {ty}Key = (typeof {id}Items)[number]\n\ntype Props = {props}\n\nexport function {name}({{ defaultValue = {on}{more}{takes} }}: Props) {{\n{state}  return (\n{markup}  )\n}}\n",
        imports = import_line(p, &names),
        tables = tables.source(),
        keys = strings(&keys),
        on = strings(&on),
    );
    Ok(Comp {
        source,
        ui: [p].into(),
        gaps,
        // The links that close the enclosing dialog call `onNavigate`.
        interactive: navigate || keeps,
        ..Default::default()
    })
}

/// Questions and answers that stand side by side in one element: each pair gets one of its own,
/// which has no box. `places`: which children of the element the pairs are.
fn in_pairs(jsx: &Jsx<'_>, root: NodeId, keys: &[String], places: &[(usize, usize)]) -> String {
    let start = places.first().map_or(0, |(from, _)| *from);
    let mut out = jsx.some_children(root, 0..start, 3);
    let mut end = start;
    for (key, (from, to)) in keys.iter().zip(places) {
        out.push_str(&jsx.next_children(root, end..*from, 3));
        let attrs = [prop("value", key), "className=\"contents\"".to_owned()];
        let inside = jsx.next_children(root, *from..*to, 4);
        let item = w(Primitive::Accordion, "Item");
        out.push_str(&element(&item, &attrs, Some(&inside), 3));
        end = *to;
    }
    let count = jsx.doc.node(root).children.len();
    out + &jsx.next_children(root, end..count, 3)
}

pub(super) fn collapsible(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let doc = cx.doc;
    let p = Primitive::Collapsible;
    let plan = &cx.plans[&m.id];
    let (Some(trigger), Some(panel)) = (
        parts(m, "Trigger").first().map(|t| t.node),
        parts(m, "Panel").first().map(|p| p.node),
    ) else {
        return Err("no trigger or no panel".into());
    };
    let root = parts(m, "Root")[0].node;
    let opened = m.props.get("defaultOpen").is_some_and(|v| v == "true");
    let mut jsx = cx.jsx_of(m);
    let mut gaps: Vec<String> = m.gaps.iter().chain(&plan.gaps).cloned().collect();
    // Something besides the panel goes with it: the component keeps its state.
    let keeps = !plan.effects.is_empty();
    let mut tables = Tables::default();
    let says = Says::flag("open", opened);
    gaps.extend(plan.effects.write(&mut jsx, &says, &mut tables));
    let closed = Closed::of(cx, m);
    let body = if root != trigger && doc.is_ancestor(root, panel) {
        // Trigger and panel replace their nodes; the rest of the root stays in place.
        put_both(cx, m, &mut jsx, (trigger, None, panel), &closed);
        jsx.children(root, 3)
    } else {
        gaps.push("the panel is not inside this component's root in the DOM (trigger and panel share only a distant ancestor): its content is supplied as `children`, and Collapsible.Root cannot wrap both where the original placed them".into());
        let mut attrs = button(cx, &jsx, trigger, Kind::Control);
        attrs.sort();
        let inside = jsx.children(trigger, 4);
        let control = element(&w(p, "Trigger"), &attrs, Some(&inside), 3);
        let attrs = closed.panel(cx, &jsx, m, panel);
        control + &element(&w(p, "Panel"), &attrs, Some("        {children}\n"), 3)
    };
    // A root that is the trigger element itself must not lend its attributes to Root.
    let mut attrs = match root == trigger {
        true => Vec::new(),
        false => frame(cx, &jsx, m, root),
    };
    let imports = ["Root", "Trigger", "Panel"].map(|part| w(p, part));
    let imports = import_line(p, &imports.into());
    let root_part = w(p, "Root");
    let source = if keeps {
        attrs.extend(["open={open}", "onOpenChange={setOpen}"].map(str::to_owned));
        let markup = element(&root_part, &attrs, Some(&body), 2);
        let markup = in_its_place(cx, m, &mut jsx, root, markup);
        format!(
            "import {{ useState }} from 'react'\n{imports}{tables}\nexport function {name}() {{\n  const [open, setOpen] = useState({opened})\n  return (\n{markup}  )\n}}\n",
            tables = tables.source(),
        )
    } else {
        attrs.push(format!("defaultOpen={{{opened}}}"));
        attrs.push("{...props}".into());
        let markup = element(&root_part, &attrs, Some(&body), 2);
        format!(
            "import type {{ ComponentProps, ReactNode }} from 'react'\n{imports}\ntype Props = Omit<ComponentProps<typeof {root_part}>, 'children' | 'defaultOpen'> & {{ children?: ReactNode }}\n\nexport function {name}({{ children, ...props }}: Props) {{\n  return (\n{markup}  )\n}}\n",
        )
    };
    Ok(Comp {
        source,
        ui: [p].into(),
        gaps,
        interactive: keeps,
        ..Default::default()
    })
}
