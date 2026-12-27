//! Component names for emitted compositions: `data-component` of the nearest
//! element, else the root's BEM class block, else the accessible name, else the
//! `id` of the one panel it opens, else a heading above it, else what it says
//! first, else what stands around it; never an index or a hash. A button and what
//! it opens go by their accessible name before the class, which is that of any
//! button on the page. Every name comes with its evidence.
use super::ts::join_words;
use super::ui::is_wrapper_name;
use crate::semantic::components::{
    is_component_name, is_latin, is_state_class, is_utility_class, words,
};
use crate::semantic::ir::{Doc, Node, NodeId, is_blank};
use crate::semantic::patterns::{Match, Primitive};

fn noun(p: Primitive) -> &'static str {
    match p {
        Primitive::Tabs => "Tabs",
        Primitive::ToggleGroup => "ToggleGroup",
        Primitive::Toggle => "Toggle",
        Primitive::Accordion => "Accordion",
        Primitive::Collapsible => "Collapsible",
        Primitive::Dialog => "Dialog",
        Primitive::AlertDialog => "AlertDialog",
        Primitive::NavigationMenu => "NavigationMenu",
        Primitive::Switch => "Switch",
        Primitive::Checkbox => "Checkbox",
        Primitive::RadioGroup => "RadioGroup",
        Primitive::Popover => "Popover",
        Primitive::Tooltip => "Tooltip",
        Primitive::Menu => "Menu",
        Primitive::Menubar => "Menubar",
        Primitive::Select => "Select",
        Primitive::Combobox => "Combobox",
        Primitive::Field => "Field",
        Primitive::Button => "Button",
    }
}

/// Words that already say what the component is, so the noun is not appended.
const SELF_DESCRIBING: &[&str] = &[
    "sheet",
    "modal",
    "dialog",
    "drawer",
    "tabs",
    "menu",
    "accordion",
    "switch",
    "toggle",
    "collapsible",
    "popover",
    "tooltip",
];

/// The `id` of what a control with a single panel opens, when a person chose it: a generated one
/// (`radix-:r3:`, `panel-2`) holds a digit or a colon.
fn panel_id<'a>(doc: &'a Doc, m: &Match) -> Option<&'a str> {
    let mut panels = m
        .parts
        .iter()
        .filter(|p| matches!(p.part.as_str(), "Panel" | "Popup"));
    let (panel, None) = (panels.next()?, panels.next()) else {
        return None;
    };
    doc.node(panel.node).attr("id").filter(|id| {
        id.chars()
            .all(|c| c.is_ascii_alphabetic() || matches!(c, '-' | '_'))
            && words(id).iter().any(|w| w.len() >= 3)
    })
}

/// A name and what it was read from.
pub type Name = (String, String);

/// The names a match can go by, best first.
#[derive(Default)]
pub struct Names {
    /// What the pattern itself is called.
    pub own: Option<Name>,
    /// After the headings it stands under, what its first members say and the elements around it.
    pub others: Vec<Name>,
}

impl Names {
    pub fn iter(&self) -> impl Iterator<Item = &Name> {
        self.own.iter().chain(&self.others)
    }
}

pub fn names(doc: &Doc, m: &Match) -> Names {
    let own = component_name(doc, m).and_then(|name| qualified(doc, m, name));
    let noun = noun(m.primitive);
    let headings = headings(doc, m);
    let of_heading = |text: &String, rest: &str| {
        let source = format!("heading `{text}` above it");
        (join_words(&[text, rest]), source)
    };
    let mut others: Vec<Name> = headings.iter().map(|h| of_heading(h, noun)).collect();
    if let Some((own, _)) = &own {
        others.extend(headings.iter().map(|h| of_heading(h, own)));
    }
    if let Some(said) = first_words(doc, m) {
        let source = format!("what it says first, `{said}`");
        others.push((join_words(&[&said, noun]), source));
    }
    let own_words = own.as_ref().map_or(noun, |(name, _)| name);
    others.extend(around(doc, m.root).into_iter().map(|around| {
        let source = format!("the `{around}` it stands in");
        (join_words(&[&around, own_words]), source)
    }));
    others.retain(|(name, _)| is_component_name(name) && !is_wrapper_name(name));
    Names { own, others }
}

/// What the elements around a match are called, nearest first, out to the landmark they stand in.
fn around(doc: &Doc, id: NodeId) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for around in doc.ancestors(id) {
        let n = doc.node(around);
        let mut classes = n.classes.iter();
        let class = classes.find(|c| c.len() >= 3 && !is_state_class(c) && !is_utility_class(c));
        let called = n.attr("data-component").or(class.map(String::as_str));
        out.extend(called.map(str::to_owned));
        let landmark = ["main", "header", "footer", "nav", "aside"];
        if landmark.contains(&n.tag.as_str()) {
            out.push(n.tag.clone());
        }
    }
    out
}

/// A name that is a ui wrapper's gets the nearest named ancestor in front.
fn qualified(doc: &Doc, m: &Match, (name, source): Name) -> Option<Name> {
    if !is_wrapper_name(&name) {
        return Some((name, source));
    }
    let of = |around: String| {
        let name = join_words(&[&around, &name]);
        let source = format!("{source}, qualified by ancestor `{around}`");
        (name, source)
    };
    let mut names = around(doc, m.root).into_iter().map(of);
    names.find(|(name, _)| is_component_name(name) && !is_wrapper_name(name))
}

fn component_name(doc: &Doc, m: &Match) -> Option<Name> {
    // A lone toggle is its own root's only content: what the root does not say, it does.
    let toggle = m.parts.iter().filter(|_| m.primitive == Primitive::Toggle);
    let elements: Vec<&Node> = std::iter::once(m.root)
        .chain(toggle.map(|p| p.node))
        .map(|n| doc.node(n))
        .collect();
    let label = m.label.clone().or_else(|| elements.last()?.name.clone());
    let label = label.filter(|l| !words(l).is_empty());
    let own = std::iter::once(m.root)
        .chain(doc.ancestors(m.root))
        .find_map(|n| doc.node(n).attr("data-component"));
    let class = elements.iter().find_map(|n| {
        let named = n.classes.iter();
        named
            .filter(|c| !is_state_class(c) && !is_utility_class(c))
            .max_by_key(|c| c.len())
            .filter(|c| c.len() >= 3)
    });
    let n = noun(m.primitive);
    // `faq-accordion` needs no second noun, `faq` does.
    let with_noun = |c: &str| {
        let words = words(c);
        let describing = words
            .last()
            .is_some_and(|w| SELF_DESCRIBING.contains(&w.as_str()) || *w == n.to_lowercase());
        if describing {
            join_words(&[c])
        } else {
            join_words(&[c, n])
        }
    };
    let mut names: Vec<Name> = Vec::new();
    if let Some(dc) = own {
        let mut source = format!("data-component `{dc}`");
        if let Some(label) = &label {
            source.push_str(&format!(" + accessible name `{label}`"));
        }
        let label = label.as_deref().unwrap_or_default();
        names.push((join_words(&[dc, label, n]), source));
    }
    let said = |label: &String| format!("accessible name `{label}`");
    // What the words of another script sound like says less than a class does.
    let clear = label.as_ref().filter(|l| is_latin(l));
    if let Some(label) = clear.filter(|l| goes_by_its_words(m, l)) {
        names.push((with_noun(label), said(label)));
    }
    names.extend(class.map(|c| (with_noun(c), format!("root class `{c}`"))));
    names.extend(clear.map(|label| (join_words(&[label, n]), said(label))));
    names.extend(panel_id(doc, m).map(|id| (with_noun(id), format!("panel id `{id}`"))));
    names.extend(label.map(|label| (with_noun(&label), said(&label))));
    // A label can begin with a digit, which a component cannot.
    names.into_iter().find(|(name, _)| is_component_name(name))
}

/// Is the control called after what it says?
fn goes_by_its_words(m: &Match, label: &str) -> bool {
    let of_words = match m.primitive {
        Primitive::AlertDialog
        | Primitive::Button
        | Primitive::Checkbox
        | Primitive::Combobox
        | Primitive::Field
        | Primitive::Menu
        | Primitive::Menubar
        | Primitive::Popover
        | Primitive::RadioGroup
        | Primitive::Select
        | Primitive::Tooltip => true,
        // The class of one that a script of the page renders is the name its authors gave it.
        Primitive::Dialog => m.js.as_ref().is_none_or(|js| js.state.is_none()),
        _ => false,
    };
    of_words && (1..=MAX_WORDS).contains(&words(label).len())
}

/// More words than this are a sentence, not a name.
const MAX_WORDS: usize = 4;

/// The headings a match stands under, nearest first, out to the landmark around it.
fn headings(doc: &Doc, m: &Match) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut inside = m.root;
    for around in doc.ancestors(m.root) {
        let children = doc.element_children(around);
        let before: Vec<NodeId> = children.take_while(|c| *c != inside).collect();
        let tag = doc.node(around).tag.as_str();
        // The title right above it; in a section also one with an introduction under it.
        let title = before
            .iter()
            .rev()
            .find_map(|c| title(doc, *c))
            .or_else(|| {
                let mut all = before.iter().flat_map(|c| doc.descendants(*c));
                let first = all.find(|n| doc.node(*n).role() == Some("heading"));
                first.filter(|_| matches!(tag, "section" | "article"))
            });
        if let Some(title) = title {
            let text = doc.visible_text(title, 60);
            let len = words(&text).len();
            if (1..=MAX_WORDS).contains(&len) && !out.contains(&text) {
                out.push(text);
            }
        }
        let landmark = matches!(
            tag,
            "main" | "header" | "footer" | "nav" | "aside" | "dialog" | "body"
        );
        if landmark {
            break;
        }
        inside = around;
    }
    out
}

/// The heading an element is: itself, or the one it holds with at most links and buttons beside it.
fn title(doc: &Doc, id: NodeId) -> Option<NodeId> {
    let heading = |n: &NodeId| doc.node(*n).role() == Some("heading");
    let within: Vec<NodeId> = std::iter::once(id).chain(doc.descendants(id)).collect();
    let mut found = within.iter().copied().filter(heading);
    let (title, None) = (found.next()?, found.next()) else {
        return None;
    };
    let told_by =
        |n: NodeId| n == title || matches!(doc.node(n).role(), Some("link" | "button" | "heading"));
    let elsewhere = within.iter().any(|n| {
        let text = doc.node(*n).text.as_deref();
        text.is_some_and(|t| !is_blank(t)) && !doc.ancestors(*n).any(told_by)
    });
    (!elsewhere).then_some(title)
}

/// The labels of the first members, as many as make a short name.
fn first_words(doc: &Doc, m: &Match) -> Option<String> {
    let members = m
        .parts
        .iter()
        .filter(|p| matches!(p.part.as_str(), "Tab" | "Toggle" | "Trigger"))
        .map(|p| doc.visible_text(p.node, 60));
    let mut said: Vec<String> = Vec::new();
    let mut len = 0;
    for label in m.label.iter().cloned().chain(members) {
        len += words(&label).len();
        if len > MAX_WORDS {
            break;
        }
        said.push(label);
    }
    Some(said.join(" ")).filter(|s| !words(s).is_empty())
}
