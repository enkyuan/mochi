//! Component names for emitted compositions: `data-component` of the nearest
//! element, else the root's BEM class block, else the accessible name, else the
//! `id` of the one panel it opens; never an index or a hash. Returns the name
//! with the evidence it came from.
use super::ts::join_words;
use crate::semantic::ir::Doc;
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
            && crate::semantic::components::words(id)
                .iter()
                .any(|w| w.len() >= 3)
    })
}

pub fn component_name(doc: &Doc, m: &Match) -> Option<(String, String)> {
    let root = doc.node(m.root);
    let own = std::iter::once(m.root)
        .chain(doc.ancestors(m.root))
        .find_map(|n| {
            doc.node(n)
                .attr("data-component")
                .map(|d| (d.to_owned(), n))
        });
    let class = root
        .classes
        .iter()
        .filter(|c| {
            !crate::semantic::components::is_state_class(c)
                && !crate::semantic::components::is_utility_class(c)
        })
        .max_by_key(|c| c.len())
        .cloned();
    let n = noun(m.primitive);
    // `faq-accordion` needs no second noun, `faq` does.
    let with_noun = |c: &str| {
        let words = crate::semantic::components::words(c);
        let describing = words
            .last()
            .is_some_and(|w| SELF_DESCRIBING.contains(&w.as_str()));
        if describing {
            join_words(&[c])
        } else {
            join_words(&[c, n])
        }
    };
    let (base, source): (String, String) = if let Some((dc, _)) = own {
        let label = m.label.clone().unwrap_or_default();
        (
            join_words(&[&dc, &label, n]),
            format!(
                "data-component `{dc}`{}",
                if label.is_empty() {
                    String::new()
                } else {
                    format!(" + accessible name `{label}`")
                }
            ),
        )
    } else if let Some(c) = class.filter(|c| c.len() >= 3) {
        (with_noun(&c), format!("root class `{c}`"))
    } else if let Some(label) = m.label.clone().filter(|l| !l.is_empty()) {
        (
            join_words(&[&label, n]),
            format!("accessible name `{label}`"),
        )
    } else {
        let id = panel_id(doc, m)?;
        (with_noun(id), format!("panel id `{id}`"))
    };
    let valid = base.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && base.chars().all(|c| c.is_ascii_alphanumeric());
    valid.then_some((base, source))
}
