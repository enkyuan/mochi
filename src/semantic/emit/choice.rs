//! Controls that say something themselves: a radio group, a checkbox, a button that does something
//! where it stands, a field with its label. What the browser operates by itself stays native.
use super::draft::Draft;
use super::effects::Says;
use super::jsx::{attr_value, prop};
use super::patterns::{Comp, Cx, parts};
use super::ts::ts_string;
use crate::evidence::operated::{Action, Ends};
use crate::semantic::ir::{Doc, NodeId, is_blank};
use crate::semantic::patterns::{Match, Primitive};

/// Of the radio buttons one is chosen.
pub(super) fn radio_group(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let p = Primitive::RadioGroup;
    let mut draft = Draft::new(cx, m);
    let radios = parts(m, "Radio");
    let keys: Vec<String> = radios.iter().filter_map(|r| r.key.clone()).collect();
    let (Some(root), false) = (parts(m, "").first().copied(), keys.is_empty()) else {
        return Err("a radio group without radio buttons that can be told apart".into());
    };
    let chosen = m.props.get("defaultValue");
    let mut own: Vec<String> = Vec::new();
    if draft.plan.effects.is_empty() && draft.plan.sign.is_none() {
        own.extend(chosen.map(|key| prop("defaultValue", key)));
    } else {
        let first = chosen.unwrap_or(&keys[0]);
        draft.state("value", &format!("({})", ts_string(first)));
        let shown = m.shown.iter().filter_map(|s| s.key.clone()).collect();
        draft.follow(&Says::OneOf(&keys, shown));
        own.extend([
            "value={value}".to_owned(),
            "onValueChange={(next) => setValue(next as string)}".to_owned(),
        ]);
        own.extend(draft.plan.sign.map(|_| "data-value={value}".to_owned()));
    }
    for radio in &radios {
        let key = radio.key.as_deref().unwrap_or("");
        draft.put(radio.node, p, "RadioRoot", &[prop("value", key)]);
    }
    if cx.doc.node(root.node).attr("aria-orientation") == Some("vertical") {
        own.push("aria-orientation=\"vertical\"".to_owned());
    }
    draft.put(root.node, p, "", &own);
    let markup = draft.one(2);
    Ok(draft.finish(name, &markup))
}

pub(super) fn checkbox(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let p = Primitive::Checkbox;
    let mut draft = Draft::new(cx, m);
    let node = parts(m, "Root").first().map_or(m.root, |r| r.node);
    let on = cx.doc.node(node).aria_bool("aria-checked") == Some(true);
    let own = match draft.plan.effects.is_empty() {
        true => vec![format!("defaultChecked={{{on}}}")],
        false => {
            draft.state("checked", &format!("({on})"));
            draft.follow(&Says::flag("checked", on));
            vec![
                "checked={checked}".to_owned(),
                "onCheckedChange={setChecked}".to_owned(),
            ]
        }
    };
    draft.put(node, p, "Root", &own);
    let markup = draft.one(2);
    Ok(draft.finish(name, &markup))
}

/// A button that changes something without being any of the known controls: it copies a command
/// and says so for a while, or shows more of a text for good.
pub(super) fn button(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let mut draft = Draft::new(cx, m);
    let Some(state) = m.shown.first().map(|s| &cx.doc.states()[s.state]) else {
        return Err("nobody operated the button".into());
    };
    let node = parts(m, "").first().map_or(m.root, |p| p.node);
    let flag = flag(cx.doc, m);
    let mut setter = flag.to_owned();
    setter[..1].make_ascii_uppercase();
    draft.state(flag, "(false)");
    draft.follow(&Says::flag(flag, false));
    let mut own: Vec<String> = Vec::new();
    match (state.action, &state.ends) {
        (Action::Hover, _) => own.extend([
            format!("onPointerEnter={{() => set{setter}(true)}}"),
            format!("onPointerLeave={{() => set{setter}(false)}}"),
        ]),
        (Action::Click, ends) => {
            let mut does: Vec<String> = Vec::new();
            if let Some(text) = &state.copied {
                does.push(format!(
                    "void navigator.clipboard?.writeText({}).catch(() => {{}})",
                    ts_string(text)
                ));
            }
            match ends {
                Ends::Itself(milliseconds) => {
                    does.push(format!("set{setter}(true)"));
                    does.push(format!(
                        "setTimeout(() => set{setter}(false), {milliseconds})"
                    ));
                }
                Ends::Never => does.push(format!("set{setter}(true)")),
                _ => does.push(format!("set{setter}(!{flag})")),
            }
            match &does[..] {
                [one] => own.push(format!("onClick={{() => {one}}}")),
                all => {
                    let verb = if state.copied.is_some() {
                        "copy"
                    } else {
                        "operate"
                    };
                    let body: String = all.iter().map(|line| format!("    {line}\n")).collect();
                    draft
                        .before
                        .push(format!("const {verb} = () => {{\n{body}  }}"));
                    own.push(format!("onClick={{{verb}}}"));
                }
            }
        }
    }
    let attr = flag_attribute(cx.doc, m);
    own.push(format!("{attr}={{{flag} ? '' : undefined}}"));
    // What it says about itself, unless something else on the page has the last word on that.
    for change in state.changed.iter().filter(|c| c.node == node) {
        let says = matches!(
            change.attribute.as_str(),
            "aria-expanded" | "aria-pressed" | "aria-checked" | "aria-selected"
        );
        let value = match (change.before.as_deref(), change.after.as_deref()) {
            (_, Some("true")) => flag.to_owned(),
            (Some("true"), _) => format!("!{flag}"),
            _ => continue,
        };
        if says {
            let written = format!("{}={{{value}}}", change.attribute);
            if change.before.is_some() {
                let slot = (node, change.attribute.clone());
                draft.jsx.attr_slots.insert(slot, written);
            } else {
                own.push(written);
            }
        }
    }
    draft.jsx.extra_attrs.entry(node).or_default().extend(own);
    let markup = draft.one(2);
    Ok(draft.finish(name, &markup))
}

/// What a button has done while its state lasts.
pub(super) fn flag(doc: &Doc, m: &Match) -> &'static str {
    let state = m.shown.first().map(|s| &doc.states()[s.state]);
    match state.map(|s| (&s.copied, s.action, &s.ends)) {
        Some((Some(_), ..)) => "copied",
        Some((_, Action::Click, Ends::Never)) => "done",
        _ => "active",
    }
}

/// The attribute a [`button`] has then: one that the page does not write on it.
pub(crate) fn flag_attribute(doc: &Doc, m: &Match) -> &'static str {
    let [plain, other] = match flag(doc, m) {
        "copied" => ["data-copied", "data-just-copied"],
        "done" => ["data-done", "data-just-done"],
        _ => ["data-active", "data-now-active"],
    };
    match doc.node(m.root).attr(plain) {
        None => plain,
        Some(_) => other,
    }
}

/// A field with the words that belong to it.
pub(super) struct Field {
    /// The element around them and nothing else that is filled in.
    pub root: NodeId,
    control: NodeId,
    label: NodeId,
    description: Option<NodeId>,
}

pub(super) fn field_of(doc: &Doc, m: &Match) -> Option<Field> {
    let control = parts(m, "Control").first()?.node;
    let n = doc.node(control);
    if !matches!(n.tag.as_str(), "input" | "textarea") {
        return None;
    }
    let is_label = |l: &NodeId| {
        let l = doc.node(*l);
        l.tag == "label" && (l.attr("for").is_some_and(|id| n.attr("id") == Some(id)))
    };
    let of_page = doc.resting().iter().map(|n| n.id);
    let label = of_page.clone().find(is_label)?;
    let described = n.id_refs("aria-describedby").into_iter();
    let description = described.filter_map(|id| doc.resolve(id)).next();
    let around = doc.lowest_common_ancestor(&[control, label])?;
    let with_words = description.and_then(|d| doc.lowest_common_ancestor(&[around, d]));
    let alone = |root: NodeId| {
        let filled = |d: &NodeId| {
            matches!(
                doc.node(*d).tag.as_str(),
                "input" | "textarea" | "select" | "button"
            )
        };
        root != control
            && root != label
            && !matches!(
                doc.node(root).tag.as_str(),
                "body" | "main" | "form" | "fieldset"
            )
            && doc.descendants(root).iter().filter(|d| filled(d)).count() == 1
    };
    let root = with_words
        .filter(|r| alone(*r))
        .or(Some(around).filter(|r| alone(*r)))?;
    Some(Field {
        root,
        control,
        label,
        description: description.filter(|d| doc.is_ancestor(root, *d)),
    })
}

pub(super) fn field(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let doc = cx.doc;
    let p = Primitive::Field;
    let mut draft = Draft::new(cx, m);
    let Some(field) = field_of(doc, m) else {
        return Err("no label stands beside the field".into());
    };
    if let Some(text) = field.description {
        draft.put(text, p, "Description", &[]);
    }
    draft.put(field.label, p, "Label", &[]);
    let control = doc.node(field.control);
    let mut own: Vec<String> = Vec::new();
    // Base UI hands these on to the element it renders; other tags take them as their own.
    if control.tag == "textarea" {
        let text = doc.run_text(&control.children);
        if !is_blank(&text) {
            own.push(format!("defaultValue={}", attr_value(&text)));
        }
    }
    let control = draft.written(field.control, p, "Control", &own, Some(""));
    draft.jsx.overrides.insert(field.control, control);
    draft.put(field.root, p, "Root", &[]);
    let markup = draft.one(2);
    Ok(draft.finish(name, &markup))
}
