//! Controls that say something themselves: a radio group, a checkbox, a button that does something
//! where it stands, a field with its label. What the browser operates by itself stays native.
use super::draft::Draft;
use super::effects::Says;
use super::jsx::{attr_value, prop};
use super::patterns::{Comp, Cx, parts};
use super::plan::sign_attribute;
use super::popup::Popup;
use super::ts::{ident, ts_string};
use crate::evidence::operated::{Action, Changed, Ends};
use crate::semantic::ir::{Doc, NodeId, is_blank};
use crate::semantic::patterns::{Match, Primitive, covers, holds_something, spokesman};

/// What a control is told so that it speaks for itself in a form.
pub(super) fn in_a_form(doc: &Doc, control: NodeId) -> Vec<String> {
    let Some(native) = spokesman(doc, control).map(|n| doc.node(n)) else {
        return Vec::new();
    };
    let mut names = ["name", "form"].to_vec();
    if native.tag == "input" && native.attr("type") == Some("checkbox") {
        names.push("value");
    }
    let given = names.into_iter().filter_map(|name| {
        let value = native.attr(name).filter(|v| !v.is_empty())?;
        Some(prop(name, value))
    });
    let required = native.has_attr("required").then(|| "required".to_owned());
    given.chain(required).collect()
}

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
        draft.one_of(&keys, chosen);
        own.extend([
            "value={value}".to_owned(),
            "onValueChange={(next) => setValue(next as Value)}".to_owned(),
        ]);
        let sign = draft.plan.sign;
        own.extend(sign.map(|_| format!("{}={{value}}", sign_attribute(cx.doc))));
    }
    for radio in &radios {
        let key = radio.key.as_deref().unwrap_or("");
        draft.put(radio.node, p, "RadioRoot", &[prop("value", key)]);
    }
    if cx.doc.node(root.node).attr("aria-orientation") == Some("vertical") {
        own.push("aria-orientation=\"vertical\"".to_owned());
    }
    own.extend(in_a_form(cx.doc, radios[0].node));
    draft.put(root.node, p, "", &own);
    let markup = draft.one(2);
    Ok(draft.finish(name, &markup))
}

pub(super) fn checkbox(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let p = Primitive::Checkbox;
    let mut draft = Draft::new(cx, m);
    let node = parts(m, "Root").first().map_or(m.root, |r| r.node);
    let on = cx.doc.node(node).aria_bool("aria-checked") == Some(true);
    let mut own = match draft.plan.effects.is_empty() {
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
    own.extend(in_a_form(cx.doc, node));
    draft.put(node, p, "Root", &own);
    let markup = draft.one(2);
    Ok(draft.finish(name, &markup))
}

/// How long a button stays shut that opens again by itself, when nobody measured that.
const SHUT: u64 = 2000;

/// Is it something empty that lies over the whole page?
fn covers_all(doc: &Doc, node: NodeId) -> bool {
    covers(doc, node) && !holds_something(doc, node)
}

/// A button that changes something without being any of the known controls: it copies a command
/// and says so for a while, or shows more of a text for good.
pub(super) fn button(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    if let Some(of) = m.opens {
        return opener(cx, m, name, of);
    }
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
            // Nobody can click it again once it is shut.
            let shut =
                |c: &&Changed| c.node == node && c.attribute == "disabled" && c.after.is_some();
            let ends = match ends {
                Ends::Again if state.changed.iter().any(|c| shut(&c)) => &Ends::Itself(SHUT),
                ends => ends,
            };
            let closer = draft.plan.closer;
            match ends {
                Ends::Itself(milliseconds) => {
                    does.push(format!("set{setter}(true)"));
                    does.push(format!(
                        "setTimeout(() => set{setter}(false), {milliseconds})"
                    ));
                }
                Ends::Never => does.push(format!("set{setter}(true)")),
                Ends::By(other) if closer == Some(*other) => {
                    does.push(format!("set{setter}(true)"));
                    let ends = format!("onClick={{() => set{setter}(false)}}");
                    let attrs = draft.jsx.extra_attrs.entry(*other).or_default();
                    attrs.push(ends);
                }
                _ => {
                    does.push(format!("set{setter}(!{flag})"));
                    // An empty cover over the page takes the clicks that would go to the button.
                    let doc = cx.doc;
                    let come: Vec<NodeId> = draft.plan.effects.come().collect();
                    for node in come.into_iter().filter(|n| covers_all(doc, *n)) {
                        let attrs = draft.jsx.extra_attrs.entry(node).or_default();
                        attrs.push(format!("onClick={{() => set{setter}(false)}}"));
                    }
                    if *ends == Ends::Escape {
                        draft.hook("useEffect");
                        draft.before.push(format!(
                            "useEffect(() => {{\n    if (!{flag}) return\n    const onKeyDown = (event: KeyboardEvent) => {{\n      if (event.key === 'Escape') set{setter}(false)\n    }}\n    document.addEventListener('keydown', onKeyDown)\n    return () => document.removeEventListener('keydown', onKeyDown)\n  }}, [{flag}])"
                        ));
                    }
                }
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
    let has_a_tip = |p: &Popup| p.trigger == node;
    if draft.plan.tips.iter().any(has_a_tip) {
        let button = draft.jsx.render(node, 0);
        let button = draft.tipped(node, button);
        draft.jsx.overrides.insert(node, button);
    }
    let markup = draft.one(2);
    Ok(draft.finish(name, &markup))
}

/// A button that opens the window of another control, `of`, wherever on the page that stands.
fn opener(cx: &Cx<'_>, m: &Match, name: &str, of: usize) -> Result<Comp, String> {
    let owner = &cx.a.recognition.matches[of];
    let called = cx.names.get(&of);
    let called = called.ok_or("what it opens is no component here")?;
    let mut draft = Draft::new(cx, m);
    let handle = ident(called);
    draft.imports.push(format!(
        "import {{ {handle} }} from '{}'\n",
        cx.comp_import(called)
    ));
    let own = [format!("handle={{{handle}}}")];
    draft.put(m.root, owner.primitive, "Trigger", &own);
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
