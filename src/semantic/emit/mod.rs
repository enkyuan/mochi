//! TSX emitters. Direct Base UI primitives appear only in `src/components/ui/`;
//! compositions import those wrappers, carry typed props and data modules, and
//! keep behavior the original implemented by hand and Base UI does not provide
//! (route-change close, media-query close, accordion reset) as explicit app code.
mod calls;
mod choice;
mod disclosure;
mod draft;
mod effects;
mod items;
mod jsx;
mod naming;
mod patterns;
mod plan;
mod popup;
mod region;
mod ts;
mod ui;

use super::PageAnalysis;
use super::patterns::Primitive;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub use jsx::{
    OriginalClasses, P_CLOSERS, StyleBridge, attr_value, element_props, inline_style_props,
    is_script_hook, jsx_text, paragraph_holds_block, prop_key, style_key,
    ts_string as ts_string_lit,
};
pub use ts::kebab;
pub use ui::{is_wrapper_name as is_wrapper, wrapper_name};

/// The attribute of a button that does something itself while that lasts.
pub(crate) use choice::flag_attribute;

#[derive(Debug, Clone, Serialize)]
pub struct EmittedComponent {
    pub match_id: usize,
    pub primitive: Primitive,
    pub name: String,
    pub name_source: String,
    pub file: String,
    pub data_file: Option<String>,
    /// Other matches rendered by the same component (identical repeated usage).
    pub also_matches: Vec<usize>,
    pub gaps: Vec<String>,
    /// The component's own emitted source calls a hook or sets an event handler. This says
    /// nothing about hydration: a composition that only renders `ui` wrappers is false here,
    /// yet its Base UI parts (tab switching, disclosure toggles) still need client code, so
    /// false does not mean it can ship without JavaScript.
    #[serde(skip)]
    pub interactive: bool,
}

/// A composition the page calls with arguments: where the call goes, what it passes and which
/// captured nodes the page leaves out because the component renders them. Each writer spells
/// the call; `PageBody.{jsx,hooks,imports}` are the TanStack page's spelling of the same list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub match_id: usize,
    /// The component's name, as in [`EmittedComponent::name`].
    pub component: String,
    /// The captured node the call replaces.
    pub node: crate::semantic::ir::NodeId,
    /// Arguments in call order.
    pub props: Vec<(String, PropValue)>,
    /// Captured nodes the page drops (a dialog's popup, which the component portals).
    pub removes: Vec<crate::semantic::ir::NodeId>,
}

/// An argument of a [`Placement`]. Neither kind is a function: no page state cell is passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropValue {
    /// A TypeScript expression built from the capture (`{ products: null }`).
    Literal(String),
    /// A value the framework supplies at run time; each writer spells it.
    Intrinsic(Intrinsic),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intrinsic {
    /// The current route's path. Only the TanStack page binds it to the router hook (D12); under
    /// document loads (D05) the Next.js and Astro writers pass the captured route path as a
    /// literal, so their views hold no page hook.
    RoutePathname,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupComponent {
    pub name: String,
    pub file: String,
    pub instances: Vec<crate::semantic::ir::NodeId>,
    pub props: Vec<String>,
    pub name_source: String,
}

/// The page body with Base UI compositions and repeated components in place.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PageBody {
    /// Children of `<body>` as TSX (indented for a fragment inside `return ( .. )`).
    pub jsx: String,
    /// Hook statements the page component needs: TanStack's binding of each intrinsic the
    /// placements pass (`useRouterState` for the route pathname).
    pub hooks: Vec<String>,
    /// Import lines the body and hooks need (components, hooks, types).
    pub imports: Vec<String>,
    /// Components rendered in place, by name.
    pub placed: Vec<String>,
    /// Compositions the page calls with arguments, in the order they were committed. Seeded
    /// compositions and repeated-structure components take none and are not listed.
    #[serde(skip)]
    pub placements: Vec<Placement>,
    /// Patterns whose component exists but could not be put in the page, with the reason.
    pub unplaced: Vec<(usize, String)>,
    /// Elements of the body.
    pub elements: usize,
    /// Elements rendered by a composition or a repeated-structure component.
    pub covered_elements: usize,
    /// Elements left as plain markup.
    pub raw_elements: usize,
    /// `script`/`style`/`noscript`/`template` elements not emitted.
    pub scripts_omitted: usize,
    /// Every element deliberately not emitted from the body, by reason.
    pub elements_dropped: std::collections::BTreeMap<String, usize>,
    /// Element nodes rendered by a composition or repeated-structure component.
    #[serde(skip)]
    pub covered_nodes: BTreeSet<crate::semantic::ir::NodeId>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Skipped {
    pub match_id: usize,
    pub primitive: Primitive,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Emitted {
    /// Project-relative path -> file contents.
    pub files: BTreeMap<String, String>,
    pub components: Vec<EmittedComponent>,
    pub skipped: Vec<Skipped>,
    pub group_components: Vec<GroupComponent>,
    /// Extractable repeated structures not emitted, with the reason (e.g. a name already taken).
    pub skipped_groups: Vec<String>,
    pub ui_primitives: BTreeSet<Primitive>,
    pub inline_style_attributes_dropped: usize,
    pub state_classes_dropped: BTreeSet<String>,
    pub svg_subtrees: usize,
    pub custom_elements: BTreeSet<String>,
    pub custom_attributes: usize,
    pub page: Option<PageBody>,
    /// Matches the project renders as components: in the page, or inside another component. The
    /// markup of every other match is plain, in the state the capture shows.
    #[serde(skip)]
    pub placed_matches: BTreeSet<usize>,
    /// Windows of the browser's own, which buttons of the page tell it to open.
    #[serde(skip)]
    pub native: BTreeSet<usize>,
    /// The element that says which member of such a component is on, by match, and the attribute
    /// it says it in: something outside the members looks different with each.
    #[serde(skip)]
    pub signs: BTreeMap<usize, (crate::semantic::ir::NodeId, &'static str)>,
    /// What a component puts at the end of the page although the page has it somewhere else.
    #[serde(skip)]
    pub portaled: BTreeSet<crate::semantic::ir::NodeId>,
}

pub struct EmitOptions<'a> {
    pub style: &'a dyn StyleBridge,
    /// Directory segment for components and data (`src/components/<ns>/`); empty for none.
    pub namespace: &'a str,
    /// Also render the page body with patterns and repeated components in place.
    pub page: bool,
    /// Maps an asset URL as written in the capture (`src`, `srcset`, `poster`) to the path the
    /// assembled project serves it from; `None` keeps the value.
    pub urls: Option<jsx::UrlMap<'a>>,
    /// The number of the page, when the project's sources are laid out afterwards
    /// (`project::outline`): every element says which captured one it is, and blocks that the
    /// page repeats are written out.
    pub marks: Option<usize>,
}

impl Default for EmitOptions<'_> {
    fn default() -> Self {
        EmitOptions {
            style: &OriginalClasses,
            namespace: "",
            page: false,
            urls: None,
            marks: None,
        }
    }
}

/// Emit `components/ui`, compositions and data modules for the recognized patterns.
pub fn emit(analysis: &PageAnalysis, options: &EmitOptions<'_>) -> Emitted {
    patterns::emit(analysis, options)
}
