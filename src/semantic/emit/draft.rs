//! A component while it is written: what it imports, what it keeps, and the markup so far.
use super::effects::{Says, Tables};
use super::jsx::Jsx;
use super::patterns::{Comp, Cx, Kind, button, captured_tag, element, import_line, part_with, w};
use super::region::{Plan, Region};
use crate::semantic::ir::NodeId;
use crate::semantic::patterns::{Match, Primitive};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Draft<'c, 'a> {
    pub cx: &'c Cx<'a>,
    pub m: &'c Match,
    pub plan: &'c Plan,
    pub jsx: Jsx<'a>,
    hooks: BTreeSet<&'static str>,
    ui: BTreeMap<Primitive, BTreeSet<String>>,
    /// Constants and types before the component.
    pub above: String,
    /// Statements before the markup.
    pub before: Vec<String>,
    /// What a reader should know about it.
    pub about: Option<String>,
    pub gaps: Vec<String>,
}

impl<'c, 'a> Draft<'c, 'a> {
    pub fn new(cx: &'c Cx<'a>, m: &'c Match) -> Self {
        let plan = &cx.plans[&m.id];
        Draft {
            cx,
            m,
            plan,
            jsx: cx.jsx_of(m),
            hooks: BTreeSet::new(),
            ui: BTreeMap::new(),
            above: String::new(),
            before: Vec::new(),
            about: None,
            gaps: m.gaps.iter().chain(&plan.gaps).cloned().collect(),
        }
    }

    /// The name of a part, which is imported.
    pub fn part_of(&mut self, p: Primitive, part: &str) -> String {
        let name = w(p, part);
        self.ui.entry(p).or_default().insert(name.clone());
        name
    }

    pub fn part(&mut self, part: &str) -> String {
        self.part_of(self.m.primitive, part)
    }

    pub fn hook(&mut self, hook: &'static str) {
        self.hooks.insert(hook);
    }

    /// Keep a value: `const [open, setOpen] = useState(false)`.
    pub fn state(&mut self, name: &str, initial: &str) {
        self.hook("useState");
        let mut setter = name.to_owned();
        setter[..1].make_ascii_uppercase();
        self.before
            .push(format!("const [{name}, set{setter}] = useState{initial}"));
    }

    /// Write what the control changes besides what it shows.
    pub fn follow(&mut self, says: &Says<'_>) {
        let mut tables = Tables::default();
        self.plan.effects.write(&mut self.jsx, says, &mut tables);
        self.above.push_str(&tables.source());
    }

    /// Write an element as a part. What stands in it has to be written before; `own`: what the
    /// part is told besides what the capture says.
    pub fn put(&mut self, node: NodeId, p: Primitive, part: &str, own: &[String]) {
        let markup = self.written(node, p, part, own, None);
        self.jsx.overrides.insert(node, markup);
    }

    /// An element as a part, with `inside` in place of what it holds.
    pub fn written(
        &mut self,
        node: NodeId,
        p: Primitive,
        part: &str,
        own: &[String],
        inside: Option<&str>,
    ) -> String {
        let name = self.part_of(p, part);
        let (cx, jsx) = (self.cx, &self.jsx);
        let default = default_tag(p, part);
        let kind = kind(p, part, cx.doc.node(node).role() == Some("link"));
        let mut attrs = own.to_vec();
        match default {
            "button" if p != Primitive::Tooltip => attrs.extend(button(cx, jsx, node, kind)),
            _ => {
                let native = captured_tag(jsx, node, default).as_deref() == Some("button");
                let knows = !matches!(kind, Kind::Frame | Kind::Content) && default != "button";
                if native && knows {
                    attrs.push("nativeButton".to_owned());
                }
                // Where another library put it and what it is called there.
                let theirs = cx.doc.node(node).attrs.keys().map(String::as_str);
                let theirs: Vec<&str> = theirs.filter(|a| of_a_library(a)).collect();
                attrs.extend(part_with(cx, jsx, node, default, kind, (&theirs, &[])));
            }
        }
        let disabled = cx.doc.node(node).aria_bool("aria-disabled") == Some(true);
        if disabled && matches!(kind, Kind::Control | Kind::Link) {
            attrs.push("disabled".to_owned());
        }
        let children = jsx.children(node, 1);
        element(&name, &attrs, Some(inside.unwrap_or(&children)), 0)
    }

    /// The markup of the part of the page the component stands for.
    pub fn region(&self, indent: usize) -> String {
        match &self.plan.region {
            Region::Element(node) => self.jsx.render(*node, indent),
            Region::Span(parent, places) => self.jsx.some_children(*parent, places.clone(), indent),
        }
    }

    /// [`Draft::region`] as the one element a component returns.
    pub fn one(&self, indent: usize) -> String {
        let markup = self.region(indent);
        let pad = "  ".repeat(indent);
        let begins = |l: &&str| {
            let line = l.strip_prefix(&pad).unwrap_or(l);
            !line.starts_with([' ', '>']) && !line.starts_with("</") && !line.starts_with("/>")
        };
        // Lines at its own indent that begin something; the last line of an expression does not.
        let all = markup
            .lines()
            .filter(begins)
            .filter(|l| !l.trim_start().starts_with(')'));
        let one = all.count() == 1 && markup.trim_start().starts_with('<');
        if one {
            return markup;
        }
        format!("{pad}<>\n{}{pad}</>\n", self.region(indent + 1))
    }

    /// The component. `markup`: what it returns, at an indent of two.
    pub fn finish(self, name: &str, markup: &str) -> Comp {
        let mut source = String::new();
        if !self.hooks.is_empty() {
            let hooks: Vec<&str> = self.hooks.iter().copied().collect();
            source.push_str(&format!("import {{ {} }} from 'react'\n", hooks.join(", ")));
        }
        for (p, names) in &self.ui {
            source.push_str(&import_line(*p, names));
        }
        source.push_str(&self.above);
        let props: Vec<(String, String)> =
            self.cx.needs.get(&self.m.id).cloned().unwrap_or_default();
        let takes = match &props[..] {
            [] => String::new(),
            all => {
                let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
                let types: Vec<String> = all.iter().map(|(n, t)| format!("{n}: {t}")).collect();
                format!("{{ {} }}: {{ {} }}", names.join(", "), types.join("; "))
            }
        };
        source.push('\n');
        if let Some(about) = &self.about {
            source.push_str(&format!("/** {about} */\n"));
        }
        source.push_str(&format!("export function {name}({takes}) {{\n"));
        for line in &self.before {
            source.push_str(&format!("  {line}\n"));
        }
        source.push_str(&format!("  return (\n{markup}  )\n}}\n"));
        Comp {
            source,
            interactive: !self.hooks.is_empty(),
            ui: self.ui.keys().copied().collect(),
            gaps: self.gaps,
            props,
            ..Default::default()
        }
    }
}

/// Attributes that another library keeps on its own parts.
fn of_a_library(attribute: &str) -> bool {
    let Some(data) = attribute.strip_prefix("data-") else {
        return false;
    };
    matches!(
        data,
        "side" | "align" | "orientation" | "placement" | "disabled" | "highlighted"
    ) || [
        "radix-",
        "headlessui",
        "floating-ui",
        "popper",
        "reach-",
        "melt-",
        "bits-",
    ]
    .iter()
    .any(|library| data.starts_with(library))
}

/// What a part is to its control.
fn kind(p: Primitive, part: &str, link: bool) -> Kind {
    match (p, part) {
        (Primitive::NavigationMenu, "Item") => Kind::Frame,
        (Primitive::Checkbox, "Root") | (Primitive::Toggle, "") => Kind::Control,
        (_, "Trigger" | "SubmenuTrigger") if link => Kind::Link,
        (_, "Trigger" | "SubmenuTrigger" | "Input" | "Control" | "Close") => Kind::Control,
        (_, "Item" | "CheckboxItem" | "RadioItem" | "RadioRoot") => Kind::Control,
        (_, "LinkItem" | "Link") => Kind::Link,
        (_, "Popup" | "Content" | "Backdrop") => Kind::Content,
        _ => Kind::Frame,
    }
}

/// The element Base UI renders a part as.
fn default_tag(p: Primitive, part: &str) -> &'static str {
    match (p, part) {
        (Primitive::NavigationMenu, "Item") => "li",
        (Primitive::NavigationMenu, "List") => "ul",
        (_, "Trigger" | "Close") | (Primitive::Toggle, "") => "button",
        (_, "Input" | "Control") => "input",
        (_, "LinkItem" | "Link") => "a",
        (_, "Title") => "h2",
        (_, "Description") => "p",
        (_, "Label") => "label",
        (Primitive::Checkbox | Primitive::RadioGroup, "Root" | "RadioRoot") => "span",
        _ => "div",
    }
}
