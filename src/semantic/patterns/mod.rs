//! Pattern recognition: a rule table over the accessibility tree, computed
//! style and (when the original bundle is available) recovered state machines
//! maps captured controls to Base UI primitives. Every match carries its
//! evidence, a confidence and its gaps; every interactive element no rule
//! accepts is reported as unrecognized with the reason.
mod bind;
mod link;
mod linked;
mod matcher;
mod recorded;
mod rules;
mod turns;

use super::ir::{Doc, NodeId};
use serde::Serialize;
use std::collections::BTreeMap;

pub use bind::spokesman;
pub use bind::{UNLINKED, slug};
pub use link::{Link, Links};
pub use linked::Linked;
pub use matcher::{places_in, recognize};
pub use recorded::{
    Shown, covers, floats, holds_something, is_in_sight, is_shut, placed_by_script,
    shows_something, told,
};
pub use rules::{Candidate, Check, CheckKind, NATIVE_DIALOG, Pred, RULES, RootSel, Rule};

/// The rule of buttons that were seen to take turns: one of them is always on.
pub const TURNS: &str = "recorded.turns";

/// The Base UI primitive a pattern maps to (`@base-ui/react/<module>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Primitive {
    Accordion,
    AlertDialog,
    Button,
    Checkbox,
    Collapsible,
    Combobox,
    Dialog,
    Field,
    Menu,
    Menubar,
    NavigationMenu,
    Popover,
    RadioGroup,
    Select,
    Switch,
    Tabs,
    Toggle,
    ToggleGroup,
    Tooltip,
}

impl Primitive {
    /// The import specifier (`@base-ui/react/tabs`).
    pub fn module(self) -> &'static str {
        match self {
            Self::Accordion => "@base-ui/react/accordion",
            Self::AlertDialog => "@base-ui/react/alert-dialog",
            Self::Button => "@base-ui/react/button",
            Self::Checkbox => "@base-ui/react/checkbox",
            Self::Collapsible => "@base-ui/react/collapsible",
            Self::Combobox => "@base-ui/react/combobox",
            Self::Dialog => "@base-ui/react/dialog",
            Self::Field => "@base-ui/react/field",
            Self::Menu => "@base-ui/react/menu",
            Self::Menubar => "@base-ui/react/menubar",
            Self::NavigationMenu => "@base-ui/react/navigation-menu",
            Self::Popover => "@base-ui/react/popover",
            Self::RadioGroup => "@base-ui/react/radio-group",
            Self::Select => "@base-ui/react/select",
            Self::Switch => "@base-ui/react/switch",
            Self::Tabs => "@base-ui/react/tabs",
            Self::Toggle => "@base-ui/react/toggle",
            Self::ToggleGroup => "@base-ui/react/toggle-group",
            Self::Tooltip => "@base-ui/react/tooltip",
        }
    }
    /// File name of the thin wrapper under `components/ui/`.
    pub fn ui_file(self) -> &'static str {
        match self {
            Self::AlertDialog => "alert-dialog",
            Self::NavigationMenu => "navigation-menu",
            Self::RadioGroup => "radio-group",
            Self::ToggleGroup => "toggle-group",
            other => other.module().rsplit('/').next().unwrap(),
        }
    }
    /// Exported parts of the primitive in Base UI 1.9, used to reject a binder that
    /// names a part that does not exist.
    pub fn parts(self) -> &'static [&'static str] {
        match self {
            Self::Accordion => &["Root", "Item", "Header", "Trigger", "Panel"],
            Self::AlertDialog => &[
                "Root",
                "Trigger",
                "Portal",
                "Backdrop",
                "Viewport",
                "Popup",
                "Title",
                "Description",
                "Close",
            ],
            Self::Button => &[],
            Self::Checkbox => &["Root", "Indicator"],
            Self::Collapsible => &["Root", "Trigger", "Panel"],
            Self::Combobox => &[
                "Root",
                "Label",
                "Value",
                "Input",
                "InputGroup",
                "Trigger",
                "List",
                "Status",
                "Portal",
                "Backdrop",
                "Positioner",
                "Popup",
                "Arrow",
                "Icon",
                "Group",
                "GroupLabel",
                "Item",
                "ItemIndicator",
                "Chips",
                "Chip",
                "ChipRemove",
                "Row",
                "Collection",
                "Empty",
                "Clear",
                "Separator",
            ],
            Self::Dialog => &[
                "Root",
                "Trigger",
                "Portal",
                "Backdrop",
                "Viewport",
                "Popup",
                "Title",
                "Description",
                "Close",
            ],
            Self::Field => &[
                "Root",
                "Label",
                "Error",
                "Description",
                "Control",
                "Validity",
                "Item",
            ],
            Self::Menu => &[
                "Root",
                "Trigger",
                "Portal",
                "Backdrop",
                "Positioner",
                "Popup",
                "Arrow",
                "Viewport",
                "Item",
                "LinkItem",
                "CheckboxItem",
                "CheckboxItemIndicator",
                "RadioGroup",
                "RadioItem",
                "RadioItemIndicator",
                "Group",
                "GroupLabel",
                "SubmenuRoot",
                "SubmenuTrigger",
                "Separator",
            ],
            Self::Menubar => &[],
            Self::NavigationMenu => &[
                "Root",
                "List",
                "Item",
                "Trigger",
                "Content",
                "Link",
                "Icon",
                "Portal",
                "Positioner",
                "Popup",
                "Viewport",
                "Backdrop",
                "Arrow",
            ],
            Self::Popover => &[
                "Root",
                "Trigger",
                "Portal",
                "Positioner",
                "Popup",
                "Arrow",
                "Backdrop",
                "Title",
                "Description",
                "Close",
                "Viewport",
            ],
            Self::RadioGroup => &[],
            Self::Select => &[
                "Root",
                "Label",
                "Trigger",
                "Value",
                "Icon",
                "Portal",
                "Backdrop",
                "Positioner",
                "Popup",
                "List",
                "Item",
                "ItemIndicator",
                "ItemText",
                "Arrow",
                "ScrollDownArrow",
                "ScrollUpArrow",
                "Group",
                "GroupLabel",
                "Separator",
            ],
            Self::Switch => &["Root", "Thumb"],
            Self::Tabs => &["Root", "List", "Tab", "Indicator", "Panel"],
            Self::Toggle => &[],
            Self::ToggleGroup => &[],
            Self::Tooltip => &[
                "Root",
                "Trigger",
                "Portal",
                "Positioner",
                "Popup",
                "Arrow",
                "Provider",
                "Viewport",
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceSource {
    Dom,
    Aria,
    Style,
    Js,
    Structure,
    /// Operating the control showed it.
    Recorded,
}

#[derive(Debug, Clone, Serialize)]
pub struct Evidence {
    pub rule: String,
    pub source: EvidenceSource,
    pub detail: String,
    pub node: Option<NodeId>,
    /// Weight the check contributed (positive supports, negative contradicts).
    pub weight: f32,
}

/// A Base UI part bound to a captured node.
#[derive(Debug, Clone, Serialize)]
pub struct Part {
    pub part: String,
    pub node: NodeId,
    /// Stable item key (tab value, accordion value) and where it came from.
    pub key: Option<String>,
    pub key_source: Option<String>,
    /// Element the part renders as when it is not the primitive's default
    /// (`a` for a link tab, `li` for an accordion item, `h3` for a header).
    pub render_as: Option<String>,
}

/// How the state of the pattern is owned.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum StateModel {
    /// Base UI owns the state; `default` is the value observed in the capture.
    Uncontrolled {
        default: Option<String>,
        observed_from: String,
    },
    /// The original keeps the state in a component; others move it too.
    Controlled {
        state: String,
        /// The initial value as the bundle writes it (a literal); `None` when it is a prop or
        /// an expression.
        initial: Option<String>,
        /// What the capture showed (the value at the captured instant).
        observed: Option<String>,
        moved_by_others: Vec<String>,
    },
    /// No state at all (a static pattern).
    Static,
}

/// Original-bundle facts attached to a match.
#[derive(Debug, Clone, Serialize)]
pub struct JsBinding {
    pub file: String,
    pub state: Option<usize>,
    pub description: Vec<String>,
    /// Behaviors the original implemented by hand that the primitive provides.
    pub provided_by_primitive: Vec<String>,
    /// Behaviors the original has that the primitive does not: kept as app code.
    pub app_code: Vec<String>,
}

/// A tip of a control, as it was seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tip {
    pub control: NodeId,
    pub surface: NodeId,
    /// Its place in [`Doc::states`].
    pub state: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Match {
    pub id: usize,
    pub primitive: Primitive,
    pub rule: String,
    pub root: NodeId,
    pub label: Option<String>,
    pub parts: Vec<Part>,
    pub props: BTreeMap<String, String>,
    pub state: StateModel,
    pub confidence: f32,
    pub evidence: Vec<Evidence>,
    pub gaps: Vec<String>,
    pub js: Option<JsBinding>,
    /// The match whose window this button opens as well: that one has a button of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opens: Option<usize>,
    /// What stands beside a control while the pointer is on it, where a click does something else.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tips: Vec<Tip>,
    /// What tabs or toggles show, where only its position ties it to them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linked: Option<Linked>,
    /// What operating its controls showed, one state per member at most.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<Shown>,
}

impl Match {
    /// What each member of an accordion or of tabs shows, by its key, where that is an element of
    /// its own.
    pub fn panels(&self) -> Vec<(Option<&String>, NodeId)> {
        let named = |name: &'static str| self.parts.iter().filter(move |p| p.part == name);
        let panels: Vec<&Part> = named("Panel").collect();
        match self.primitive {
            Primitive::Accordion => {
                let keys = named("Item").chain(named("Trigger").filter(|t| t.key.is_some()));
                let keys = keys.map(|p| p.key.as_ref());
                keys.zip(panels).map(|(key, p)| (key, p.node)).collect()
            }
            Primitive::Collapsible => panels.iter().map(|p| (None, p.node)).collect(),
            Primitive::Tabs if panels.len() > 1 => {
                panels.iter().map(|p| (p.key.as_ref(), p.node)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Is a member of the control on, or open, in the page at rest? Most say so themselves.
    pub fn is_on(&self, doc: &Doc, member: &Part) -> bool {
        let said = match self.primitive {
            Primitive::Tabs => "aria-selected",
            Primitive::ToggleGroup => "aria-pressed",
            Primitive::RadioGroup => "aria-checked",
            _ => "aria-expanded",
        };
        let said = doc.node(member.node).aria_bool(said);
        said.unwrap_or_else(|| match self.primitive {
            Primitive::Accordion | Primitive::Collapsible => {
                let named = |name: &'static str| self.parts.iter().filter(move |p| p.part == name);
                let at = named("Trigger").position(|p| p.node == member.node);
                let panel = at.and_then(|at| named("Panel").nth(at)).map(|p| p.node);
                panel.is_some_and(|p| p < doc.at_rest && is_in_sight(doc, p))
            }
            _ => self.rule == TURNS && self.props.get("defaultValue") == member.key.as_ref(),
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Unrecognized {
    pub node: NodeId,
    pub tag: String,
    pub role: Option<String>,
    pub name: Option<String>,
    pub reason: String,
    /// Rules that matched part of their evidence: `(rule, why it was rejected)`.
    pub near_misses: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Recognition {
    pub matches: Vec<Match>,
    pub unrecognized: Vec<Unrecognized>,
    /// Interactive elements (buttons, links, inputs, role-based controls) in the page.
    pub controls: usize,
    /// Controls that belong to a recognized match, by primitive.
    pub controls_by_primitive: BTreeMap<Primitive, usize>,
    /// Native links and other controls with no Base UI counterpart.
    pub native: usize,
    pub ambiguous_links: usize,
}
