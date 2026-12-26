//! One emitter per recognized pattern. Each returns the component source, an
//! optional typed data module, the `ui` primitives it imports and its gaps.
//! Nothing here invents content: text, links and keys come from the capture;
//! behavior comes from recovered state machines; what is neither stays a gap.
use super::choice;
use super::draft::Draft;
use super::effects::{Says, Tables};
use super::jsx::{Jsx, prop};
use super::naming::names;
use super::plan::{self, do_the_same};
use super::popup;
use super::region::{Plan, Region};
use super::ts::{ex_ts, ident, kebab, ts_string, type_name};
use super::ui::{self, wrapper_name};
use super::{
    EmitOptions, Emitted, EmittedComponent, Intrinsic, PageBody, Placement, PropValue, Skipped,
};
use crate::semantic::PageAnalysis;
use crate::semantic::ir::{Doc, Node, NodeId, collapse_ws};
use crate::semantic::js::{EffectFact, Ex, JsFacts, Lit, StateEffect, StateId};
use crate::semantic::patterns::{Linked, Links, Match, Part, Primitive, StateModel, UNLINKED};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Default)]
pub(super) struct Comp {
    pub source: String,
    pub data: Option<(String, String)>,
    pub ui: BTreeSet<Primitive>,
    pub gaps: Vec<String>,
    /// Props the component requires from its caller (name, TypeScript type).
    pub props: Vec<(String, String)>,
    /// The emitter wrote state, an effect or an event handler into `source`.
    pub interactive: bool,
}

pub(super) struct Cx<'a> {
    pub a: &'a PageAnalysis,
    pub doc: &'a Doc,
    links: Links,
    opts: &'a EmitOptions<'a>,
    names: BTreeMap<usize, String>,
    /// What each match becomes, by its id.
    pub plans: BTreeMap<usize, Plan>,
    /// Props that a component takes for others in it, by the id of its match.
    pub needs: BTreeMap<usize, Vec<(String, String)>>,
    /// Outermost elements that a component writes -> its name and its call, which stands at the
    /// first of them; empty for the others.
    group_calls: HashMap<NodeId, (String, String)>,
    /// Texts beside these.
    group_texts: BTreeSet<NodeId>,
    /// Elements that a component writes in another place.
    moved: BTreeSet<NodeId>,
    /// Attributes by which the browser operates a window it has itself.
    commands: Vec<(NodeId, String)>,
    state_classes: BTreeSet<String>,
    /// Nested match id -> nodes inside it whose click closes the enclosing dialog.
    nested_closers: HashMap<usize, Vec<NodeId>>,
    /// Dialog match id -> closing elements that cannot be wired (inside repeated-structure components).
    unwired_closers: HashMap<usize, Vec<NodeId>>,
    stats: std::rc::Rc<std::cell::RefCell<super::jsx::Stats>>,
    /// Route namespace: components live in `src/components/<ns>/`, data in `src/data/<ns>/`.
    ns: String,
    /// `id`s that links and labels of the page refer to.
    targets: BTreeSet<&'a str>,
}

impl<'a> Cx<'a> {
    fn comp_path(&self, name: &str) -> String {
        if self.ns.is_empty() {
            format!("src/components/{}.tsx", kebab(name))
        } else {
            format!("src/components/{}/{}.tsx", self.ns, kebab(name))
        }
    }
    fn comp_import(&self, name: &str) -> String {
        if self.ns.is_empty() {
            format!("@/components/{}", kebab(name))
        } else {
            format!("@/components/{}/{}", self.ns, kebab(name))
        }
    }
    fn data_path(&self, name: &str) -> String {
        if self.ns.is_empty() {
            format!("src/data/{}.ts", kebab(name))
        } else {
            format!("src/data/{}/{}.ts", self.ns, kebab(name))
        }
    }
    fn data_import(&self, name: &str) -> String {
        if self.ns.is_empty() {
            format!("@/data/{}", kebab(name))
        } else {
            format!("@/data/{}/{}", self.ns, kebab(name))
        }
    }

    /// Is there no component yet that would be written to the same file?
    fn is_free(&self, name: &str) -> bool {
        let file = kebab(name);
        !self.names.values().any(|taken| kebab(taken) == file)
    }

    pub fn is_part(&self, node: NodeId) -> bool {
        let mut parts = self.a.recognition.matches.iter().flat_map(|m| &m.parts);
        parts.any(|p| p.node == node)
    }

    /// The class strings hold the looks of every state (see [`StyleBridge::translates_states`]).
    fn states(&self) -> bool {
        self.opts.style.translates_states()
    }

    /// Content tied to the control by position alone. It is bound only when the styles can show
    /// each piece in turn: with the captured class names all but one would stay hidden.
    ///
    /// [`StyleBridge::translates_states`]: super::StyleBridge::translates_states
    pub fn linked<'m>(&self, m: &'m Match) -> Option<&'m Linked> {
        m.linked.as_ref().filter(|_| self.states())
    }

    fn jsx(&self) -> Jsx<'a> {
        let mut j = Jsx::new(self.doc, self.opts.style);
        j.overrides = self
            .group_calls
            .iter()
            .map(|(n, (_, call))| (*n, call.clone()))
            .collect();
        j.override_component = self
            .group_calls
            .iter()
            .map(|(n, (name, _))| (*n, name.clone()))
            .collect();
        let gone = self.moved.iter().map(|n| (*n, String::new()));
        j.overrides.extend(gone);
        let gone = self.group_texts.iter().map(|n| (*n, String::new()));
        j.text_slots.extend(gone);
        for (node, attributes) in &self.commands {
            j.extra_attrs
                .entry(*node)
                .or_default()
                .push(attributes.clone());
        }
        j.stats = self.stats.clone();
        j.urls = self.opts.urls;
        // Class tokens the bundle adds or removes with state belong to the primitive's data attributes.
        j.state_classes = self.state_classes.clone();
        j
    }

    /// The same for the component of a match, which writes its own part of the page itself.
    pub fn jsx_of(&self, m: &Match) -> Jsx<'a> {
        let mut j = self.jsx();
        for node in self.plans[&m.id].region.nodes(self.doc) {
            j.overrides.remove(&node);
            j.override_component.remove(&node);
            j.text_slots.remove(&node);
        }
        j
    }

    /// Put the call of a component where the part of the page is that it writes.
    fn call(&mut self, region: &Region, name: &str, call: String) {
        let first = region.call(self.doc);
        for node in region.nodes(self.doc) {
            if self.doc.node(node).is_element() {
                let here = if Some(node) == first { &call } else { "" };
                self.group_calls
                    .insert(node, (name.to_owned(), here.to_owned()));
            } else {
                self.group_texts.insert(node);
            }
        }
    }
}

/// The `id`s the page itself refers to: where its links jump and what its labels name. What a
/// control says about its own parts does not count, a tab that is a link to its panel included.
fn targets(doc: &Doc) -> BTreeSet<&str> {
    fn target(n: &Node) -> Option<&str> {
        let of_control = n.has_attr("aria-controls") || n.has_attr("aria-expanded");
        match n.tag.as_str() {
            "a" | "area" if n.role() == Some("link") && !of_control => {
                n.attr("href")?.rsplit_once('#').map(|(_, id)| id)
            }
            "label" => n.attr("for"),
            _ => None,
        }
    }
    doc.nodes.iter().filter_map(target).collect()
}

pub(super) fn parts<'m>(m: &'m Match, name: &str) -> Vec<&'m Part> {
    m.parts.iter().filter(|p| p.part == name).collect()
}

/// What a node says when it holds nothing but text and inline wrappers.
pub(super) fn plain_label(doc: &Doc, node: NodeId) -> Option<String> {
    let kids = &doc.node(node).children;
    // Only a text of one piece is written from this: it is told exactly, no-break spaces and all.
    let said = if kids.iter().all(|k| doc.node(*k).text.is_some()) {
        collapse_ws(&doc.run_text(kids))
    } else {
        let inline = |tag: &str| matches!(tag, "" | "span" | "b" | "i" | "em" | "strong" | "wbr");
        let simple = |d: NodeId| inline(&doc.node(d).tag);
        if !doc.descendants(node).into_iter().all(simple) {
            return None;
        }
        doc.visible_text(node, 200)
    };
    Some(said).filter(|t| !t.is_empty())
}

pub(super) fn element(
    tag: &str,
    attrs: &[String],
    children: Option<&str>,
    indent: usize,
) -> String {
    let pad = "  ".repeat(indent);
    let short = attrs.iter().map(String::len).sum::<usize>() + tag.len() < 72;
    let open = if attrs.is_empty() {
        format!("<{tag}")
    } else if short {
        format!("<{tag} {}", attrs.join(" "))
    } else {
        format!(
            "<{tag}\n{}{pad}",
            attrs
                .iter()
                .map(|a| format!("{pad}  {a}\n"))
                .collect::<String>()
        )
    };
    let end = if short || attrs.is_empty() {
        " />"
    } else {
        "/>"
    };
    match children {
        None => format!("{pad}{open}{end}\n"),
        Some(c) if c.trim().is_empty() => format!("{pad}{open}{end}\n"),
        Some(c) => format!("{pad}{open}>\n{c}{pad}</{tag}>\n"),
    }
}

/// Attributes Base UI sets on its parts itself; everything else on an element is carried over.
const OWNED: &[&str] = &[
    "tabindex",
    "aria-checked",
    "aria-modal",
    "aria-orientation",
    "aria-haspopup",
    "aria-selected",
    "aria-expanded",
    "aria-pressed",
    "aria-controls",
    "inert",
    "hidden",
];

/// Attributes that say a state. Base UI sets its own as the state changes and a captured value
/// would win over them for good; the ones of other libraries have nothing left that updates them.
const STATE_ATTRS: &[&str] = &[
    "data-open",
    "data-closed",
    "data-panel-open",
    "data-popup-open",
    "data-active",
    "data-pressed",
    "data-checked",
    "data-unchecked",
    "data-hidden",
    "data-selected",
    "data-expanded",
    "data-state",
    "data-headlessui-state",
];

/// What a part is to its control, which decides what else Base UI takes over.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    /// The reader operates it. A click no longer leads away, also where the capture has a link.
    Control,
    /// Operated, and a link that still leads to its page.
    Link,
    /// Shown and hidden by the control.
    Content,
    /// Holds the others. No part refers to it, so what it says of itself is the page's own.
    Frame,
}

/// Attributes of the part that stands for the captured element `node`, without those in `skip`.
///
/// The part renders a `default` element by itself. Where the capture has another one the part
/// renders that through `render`, with the attributes only its tag takes: the part is typed after
/// its own element and refuses them, unless they are among its `props`.
pub(super) fn part_with(
    cx: &Cx<'_>,
    jsx: &Jsx<'_>,
    node: NodeId,
    default: &str,
    kind: Kind,
    (skip, props): (&[&str], &[&str]),
) -> Vec<String> {
    let n = cx.doc.node(node);
    let mut skip: Vec<&str> = OWNED.iter().chain(skip).copied().collect();
    if jsx.style.translates_states() {
        skip.extend(STATE_ATTRS);
        // Says how the content was at the capture.
        if kind == Kind::Content {
            skip.push("aria-hidden");
        }
    }
    // Base UI gives a list of controls its role, and the controls in it theirs.
    let of_controls = |role: &str| {
        matches!(
            role,
            "tablist"
                | "group"
                | "radiogroup"
                | "toolbar"
                | "menubar"
                | "menu"
                | "listbox"
                | "separator"
        )
    };
    if kind != Kind::Frame || n.attr("role").is_some_and(of_controls) {
        skip.push("role");
    }
    // Parts refer to each other by ids of Base UI's own. A name from elsewhere on the page stays.
    if kind != Kind::Frame && !n.attr("id").is_some_and(|id| cx.targets.contains(id)) {
        skip.push("id");
    }
    let label = n.id_refs("aria-labelledby");
    let of_page = |id: &&str| cx.doc.by_id.get(*id).is_some_and(|l| !cx.is_part(*l));
    if !label.iter().all(of_page) {
        skip.push("aria-labelledby");
    }
    if kind == Kind::Control {
        skip.extend(["href", "target", "rel"]);
    }
    if n.tag == "button" {
        skip.push("type");
    }
    match captured_tag(jsx, node, default) {
        Some(tag) => {
            let (mut attrs, own) = jsx.rendered_attributes(node, &skip, props);
            attrs.insert(0, format!("render={{{}}}", tag_with(&tag, &own)));
            attrs
        }
        None => jsx.part_attributes(node, &skip),
    }
}

fn part(cx: &Cx<'_>, jsx: &Jsx<'_>, node: NodeId, default: &str, kind: Kind) -> Vec<String> {
    part_with(cx, jsx, node, default, kind, (&[], &[]))
}

/// [`part`] for a part that renders a `<button>` and has to know when it does not.
pub(super) fn button(cx: &Cx<'_>, jsx: &Jsx<'_>, node: NodeId, kind: Kind) -> Vec<String> {
    let mut attrs = part(cx, jsx, node, "button", kind);
    if captured_tag(jsx, node, "button").is_some() {
        attrs.insert(0, "nativeButton={false}".to_owned());
    }
    attrs
}

/// The tag a part has to render because it is not the `default` one. A `<dialog>` is not kept: it
/// shows only through a script call of its own.
pub(super) fn captured_tag(jsx: &Jsx<'_>, node: NodeId, default: &str) -> Option<String> {
    let keep = |tag: &String| {
        tag != default && !matches!(tag.as_str(), "" | "html" | "body" | "head" | "dialog")
    };
    Some(jsx.tag(node)).filter(keep)
}

fn tag_with(tag: &str, attrs: &[String]) -> String {
    let attrs: String = attrs.iter().map(|a| format!(" {a}")).collect();
    format!("<{tag}{attrs} />")
}

/// Does the element keep its box in the capture? One that is collapsed or transparent does; Base
/// UI's `hidden` on a closed part would take the box away and with it the way it opens.
pub(super) fn laid_out(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    n.style("display").is_some_and(|d| d != "none") && !until_found(doc, node)
}

/// Is the element out of sight until the reader searches the page for its words?
fn until_found(doc: &Doc, node: NodeId) -> bool {
    doc.node(node).attr("hidden") == Some("until-found")
}

pub(super) fn import_line(p: Primitive, names: &BTreeSet<String>) -> String {
    format!(
        "import {{ {} }} from '@/components/ui/{}'\n",
        names.iter().cloned().collect::<Vec<_>>().join(", "),
        p.ui_file()
    )
}

pub(super) fn w(p: Primitive, part: &str) -> String {
    wrapper_name(p, part)
}

pub(super) fn indent_block(s: &str, levels: usize) -> String {
    let pad = "  ".repeat(levels);
    s.lines()
        .map(|l| {
            if l.is_empty() {
                "\n".to_owned()
            } else {
                format!("{pad}{l}\n")
            }
        })
        .collect()
}

/// The same markup so many levels further out.
fn dedent(s: &str, levels: usize) -> String {
    let pad = "  ".repeat(levels);
    s.lines()
        .map(|l| format!("{}\n", l.strip_prefix(&pad).unwrap_or(l)))
        .collect()
}

/// The markup of the part of the page a component stands for, with `element` (written at an
/// indent of two) where the control itself is.
fn in_its_place(
    cx: &Cx<'_>,
    m: &Match,
    jsx: &mut Jsx<'_>,
    root: NodeId,
    element: String,
) -> String {
    let region = &cx.plans[&m.id].region;
    if *region == Region::Element(root) {
        return element;
    }
    jsx.overrides.insert(root, dedent(&element, 2));
    match region {
        Region::Element(node) => jsx.render(*node, 2),
        Region::Span(parent, places) => {
            let inside = jsx.some_children(*parent, places.clone(), 3);
            format!("    <>\n{inside}    </>\n")
        }
    }
}

/// The panel that every tab shows its content in, when operating them showed what that is.
fn shared_panel(doc: &Doc, m: &Match) -> Option<NodeId> {
    let tabs = parts(m, "Tab");
    let named = tabs.iter().map(|t| {
        let mut all = doc.controlled(t.node).into_iter();
        all.find(|p| doc.node(*p).role() == Some("tabpanel"))
    });
    let named: BTreeSet<Option<NodeId>> = named.collect();
    let own = parts(m, "Panel");
    let one = match (named.iter().next().copied().flatten(), &own[..]) {
        (Some(one), _) if named.len() == 1 => Some(one),
        (_, [one]) => Some(one.node),
        _ => None,
    };
    one.filter(|_| !m.shown.is_empty() && tabs.len() > 1 && own.len() < 2)
}

fn tabs(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let doc = cx.doc;
    let tabs = parts(m, "Tab");
    if tabs.is_empty() {
        return Err("no Tab parts".into());
    }
    let plan = &cx.plans[&m.id];
    let mut jsx = cx.jsx_of(m);
    let mut gaps: Vec<String> = m.gaps.iter().chain(&plan.gaps).cloned().collect();
    // Something besides the panels goes with the tab that is on: the component keeps its value.
    let shared = shared_panel(doc, m).filter(|_| cx.linked(m).is_none());
    let keeps = !plan.effects.is_empty() || plan.sign.is_some() || shared.is_some();
    let mut tables = Tables::default();
    if keeps {
        let keys: Vec<String> = tabs.iter().filter_map(|t| t.key.clone()).collect();
        let shown = m.shown.iter().filter_map(|s| s.key.clone()).collect();
        plan.effects
            .write(&mut jsx, &Says::OneOf(&keys, shown), &mut tables);
    }
    if shared.is_some() {
        gaps.retain(|g| !g.contains(UNLINKED));
    }
    let list = parts(m, "List")[0].node;
    let linked = cx.linked(m);
    let root = linked.map_or(parts(m, "Root")[0].node, |l| l.scope);
    let mut items = String::new();
    let mut union = Vec::new();
    let href = |t: &Part| {
        let n = doc.node(t.node);
        Some(jsx.rewrite_url(&n.tag, "href", n.attr("href")?))
    };
    for t in &tabs {
        let key = t.key.clone().ok_or("tab without key")?;
        let label = plain_label(doc, t.node).unwrap_or_else(|| {
            gaps.push(format!(
                "tab `{key}` has non-text content; its data row keeps the text only, the list keeps the captured markup"
            ));
            doc.visible_text(t.node, 200)
        });
        items.push_str(&format!(
            "  {{ value: {}, label: {}{} }},\n",
            ts_string(&key),
            ts_string(&label),
            href(t)
                .map(|h| format!(", href: {}", ts_string(&h)))
                .unwrap_or_default()
        ));
        union.push(key);
    }
    let id = ident(name);
    let ty = type_name(name);
    let data_file = cx.data_path(name);
    let data = format!(
        "// Tab values and labels read from the capture; `value` keys come from {}.\nexport const {id}Items = [\n{items}] as const\n\nexport type {ty}Value = (typeof {id}Items)[number]['value']\n",
        tabs[0].key_source.as_deref().unwrap_or("the capture")
    );
    // Styles are read per captured element, so the tab that was selected carries the selected
    // look: every tab takes the class of the first one that was not.
    let selected_key = m.props.get("defaultValue").cloned();
    let template_tab = tabs
        .iter()
        .find(|t| t.key.is_some() && t.key != selected_key)
        .unwrap_or(&tabs[0]);
    let tab_class = jsx.class_value(template_tab.node);
    let tab_tag = captured_tag(&jsx, tabs[0].node, "button");
    let tab_attrs: Vec<String> = {
        let mut a = vec!["key={tab.value}".to_owned(), "value={tab.value}".to_owned()];
        if !tab_class.is_empty() {
            a.push(format!("className={}", super::jsx::attr_value(&tab_class)));
        }
        if let Some(tag) = &tab_tag {
            let href = href(tabs[0]).map(|_| "href={tab.href}".to_owned());
            a.push("nativeButton={false}".to_owned());
            a.push(format!("render={{{}}}", tag_with(tag, href.as_slice())));
        }
        a
    };
    let panels: Vec<(String, NodeId)> = match linked {
        Some(l) => l
            .groups
            .iter()
            .flat_map(|g| tabs.iter().zip(g))
            .filter_map(|(t, n)| Some((t.key.clone()?, *n)))
            .collect(),
        None if shared.is_some() => Vec::new(),
        None => parts(m, "Panel")
            .iter()
            .filter_map(|p| Some((p.key.clone()?, p.node)))
            .collect(),
    };
    let without_panel = tabs
        .iter()
        .filter(|t| !panels.iter().any(|(k, _)| Some(k) == t.key.as_ref()))
        .count();
    let all_panels = without_panel == 0 || shared.is_some();
    let differing_tab_classes = tabs
        .iter()
        .filter(|t| cx.states() || t.key != selected_key)
        .any(|t| jsx.class_value(t.node) != tab_class);
    if differing_tab_classes && !cx.states() {
        gaps.push("tabs carry different class lists after dropping state classes; the first unselected tab's classes are used".into());
    }
    if cx.states() {
        // Each tab's classes hold both of its looks.
    } else if let Some(sel) = tabs
        .iter()
        .find(|t| t.key.is_some() && t.key == selected_key)
        && jsx.class_value(sel.node) != tab_class
    {
        gaps.push("the selected tab's captured styles differ from the others'; the selected look is not emitted (no state variant is derived from a capture of one state)".into());
    }
    let default = m.props.get("defaultValue").cloned();
    let mut list_attrs = part(cx, &jsx, list, "div", Kind::Frame);
    if plan.sign.is_some() {
        list_attrs.push("data-value={value}".to_owned());
    }
    // One captured element holds the tabs: the list keeps its box (and the tablist role), and the
    // `Root` Base UI needs around it generates none (`display: contents`), so the parent's layout
    // sees the same child as in the capture.
    let root_own: Vec<String> = if root == list {
        vec!["className=\"contents\"".to_owned()]
    } else {
        part(cx, &jsx, root, "div", Kind::Frame)
    };
    let (props_ty, sig, root_extra) = if keeps {
        let more = if all_panels {
            ""
        } else {
            "; children?: ReactNode"
        };
        (
            format!("type Props = {{ defaultValue?: {ty}Value{more} }}"),
            format!(
                "{{ defaultValue = {}{} }}",
                ts_string(&default.clone().unwrap_or_else(|| union[0].clone())),
                if all_panels { "" } else { ", children" }
            ),
            vec![
                "value={value}".to_owned(),
                "onValueChange={setValue}".to_owned(),
            ],
        )
    } else {
        (
            format!(
                "type Props = Omit<ComponentProps<typeof {r}>, 'children'>{extra}",
                r = w(Primitive::Tabs, "Root"),
                extra = if all_panels {
                    ""
                } else {
                    " & { children?: ReactNode }"
                }
            ),
            format!(
                "{{ defaultValue = {}, {}...props }}",
                ts_string(&default.clone().unwrap_or_else(|| union[0].clone())),
                if all_panels { "" } else { "children, " }
            ),
            vec!["defaultValue={defaultValue}".to_owned()],
        )
    };
    let mut root_all = root_own;
    root_all.extend(root_extra);
    if m.props.get("orientation").map(String::as_str) == Some("vertical") {
        root_all.push("orientation=\"vertical\"".to_owned());
    }
    if !keeps {
        root_all.push("{...props}".to_owned());
    }
    // Without the class, which each form writes in its own way, and the script hooks (`data-*`).
    let tab_part = |t: &Part| -> Vec<String> {
        let mut attrs = button(cx, &jsx, t.node, Kind::Link);
        attrs.retain(|a| !a.starts_with("data-") && !a.starts_with("className="));
        attrs
    };
    // What a tab says that is a `{ value, label }` row of the list: at most where it leads.
    let row = |t: &Part| match &tab_tag {
        Some(tag) => {
            let href = href(t).map(|h| format!("href={}", super::jsx::attr_value(&h)));
            let render = format!("render={{{}}}", tag_with(tag, href.as_slice()));
            vec!["nativeButton={false}".to_owned(), render]
        }
        None => Vec::new(),
    };
    // One that holds more than text (an icon, a wrapper) is no row, nor is one with classes or
    // attributes of its own: each tab is then written out as the capture has it.
    let rich_tabs = (cx.states() && differing_tab_classes)
        || tabs.iter().any(|t| {
            doc.element_children(t.node).next().is_some()
                || href(t).is_some() != href(tabs[0]).is_some()
                || tab_part(t) != row(t)
        });
    let list_el = if rich_tabs {
        let mut written = String::new();
        for t in &tabs {
            let key = t.key.clone().ok_or("tab without key")?;
            let mut attrs = vec![prop("value", &key)];
            let own_class = if cx.states() {
                jsx.class_value(t.node)
            } else {
                tab_class.clone()
            };
            if !own_class.is_empty() {
                attrs.push(format!("className={}", super::jsx::attr_value(&own_class)));
            }
            attrs.extend(tab_part(t));
            written.push_str(&element(
                &w(Primitive::Tabs, "Tab"),
                &attrs,
                Some(&jsx.children(t.node, 2)),
                1,
            ));
        }
        element(&w(Primitive::Tabs, "List"), &list_attrs, Some(&written), 0)
    } else {
        let list_children = element(
            &w(Primitive::Tabs, "Tab"),
            &tab_attrs,
            Some("      {tab.label}\n"),
            3,
        );
        element(
            &w(Primitive::Tabs, "List"),
            &list_attrs,
            Some(&format!(
                "  {{{id}Items.map((tab) => (\n{list_children}  ))}}\n"
            )),
            0,
        )
    };
    let mut tab_imports: Vec<&str> = vec!["TabsList", "TabsRoot", "TabsTab"];
    // The list and the panels replace their nodes; everything else in the root stays in place.
    let mut body_jsx = jsx.clone();
    body_jsx.overrides.insert(list, list_el.clone());
    if let Some(panel) = shared {
        tab_imports.push("TabsPanel");
        let mut attrs = vec!["value={value}".to_owned()];
        attrs.extend(part(cx, &jsx, panel, "div", Kind::Content));
        let name = w(Primitive::Tabs, "Panel");
        let markup = element(&name, &attrs, Some(&jsx.children(panel, 1)), 0);
        body_jsx.overrides.insert(panel, markup);
    } else if all_panels {
        tab_imports.push("TabsPanel");
        // The capture holds the panels of tabs that are not selected, so none is unmounted.
        let closed: Vec<NodeId> = panels
            .iter()
            .filter(|(k, _)| Some(k) != selected_key.as_ref())
            .map(|(_, n)| *n)
            .collect();
        let keep_box = cx.states() && closed.iter().any(|n| laid_out(doc, *n));
        for (key, node) in &panels {
            let mut pattrs = vec![prop("value", key)];
            pattrs.extend(part(cx, &jsx, *node, "div", Kind::Content));
            if !closed.is_empty() {
                pattrs.push("keepMounted".into());
            }
            if keep_box {
                pattrs.push("hidden={false}".into());
            }
            body_jsx.overrides.insert(
                *node,
                element(
                    &w(Primitive::Tabs, "Panel"),
                    &pattrs,
                    Some(&jsx.children(*node, 1)),
                    0,
                ),
            );
        }
    } else {
        gaps.push(format!(
            "{without_panel} of {} tabs have no tabpanel in the DOM/ARIA: panel content is supplied by the caller as `children`",
            tabs.len()
        ));
    }
    let mut inner = if root == list {
        indent_block(&list_el, 3)
    } else {
        body_jsx.children(root, 3)
    };
    if !all_panels {
        inner.push_str("      {children}\n");
    }
    let root_el = element(&w(Primitive::Tabs, "Root"), &root_all, Some(&inner), 2);
    let markup = in_its_place(cx, m, &mut body_jsx, root, root_el);
    let source = format!(
        "{react}{imports}import {{ {items_import}type {ty}Value }} from '{file}'\n{tables}\n{props_ty}\n\nexport function {name}({sig}: Props) {{\n{state}  return (\n{markup}  )\n}}\n",
        react = match (keeps, all_panels) {
            (true, true) => "import { useState } from 'react'\n",
            (true, false) => "import { type ReactNode, useState } from 'react'\n",
            (false, true) => "import type { ComponentProps } from 'react'\n",
            (false, false) => "import type { ComponentProps, ReactNode } from 'react'\n",
        },
        tables = tables.source(),
        state = match keeps {
            true => format!("  const [value, setValue] = useState<{ty}Value>(defaultValue)\n"),
            false => String::new(),
        },
        imports = import_line(
            Primitive::Tabs,
            &tab_imports.iter().map(|s| s.to_string()).collect()
        ),
        items_import = if rich_tabs {
            String::new()
        } else {
            format!("{id}Items, ")
        },
        file = cx.data_import(name),
    );
    Ok(Comp {
        source,
        data: Some((data_file, data)),
        ui: [Primitive::Tabs].into(),
        gaps,
        interactive: keeps,
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------

fn toggle_group(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let _doc = cx.doc;
    let plan = &cx.plans[&m.id];
    let mut jsx = cx.jsx_of(m);
    let items = parts(m, "Toggle");
    let keys: Vec<String> = items.iter().filter_map(|t| t.key.clone()).collect();
    let mut tables = Tables::default();
    let shown = m.shown.iter().filter_map(|s| s.key.clone()).collect();
    plan.effects
        .write(&mut jsx, &Says::OneOf(&keys, shown), &mut tables);
    if items.is_empty() {
        return Err("no Toggle parts".into());
    }
    let root = parts(m, "")[0].node;
    let controlled = matches!(m.state, StateModel::Controlled { .. });
    let default = m
        .props
        .get("defaultValue")
        .cloned()
        .unwrap_or_else(|| "[]".into());
    // Toggles replace their nodes; anything else inside the group stays in place.
    let mut group_jsx = jsx.clone();
    for t in &items {
        let key = t.key.clone().ok_or("toggle without key")?;
        let mut attrs = vec![prop("value", &key)];
        attrs.extend(button(cx, &jsx, t.node, Kind::Control));
        group_jsx.overrides.insert(
            t.node,
            element(
                &w(Primitive::Toggle, ""),
                &attrs,
                Some(&jsx.children(t.node, 1)),
                0,
            ),
        );
    }
    let mut root_attrs = part(cx, &jsx, root, "div", Kind::Frame);
    let one = m.props.get("multiple").map(String::as_str) != Some("true");
    let follows = !plan.effects.is_empty() || plan.sign.is_some();
    if cx.linked(m).is_some() || (one && follows) {
        let group = (root, root_attrs, group_jsx.children(root, 1));
        return Ok(switching_group(cx, m, name, &keys, group, (jsx, tables)));
    }
    let body = group_jsx.children(root, 3);
    let ty = type_name(name);
    // The caller may control it with value/onValueChange; the captured selection is the default.
    let multiple = m.props.get("multiple").map(String::as_str) == Some("true");
    root_attrs.push(format!("multiple={{{multiple}}}"));
    root_attrs.push("defaultValue={defaultValue}".to_string());
    root_attrs.push("{...props}".into());
    let props_ty = format!(
        "type Props = Omit<ComponentProps<typeof {g}>, 'children' | 'multiple'>",
        g = w(Primitive::ToggleGroup, "")
    );
    let sig = format!("{{ defaultValue = {default}, ...props }}");
    let _ = controlled;
    let id = ident(name);
    let root_el = element(&w(Primitive::ToggleGroup, ""), &root_attrs, Some(&body), 2);
    let source = format!(
        "import type {{ ComponentProps }} from 'react'\n{ig}{it}\nexport const {id}Values = [{vals}] as const\nexport type {ty}Value = (typeof {id}Values)[number]\n\n{props_ty}\n\n/** {selection} */\nexport function {name}({sig}: Props) {{\n  return (\n{root}  )\n}}\n",
        ig = import_line(
            Primitive::ToggleGroup,
            &[w(Primitive::ToggleGroup, "")].into_iter().collect()
        ),
        it = import_line(
            Primitive::Toggle,
            &[w(Primitive::Toggle, "")].into_iter().collect()
        ),
        vals = keys
            .iter()
            .map(|k| ts_string(k))
            .collect::<Vec<_>>()
            .join(", "),
        selection = if multiple {
            "Multiple selection (the original had several pressed buttons)."
        } else {
            "Single selection (the original had exactly one pressed button)."
        },
        root = in_its_place(cx, m, &mut jsx, root, root_el),
    );
    let mut gaps: Vec<String> = m.gaps.iter().chain(&plan.gaps).cloned().collect();
    gaps.push("the state used by the original to switch the visible content is not part of this component; bind it through value/onValueChange".into());
    Ok(Comp {
        source,
        data: None,
        ui: [Primitive::ToggleGroup, Primitive::Toggle].into(),
        gaps,
        ..Default::default()
    })
}

/// A single-choice toggle group together with what it switches: the component keeps the value and
/// marks the chosen piece with `data-active`, as Base UI marks its own parts. `group` is the
/// captured group element with its attributes and children.
fn switching_group(
    cx: &Cx<'_>,
    m: &Match,
    name: &str,
    keys: &[String],
    (root, mut group_attrs, toggles): (NodeId, Vec<String>, String),
    (mut jsx, tables): (Jsx<'_>, Tables),
) -> Comp {
    let doc = cx.doc;
    let (id, ty) = (ident(name), type_name(name));
    let plan = &cx.plans[&m.id];
    if plan.sign.is_some() {
        group_attrs.push("data-value={value}".to_owned());
    }
    group_attrs.push("value={[value]}".to_owned());
    // Pressing the pressed toggle would empty the value; the group always shows something.
    group_attrs.push(format!(
        "onValueChange={{([next]) => next && setValue(next as {ty}Value)}}"
    ));
    let chosen = m
        .parts
        .iter()
        .filter(|p| p.part == "Toggle")
        .find(|p| doc.node(p.node).aria_bool("aria-pressed") == Some(true))
        .and_then(|p| p.key.clone())
        .unwrap_or_else(|| keys[0].clone());
    for group in cx.linked(m).into_iter().flat_map(|l| &l.groups) {
        for (node, key) in group.iter().zip(keys) {
            let shown = format!("value === {}", ts_string(key));
            let mut skip = STATE_ATTRS.to_vec();
            skip.extend(["aria-hidden", "inert", "hidden"]);
            let mut attrs = jsx.part_attributes(*node, &skip);
            attrs.push(format!("data-active={{{shown} ? '' : undefined}}"));
            // What told the hidden ones apart keeps doing so.
            let hidden = format!("value !== {}", ts_string(key));
            for name in ["aria-hidden", "inert", "hidden"] {
                let on = |n: &NodeId| match name {
                    "aria-hidden" => doc.node(*n).aria_bool(name) == Some(true),
                    _ => doc.node(*n).attr(name).is_some_and(|v| v != "false"),
                };
                if group.iter().any(on) {
                    attrs.push(format!("{name}={{{hidden}}}"));
                }
            }
            let el = element(&jsx.tag(*node), &attrs, Some(&jsx.children(*node, 1)), 0);
            jsx.overrides.insert(*node, el);
        }
    }
    jsx.overrides.insert(
        root,
        element(
            &w(Primitive::ToggleGroup, ""),
            &group_attrs,
            Some(&toggles),
            0,
        ),
    );
    let group = jsx.overrides[&root].clone();
    let body = in_its_place(cx, m, &mut jsx, root, indent_block(&group, 2));
    let source = format!(
        "import {{ useState }} from 'react'\n{ig}{it}{tables}\nexport const {id}Values = [{vals}] as const\nexport type {ty}Value = (typeof {id}Values)[number]\n\n/** Exactly one toggle is pressed; what it stands for is shown beside the group. */\nexport function {name}({{ defaultValue = {chosen} }}: {{ defaultValue?: {ty}Value }}) {{\n  const [value, setValue] = useState<{ty}Value>(defaultValue)\n  return (\n{body}  )\n}}\n",
        ig = import_line(
            Primitive::ToggleGroup,
            &[w(Primitive::ToggleGroup, "")].into_iter().collect()
        ),
        it = import_line(
            Primitive::Toggle,
            &[w(Primitive::Toggle, "")].into_iter().collect()
        ),
        vals = keys
            .iter()
            .map(|k| ts_string(k))
            .collect::<Vec<_>>()
            .join(", "),
        chosen = ts_string(&chosen),
        tables = tables.source(),
    );
    Comp {
        source,
        ui: [Primitive::ToggleGroup, Primitive::Toggle].into(),
        gaps: m.gaps.iter().chain(&plan.gaps).cloned().collect(),
        interactive: true,
        ..Default::default()
    }
}

fn toggle(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let plan = &cx.plans[&m.id];
    let node = parts(m, "")[0].node;
    if !plan.effects.is_empty() {
        let mut draft = Draft::new(cx, m);
        let on = m.props.get("defaultPressed").is_some_and(|v| v == "true");
        draft.state("pressed", &format!("({on})"));
        draft.follow(&Says::flag("pressed", on));
        let own = ["pressed={pressed}", "onPressedChange={setPressed}"].map(str::to_owned);
        draft.put(node, Primitive::Toggle, "", &own);
        let markup = draft.one(2);
        return Ok(draft.finish(name, &markup));
    }
    let jsx = cx.jsx_of(m);
    let attrs = {
        let mut a = button(cx, &jsx, node, Kind::Control);
        a.push(format!(
            "defaultPressed={{{}}}",
            m.props
                .get("defaultPressed")
                .cloned()
                .unwrap_or_else(|| "false".into())
        ));
        a.push("{...props}".into());
        a
    };
    let source = format!(
        "import type {{ ComponentProps }} from 'react'\n{imp}\nexport function {name}(props: ComponentProps<typeof {t}>) {{\n  return (\n{root}  )\n}}\n",
        imp = import_line(
            Primitive::Toggle,
            &[w(Primitive::Toggle, "")].into_iter().collect()
        ),
        t = w(Primitive::Toggle, ""),
        root = element(
            &w(Primitive::Toggle, ""),
            &attrs,
            Some(&jsx.children(node, 3)),
            2
        ),
    );
    Ok(Comp {
        source,
        data: None,
        ui: [Primitive::Toggle].into(),
        gaps: m.gaps.iter().chain(&plan.gaps).cloned().collect(),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------

/// Let `markup` stand where an element is, or where the page has it while a control shows it.
fn put(jsx: &mut Jsx<'_>, node: NodeId, markup: String) {
    let doc = jsx.doc;
    let state = doc.added_by(node).map(|s| &doc.states()[s]);
    let added = state.and_then(|s| Some((s, s.added.iter().find(|a| a.node == node)?)));
    match (added, doc.node(node).parent) {
        (Some((state, added)), Some(parent)) => {
            let at = (parent, popup::after_added(state, added.before));
            jsx.inserts.entry(at).or_default().push(markup);
        }
        _ => {
            jsx.overrides.insert(node, markup);
        }
    }
}

fn disclosure(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let doc = cx.doc;
    let plan = &cx.plans[&m.id];
    let mut jsx = cx.jsx_of(m);
    // Links in here close the enclosing dialog in the original: the dialog hands in `onNavigate`.
    let navigate = m.primitive == Primitive::Accordion && cx.nested_closers.contains_key(&m.id);
    if navigate {
        for n in &cx.nested_closers[&m.id] {
            jsx.extra_attrs
                .insert(*n, vec!["onClick={onNavigate}".to_owned()]);
        }
    }
    let accordion = m.primitive == Primitive::Accordion;
    let p = m.primitive;
    let triggers = parts(m, "Trigger");
    let panels = parts(m, "Panel");
    if triggers.is_empty() || triggers.len() != panels.len() {
        return Err("unequal triggers and panels".into());
    }
    // What the original adds when it opens is not there while it is closed.
    let keep = m.props.contains_key("keepMounted") && panels.iter().any(|p| p.node < doc.at_rest);
    let root = parts(m, "Root")[0].node;
    let mut gaps: Vec<String> = m.gaps.iter().chain(&plan.gaps).cloned().collect();
    // Something besides the panel goes with it: the component keeps its state.
    let keeps = !accordion && !plan.effects.is_empty();
    let opened = m.props.get("defaultOpen").is_some_and(|v| v == "true");
    let mut tables = Tables::default();
    if keeps {
        let says = Says::flag("open", opened);
        plan.effects.write(&mut jsx, &says, &mut tables);
    }
    let id = ident(name);
    let ty = type_name(name);
    let controlled = matches!(m.state, StateModel::Controlled { .. });
    // How a closed panel is kept in the capture: for the search of the browser, with its box
    // (collapsed or transparent), out of the reader's reach while closed, or without any of it.
    let closed: Vec<NodeId> = triggers
        .iter()
        .zip(&panels)
        .filter(|(t, _)| doc.node(t.node).aria_bool("aria-expanded") != Some(true))
        .map(|(_, p)| p.node)
        .filter(|p| *p < doc.at_rest)
        .collect();
    let found = closed.iter().any(|n| until_found(doc, *n));
    let keep_box = cx.states() && keep && !found && closed.iter().any(|n| laid_out(doc, *n));
    let out_of_reach = |n: NodeId| {
        let n = doc.node(n);
        n.has_attr("inert") || n.aria_bool("aria-hidden") == Some(true)
    };
    let closed_inert = keep_box && closed.iter().any(|n| out_of_reach(*n));
    let panel_attrs = |jsx: &Jsx<'_>, node: NodeId| -> Vec<String> {
        let mut v = part(cx, jsx, node, "div", Kind::Content);
        if closed_inert {
            // The function form is told the state: `<section {...panel} inert={!open} />`.
            let element = match v.first().and_then(|a| a.strip_prefix("render={<")) {
                Some(_) => v.remove(0)["render={".len()..].to_owned(),
                None => "<div />}".to_owned(),
            };
            let element = element.trim_end_matches(" />}");
            v.insert(
                0,
                format!(
                    "render={{(panel, {{ open }}) => {element} {{...panel}} inert={{!open}} />}}"
                ),
            );
        }
        // Base UI makes an accordion panel a region and gives this one no role.
        if let Some(role) = doc.node(node).attr("role").filter(|_| !accordion) {
            v.push(format!("role={}", super::jsx::attr_value(role)));
        }
        if found {
            v.push("hiddenUntilFound".into());
        } else if keep {
            v.push("keepMounted".into());
        }
        if keep_box {
            v.push("hidden={false}".into());
        }
        v
    };
    let mut body = String::new();
    let mut keys = Vec::new();
    let mut uses_header = false;
    if accordion {
        let items = parts(m, "Item");
        let mut item_src: HashMap<NodeId, String> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            let key = item.key.clone().ok_or("accordion item without key")?;
            keys.push(key.clone());
            let mut iattrs = vec![prop("value", &key)];
            iattrs.extend(part(cx, &jsx, item.node, "div", Kind::Frame));
            let t = triggers[i];
            let mut tattrs = button(cx, &jsx, t.node, Kind::Control);
            tattrs.sort();
            let trigger_el = element(&w(p, "Trigger"), &tattrs, Some(&jsx.children(t.node, 1)), 0);
            let header = parts(m, "Header")
                .into_iter()
                .find(|h| doc.is_ancestor(h.node, t.node));
            // The trigger (inside its header, when there is one) and the panel replace their
            // nodes; the rest of the item (a wrapper div, a visible link beside the button) stays.
            match header {
                Some(h) => {
                    uses_header = true;
                    let hattrs = part(cx, &jsx, h.node, "h3", Kind::Frame);
                    let header_el = element(
                        &w(p, "Header"),
                        &hattrs,
                        Some(&indent_block(&trigger_el, 1)),
                        0,
                    );
                    jsx.overrides.insert(h.node, header_el);
                }
                None => {
                    jsx.overrides.insert(t.node, trigger_el);
                }
            }
            let panel_el = element(
                &w(p, "Panel"),
                &panel_attrs(&jsx, panels[i].node),
                Some(&jsx.children(panels[i].node, 1)),
                0,
            );
            put(&mut jsx, panels[i].node, panel_el);
            item_src.insert(
                item.node,
                element(&w(p, "Item"), &iattrs, Some(&jsx.children(item.node, 4)), 3),
            );
        }
        // Children of the root that are not items (links beside the accordion) stay in place.
        for &c in &doc.node(root).children {
            match item_src.remove(&c) {
                Some(src) => body.push_str(&src),
                None => body.push_str(&jsx.render(c, 3)),
            }
        }
        if !uses_header {
            gaps.push("the original has no heading around its triggers: Accordion.Header is omitted; runtime behavior of Accordion.Trigger without a Header is not exercised here".into());
        }
    } else {
        let t = triggers[0];
        let mut tattrs = button(cx, &jsx, t.node, Kind::Control);
        tattrs.sort();
        let pattrs = panel_attrs(&jsx, panels[0].node);
        let trigger_el = element(&w(p, "Trigger"), &tattrs, Some(&jsx.children(t.node, 1)), 0);
        if root != t.node && doc.is_ancestor(root, panels[0].node) {
            // Trigger and panel replace their nodes; the rest of the root stays in place.
            let panel_el = element(
                &w(p, "Panel"),
                &pattrs,
                Some(&jsx.children(panels[0].node, 1)),
                0,
            );
            jsx.overrides.insert(t.node, trigger_el);
            put(&mut jsx, panels[0].node, panel_el);
            body.push_str(&jsx.children(root, 3));
        } else {
            body.push_str(&indent_block(&trigger_el, 3));
            body.push_str(&element(
                &w(p, "Panel"),
                &pattrs,
                Some("      {children}\n"),
                3,
            ));
            gaps.push("the panel is not inside this component's root in the DOM (trigger and panel share only a distant ancestor): its content is supplied as `children`, and Collapsible.Root cannot wrap both where the original placed them".into());
        }
    }
    // A root that is the trigger element itself must not lend its attributes to Root.
    let mut root_attrs = if triggers.iter().any(|t| t.node == root) {
        Vec::new()
    } else {
        part(cx, &jsx, root, "div", Kind::Frame)
    };

    let source = if accordion {
        let default = m.props.get("defaultValue").cloned();
        let multiple = m
            .props
            .get("multiple")
            .cloned()
            .unwrap_or_else(|| "false".into());
        root_attrs.push(format!("multiple={{{multiple}}}"));

        // Controlled by the caller when value/onValueChange are passed; the captured
        // expansion is the default either way.
        root_attrs.push("defaultValue={defaultValue}".into());
        root_attrs.push("{...props}".into());
        let sig = format!(
            "{{ defaultValue = {}, {}...props }}",
            default
                .map(|d| d.replace('"', "'"))
                .unwrap_or_else(|| "[]".into()),
            if navigate { "onNavigate, " } else { "" }
        );
        let _ = controlled;
        format!(
            "import type {{ ComponentProps }} from 'react'\n{imp}\nexport const {id}Items = [{keys}] as const\nexport type {ty}Key = (typeof {id}Items)[number]\n\ntype Props = Omit<ComponentProps<typeof {r}>, 'children' | 'multiple'>{nav_prop}\n\nexport function {name}({sig}: Props) {{\n  return (\n{root}  )\n}}\n",
            imp = import_line(
                p,
                &[
                    "AccordionItem",
                    "AccordionPanel",
                    "AccordionRoot",
                    "AccordionTrigger"
                ]
                .iter()
                .map(|s| s.to_string())
                .chain(uses_header.then(|| "AccordionHeader".to_string()))
                .collect()
            ),
            keys = keys
                .iter()
                .map(|k| ts_string(k))
                .collect::<Vec<_>>()
                .join(", "),
            r = w(p, "Root"),
            nav_prop = if navigate {
                " & { onNavigate?: () => void }"
            } else {
                ""
            },
            root = element(&w(p, "Root"), &root_attrs, Some(&body), 2),
        )
    } else {
        let imp = import_line(
            p,
            &["CollapsibleRoot", "CollapsibleTrigger", "CollapsiblePanel"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        );
        if keeps {
            root_attrs.push("open={open}".into());
            root_attrs.push("onOpenChange={setOpen}".into());
            let root_el = element(&w(p, "Root"), &root_attrs, Some(&body), 2);
            let markup = in_its_place(cx, m, &mut jsx, root, root_el);
            format!(
                "import {{ useState }} from 'react'\n{imp}{tables}\nexport function {name}() {{\n  const [open, setOpen] = useState({opened})\n  return (\n{markup}  )\n}}\n",
                tables = tables.source(),
            )
        } else {
            root_attrs.push(format!("defaultOpen={{{opened}}}"));
            root_attrs.push("{...props}".into());
            format!(
                "import type {{ ComponentProps, ReactNode }} from 'react'\n{imp}\ntype Props = Omit<ComponentProps<typeof {r}>, 'children' | 'defaultOpen'> & {{ children?: ReactNode }}\n\nexport function {name}({{ children, ...props }}: Props) {{\n  return (\n{root}  )\n}}\n",
                r = w(p, "Root"),
                root = element(&w(p, "Root"), &root_attrs, Some(&body), 2),
            )
        }
    };
    Ok(Comp {
        source,
        data: None,
        ui: [p].into(),
        gaps,
        // The links that close the enclosing dialog call `onNavigate`.
        interactive: navigate || keeps,
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------

fn switch(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let jsx = cx.jsx();
    let root = parts(m, "Root")[0].node;
    // Base UI hands these on to the field it keeps for forms.
    let of_the_field = &["disabled", "name", "value", "form", "required"];
    let mut attrs = part_with(cx, &jsx, root, "span", Kind::Control, (&[], of_the_field));
    if cx.doc.node(root).tag == "button" {
        attrs.insert(0, "nativeButton".into());
    }
    attrs.push(format!(
        "defaultChecked={{{}}}",
        m.props
            .get("defaultChecked")
            .cloned()
            .unwrap_or_else(|| "false".into())
    ));
    attrs.push("{...props}".into());
    let thumb = parts(m, "Thumb").first().map(|p| p.node);
    let content = match thumb {
        Some(thumb) => {
            let attrs = part(cx, &jsx, thumb, "span", Kind::Frame);
            let inside = jsx.children(thumb, 4);
            element(&w(Primitive::Switch, "Thumb"), &attrs, Some(&inside), 3)
        }
        None => jsx.children(root, 3),
    };
    let names = ["Root", "Thumb"];
    let source = format!(
        "import type {{ ComponentProps }} from 'react'\n{imp}\nexport function {name}(props: ComponentProps<typeof SwitchRoot>) {{\n  return (\n{root}  )\n}}\n",
        imp = import_line(
            Primitive::Switch,
            &names[..if thumb.is_some() { 2 } else { 1 }]
                .iter()
                .map(|part| w(Primitive::Switch, part))
                .collect()
        ),
        root = element("SwitchRoot", &attrs, Some(&content), 2),
    );
    Ok(Comp {
        source,
        data: None,
        ui: [Primitive::Switch].into(),
        gaps: m.gaps.clone(),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------

fn hover_navigation(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let doc = cx.doc;
    let mut jsx = cx.jsx();
    let items = parts(m, "Item");
    let triggers = parts(m, "Trigger");
    if items.is_empty() || items.len() != triggers.len() {
        return Err("hover navigation without matching items and triggers".into());
    }
    let gaps = m.gaps.clone();
    let keys: Vec<String> = items.iter().filter_map(|i| i.key.clone()).collect();
    let ty = type_name(name);
    let id = ident(name);
    let root = parts(m, "Root")[0].node;
    let list = parts(m, "List").first().map(|p| p.node);
    let mut body = String::new();
    let mut item_src: HashMap<NodeId, String> = HashMap::new();
    for (i, item) in items.iter().enumerate() {
        let key = &keys[i];
        // A trigger that is a link opens its menu on hover and leads to its page on a click.
        let link = doc.node(triggers[i].node).role() == Some("link");
        let kind = if link { Kind::Link } else { Kind::Control };
        let mut tattrs = button(cx, &jsx, triggers[i].node, kind);
        tattrs.sort();
        let trigger_children = jsx.children(triggers[i].node, 1);
        let mut pair = element(
            &w(Primitive::NavigationMenu, "Trigger"),
            &tattrs,
            Some(&trigger_children),
            0,
        );
        pair.push_str(&element(
            &w(Primitive::NavigationMenu, "Content"),
            &[],
            Some(&format!(
                "  {{dropdowns.{}}}\n",
                if key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    key.clone()
                } else {
                    format!("[{}]", ts_string(key))
                }
            )),
            0,
        ));
        // The trigger and its dropdown replace the trigger node; the rest of the item stays.
        jsx.overrides.insert(triggers[i].node, pair);
        let mut iattrs = vec![prop("value", key)];
        iattrs.extend(part(cx, &jsx, item.node, "li", Kind::Frame));
        item_src.insert(
            item.node,
            element(
                &w(Primitive::NavigationMenu, "Item"),
                &iattrs,
                Some(&jsx.children(item.node, 4)),
                3,
            ),
        );
    }
    // Other children of the list stay in place; a bare link becomes an item holding a Link.
    let container = list.unwrap_or(root);
    let mut uses_link = false;
    for &c in &doc.node(container).children {
        if let Some(src) = item_src.remove(&c) {
            body.push_str(&src);
        } else if doc.node(c).is_element() && doc.node(c).role() == Some("link") {
            uses_link = true;
            let attrs = jsx.part_attributes(c, &["role", "type", "id", "tabindex"]);
            let link = element(
                &w(Primitive::NavigationMenu, "Link"),
                &attrs,
                Some(&jsx.children(c, 1)),
                0,
            );
            // `NavigationMenu.Link` needs no `Item`: a wrapper would be an element the capture lacks.
            body.push_str(&indent_block(&link, 3));
        } else {
            body.push_str(&jsx.render(c, 3));
        }
    }
    let popup = {
        let viewport = element(&w(Primitive::NavigationMenu, "Viewport"), &[], None, 5);
        let popup = element(
            &w(Primitive::NavigationMenu, "Popup"),
            &[],
            Some(&viewport),
            4,
        );
        let positioner = element(
            &w(Primitive::NavigationMenu, "Positioner"),
            &[],
            Some(&popup),
            3,
        );
        element(
            &w(Primitive::NavigationMenu, "Portal"),
            &[],
            Some(&positioner),
            2,
        )
    };
    // One captured element may hold the items: List then keeps it (box, classes, attributes) and
    // the `Root` Base UI needs around it generates no box, so the parent's layout and the items'
    // flex/grid context are the capture's. Root renders a `div`, not a nested `nav`.
    let split = list.filter(|l| *l != root);
    let list_attrs = part(cx, &jsx, split.unwrap_or(root), "ul", Kind::Frame);
    let list_el = element(
        &w(Primitive::NavigationMenu, "List"),
        &list_attrs,
        Some(&indent_block(&body, 1)),
        3,
    );
    let mut root_attrs: Vec<String> = match split {
        Some(_) => part(cx, &jsx, root, "nav", Kind::Frame),
        None => vec!["render={<div />}".into(), "className=\"contents\"".into()],
    };
    root_attrs.push("{...props}".into());
    let mut inner = list_el;
    inner.push_str(&popup);
    let source = format!(
        "import type {{ ComponentProps, ReactNode }} from 'react'\n{imp}\nexport const {id}Items = [{keys}] as const\nexport type {ty}Key = (typeof {id}Items)[number]\n\ntype Props = Omit<ComponentProps<typeof NavigationMenuRoot>, 'children'> & {{\n  /** Dropdown body per item: rendered by script in the original and absent from the capture. */\n  dropdowns: Record<{ty}Key, ReactNode>\n}}\n\nexport function {name}({{ dropdowns, ...props }}: Props) {{\n  return (\n{root}  )\n}}\n",
        imp = import_line(
            Primitive::NavigationMenu,
            &[
                "NavigationMenuContent",
                "NavigationMenuItem",
                "NavigationMenuList",
                if uses_link {
                    "NavigationMenuLink"
                } else {
                    "NavigationMenuList"
                },
                "NavigationMenuPopup",
                "NavigationMenuPortal",
                "NavigationMenuPositioner",
                "NavigationMenuRoot",
                "NavigationMenuTrigger",
                "NavigationMenuViewport"
            ]
            .iter()
            .map(|s| s.to_string())
            .collect()
        ),
        keys = keys
            .iter()
            .map(|k| ts_string(k))
            .collect::<Vec<_>>()
            .join(", "),
        root = element("NavigationMenuRoot", &root_attrs, Some(&inner), 2),
    );
    Ok(Comp {
        source,
        data: None,
        ui: [Primitive::NavigationMenu].into(),
        gaps,
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------

/// TypeScript statements for state effects, with state names; `None` when an effect is not expressible.
fn effect_stmt(e: &StateEffect, names: &HashMap<StateId, (String, String)>) -> Option<String> {
    let (_, setter) = names.get(&e.state())?;
    Some(match e {
        StateEffect::Set { value, .. } => {
            let plain: HashMap<StateId, String> =
                names.iter().map(|(k, v)| (*k, v.0.clone())).collect();
            format!("{setter}({})", ex_ts(value, &plain)?)
        }
        StateEffect::Toggle { .. } => {
            let (value, _) = names.get(&e.state())?;
            format!("{setter}(!{value})")
        }
        _ => return None,
    })
}

/// Elements inside the dialog whose click handler closes it, with that handler's effects.
fn dialog_closers(cx: &Cx<'_>, m: &Match) -> Vec<(NodeId, Vec<StateEffect>)> {
    let (Some(js), Some(popup)) = (m.js.as_ref(), parts(m, "Popup").first().map(|p| p.node)) else {
        return Vec::new();
    };
    let Some(state) = js.state else {
        return Vec::new();
    };
    let mut out: Vec<(NodeId, Vec<StateEffect>)> = Vec::new();
    for (node, l) in cx.links.all() {
        if !cx.doc.is_ancestor(popup, node) || cx.a.js[l.file].file != js.file {
            continue;
        }
        let site = &cx.a.js[l.file].sites[l.site];
        for h in site.handlers.iter().filter(|h| h.event == "onClick") {
            let closes = h.effects.iter().any(|e| {
                matches!(e, StateEffect::Set { state: s, value: Ex::Lit { value: Lit::Bool(false) } } if *s == state)
            });
            if closes && !out.iter().any(|(n, _)| *n == node) {
                out.push((node, h.effects.clone()));
            }
        }
    }
    out
}

fn dialog(
    cx: &Cx<'_>,
    m: &Match,
    name: &str,
    nested: &[&Match],
) -> Result<(Comp, Vec<String>), String> {
    let doc = cx.doc;
    let jsx_probe = cx.jsx();
    let js =
        m.js.as_ref()
            .ok_or("dialog without recovered state: the open state cannot be modeled")?;
    let state = js.state.ok_or("dialog without state id")?;
    let file_ix =
        cx.a.js
            .iter()
            .position(|f| f.file == js.file)
            .ok_or("bundle file not loaded")?;
    let f: &JsFacts = &cx.a.js[file_ix];
    let popup = parts(m, "Popup")[0].node;
    let triggers = parts(m, "Trigger");
    let trigger = triggers.first().ok_or("dialog without a trigger")?.node;
    let mut gaps = m.gaps.clone();
    // State names in the emitted component.
    let mut names: HashMap<StateId, (String, String)> = HashMap::new();
    names.insert(state, ("open".into(), "setOpen".into()));
    let mut states_code = String::from("  const [open, setOpen] = useState(false)\n");
    let mut nested_use = String::new();
    let mut nested_imports = String::new();
    let mut overrides: HashMap<NodeId, String> = HashMap::new();
    let mut resets: Vec<String> = Vec::new();
    let mut accordion_types = Vec::new();
    let mut pending_calls: Vec<(usize, NodeId, String, String, String, String)> = Vec::new();
    for n in nested {
        let Some(njs) = &n.js else { continue };
        let Some(ns) = njs.state else { continue };
        if njs.file != js.file || f.state(ns).function != f.state(state).function {
            continue;
        }
        let comp = cx
            .names
            .get(&n.id)
            .ok_or("nested pattern without a component")?;
        let (var, setter) = match n.primitive {
            Primitive::Accordion => ("expandedItem".to_owned(), "setExpandedItem".to_owned()),
            _ => continue,
        };
        let item_ty = format!("{}Key", type_name(comp));
        names.insert(ns, (var.clone(), setter.clone()));
        states_code.push_str(&format!(
            "  const [{var}, {setter}] = useState<{item_ty} | null>(null)\n"
        ));
        resets.push(format!("{setter}(null)"));
        nested_imports.push_str(&format!(
            "import {{ {comp}, type {item_ty} }} from '{}'\n",
            cx.comp_import(comp)
        ));
        accordion_types.push(item_ty.clone());
        pending_calls.push((n.id, n.root, comp.clone(), var, setter, item_ty));
        let _ = &mut nested_use;
    }
    let mut jsx = cx.jsx();
    let closers = dialog_closers(cx, m);
    let nested_roots: Vec<NodeId> = pending_calls.iter().map(|c| c.1).collect();
    for (nid, root_node, comp, var, setter, item_ty) in &pending_calls {
        let navigate = match cx
            .nested_closers
            .get(nid)
            .and_then(|nodes| closers.iter().find(|(n, _)| nodes.contains(n)))
        {
            Some((_, effects)) => {
                let stmts: Option<Vec<String>> =
                    effects.iter().map(|e| effect_stmt(e, &names)).collect();
                match stmts {
                    Some(st) => format!("\n  onNavigate={{() => {{ {} }}}}", st.join("; ")),
                    None => {
                        gaps.push(format!("links inside `{comp}` close the dialog with effects that are not expressible"));
                        String::new()
                    }
                }
            }
            None => String::new(),
        };
        overrides.insert(
            *root_node,
            format!(
                "<{comp}\n  value={{{var} ? [{var}] : []}}\n  onValueChange={{(value) => {setter}((value[0] as {item_ty} | undefined) ?? null)}}{navigate}\n/>"
            ),
        );
    }
    // These calls carry props and import the component themselves.
    for r in &nested_roots {
        jsx.override_component.remove(r);
    }
    jsx.overrides.extend(overrides);
    // Handlers that close the dialog from inside it (links). Inside a nested component they
    // arrive through its `onNavigate` prop; inside a repeated-structure component they cannot.
    for (node, effects) in &closers {
        if nested_roots
            .iter()
            .any(|r| *r == *node || doc.is_ancestor(*r, *node))
        {
            continue;
        }
        if cx.group_calls.contains_key(node)
            || doc
                .ancestors(*node)
                .any(|a| cx.group_calls.contains_key(&a))
        {
            gaps.push(format!(
                "node {node} closes the dialog on click, but it renders inside a repeated-structure component that has no click prop: the close is not wired"
            ));
            continue;
        }
        let stmts: Option<Vec<String>> = effects.iter().map(|e| effect_stmt(e, &names)).collect();
        match stmts {
            Some(st) => {
                jsx.extra_attrs.insert(
                    *node,
                    vec![format!("onClick={{() => {{ {} }}}}", st.join("; "))],
                );
            }
            None => gaps.push(format!(
                "an onClick on node {node} closes the dialog with effects that are not expressible from the recovered summary"
            )),
        }
    }
    // Effects the primitive does not provide.
    let mut effects_code = String::new();
    let mut props: Vec<(String, String)> = Vec::new();
    let mut imports_react = vec!["useState".to_owned()];
    for rec in &f.effects {
        if !rec.chain.contains(&f.state(state).function) {
            continue;
        }
        match &rec.fact {
            EffectFact::MediaQuery {
                query,
                when_matches,
                effects,
            } if effects.iter().any(|e| e.state() == state) => {
                let stmts: Option<Vec<String>> =
                    effects.iter().map(|e| effect_stmt(e, &names)).collect();
                let Some(stmts) = stmts else {
                    gaps.push(format!("media query `{query}` effect not expressible"));
                    continue;
                };
                let cond = match when_matches {
                    Some(true) => "event.matches",
                    Some(false) => "!event.matches",
                    None => "true",
                };
                imports_react.push("useEffect".into());
                effects_code.push_str(&format!(
                    "  useEffect(() => {{\n    const query = window.matchMedia({q})\n    const onChange = (event: MediaQueryListEvent) => {{\n      if ({cond}) {{ {s} }}\n    }}\n    query.addEventListener('change', onChange)\n    return () => query.removeEventListener('change', onChange)\n  }}, [])\n\n",
                    q = ts_string(query),
                    s = stmts.join("; ")
                ));
            }
            EffectFact::DepsChange {
                deps,
                effects,
                unconditional,
            } if effects.iter().any(|e| e.state() == state) => {
                if !*unconditional {
                    gaps.push(format!(
                        "an effect on [{}] resets state only under a condition in the original; it is not emitted",
                        deps.join(", ")
                    ));
                    continue;
                }
                let stmts: Option<Vec<String>> =
                    effects.iter().map(|e| effect_stmt(e, &names)).collect();
                let Some(stmts) = stmts else {
                    gaps.push("a dependency effect is not expressible".into());
                    continue;
                };
                let dep = deps.first().cloned().unwrap_or_default();
                let valid =
                    !dep.is_empty() && dep.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if !valid || deps.len() != 1 {
                    gaps.push(format!(
                        "effect on [{}] not emitted: dependency names are not identifiers",
                        deps.join(", ")
                    ));
                    continue;
                }
                props.push((dep.clone(), "string".into()));
                imports_react.push("useEffect".into());
                effects_code.push_str(&format!(
                    "  // The original resets whenever `{dep}` changes (a member destructured from a hook call in the bundle); the caller supplies it.\n  useEffect(() => {{\n    {s}\n  }}, [{dep}])\n\n",
                    s = stmts.join("\n    ")
                ));
            }
            _ => {}
        }
    }
    imports_react.sort();
    imports_react.dedup();
    // Trigger label from the original binding.
    let mut plain_names: HashMap<StateId, String> = HashMap::new();
    for (k, v) in &names {
        plain_names.insert(*k, v.0.clone());
    }
    let mut trigger_attrs = button(cx, &jsx_probe, trigger, Kind::Control);
    let bound_label = cx
        .links
        .site(&cx.a.js, trigger)
        .and_then(|(_, site)| site.bindings.iter().find(|(k, _)| k == "aria-label"));
    if let Some((_, ex)) = bound_label {
        // The label follows the open state in the original.
        match ex_ts(ex, &plain_names) {
            Some(e) => {
                trigger_attrs.retain(|a| !a.starts_with("aria-label="));
                trigger_attrs.push(format!("aria-label={{{e}}}"));
            }
            None => gaps.push(
                "trigger aria-label binding is not expressible; the captured label is kept".into(),
            ),
        }
    }
    let mounted_inert = !doc.node(popup).has_attr("hidden")
        && (doc.node(popup).has_attr("inert") || (cx.states() && laid_out(doc, popup)));
    if mounted_inert {
        gaps.push(format!(
            "the popup is mounted while closed (keepMounted, `inert`, not `hidden`) in a portal: Base UI wraps it in one extra `div` under <body> that the capture does not have{}",
            if cx.states() {
                ""
            } else {
                "; its styles are the closed-state ones baked from the capture, so the open look is not generated"
            }
        ));
    }
    gaps.push("trigger children (the icon) are emitted as captured in the closed state; whether the bundle renders different children when open is not analyzed".into());
    if let Some(unwired) = cx.unwired_closers.get(&m.id) {
        gaps.push(format!(
            "{} element(s) inside nested components close the dialog on click in the original but render through repeated-structure components that take no click prop: not wired",
            unwired.len()
        ));
    }
    // Bundle sites that close the dialog but have no captured element to attach to.
    for (si, site) in f.sites.iter().enumerate() {
        let closes = site.handlers.iter().any(|h| {
            h.event == "onClick"
                && h.effects.iter().any(|e| {
                    matches!(e, StateEffect::Set { state: s, value: Ex::Lit { value: Lit::Bool(false) } } if *s == state)
                })
        });
        let linked_in_popup = cx
            .links
            .all()
            .any(|(node, l)| l.file == file_ix && l.site == si && doc.is_ancestor(popup, node));
        if closes && !linked_in_popup {
            gaps.push(format!(
                "bundle site <{}> (line {}) closes the dialog on click, but no captured element is linked to it: not wired",
                site.tag, site.line
            ));
        }
    }
    let mut popup_attrs = part(cx, &jsx_probe, popup, "div", Kind::Content);
    // Mounted while closed, as the capture has it: present in the DOM, `inert` instead of
    // Base UI's `hidden` (the captured classes decide how it looks).
    if mounted_inert {
        popup_attrs.push("hidden={false}".into());
        popup_attrs.push("inert={!open}".into());
    }
    let popup_el = element(
        &w(Primitive::Dialog, "Popup"),
        &popup_attrs,
        Some(&jsx.children(popup, 6)),
        4,
    );
    let portal = element(
        &w(Primitive::Dialog, "Portal"),
        &["keepMounted".into()],
        Some(&popup_el),
        3,
    );
    let trigger_el = element(
        &w(Primitive::Dialog, "Trigger"),
        &trigger_attrs,
        Some(&jsx.children(trigger, 4)),
        3,
    );
    let reset_stmt = if resets.is_empty() {
        String::new()
    } else {
        format!("\n      if (!next) {{ {} }}", resets.join("; "))
    };
    let root_el = element(
        &w(Primitive::Dialog, "Root"),
        &[
            "open={open}".into(),
            format!("onOpenChange={{(next) => {{\n      setOpen(next){reset_stmt}\n    }}}}"),
            format!(
                "modal={{{}}}",
                m.props
                    .get("modal")
                    .cloned()
                    .unwrap_or_else(|| "true".into())
            ),
        ],
        Some(&format!("{trigger_el}{portal}")),
        2,
    );
    let props_decl = if props.is_empty() {
        String::new()
    } else {
        format!(
            "type Props = {{ {} }}\n\n",
            props
                .iter()
                .map(|(n, t)| format!("{n}: {t}"))
                .collect::<Vec<_>>()
                .join("; ")
        )
    };
    let sig = if props.is_empty() {
        String::new()
    } else {
        format!(
            "{{ {} }}: Props",
            props
                .iter()
                .map(|p| p.0.clone())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let source = format!(
        "import {{ {react} }} from 'react'\n{imp}{nested_imports}\n{props_decl}export function {name}({sig}) {{\n{states_code}\n{effects_code}  return (\n{root_el}  )\n}}\n",
        react = imports_react.join(", "),
        imp = import_line(
            Primitive::Dialog,
            &["DialogPopup", "DialogPortal", "DialogRoot", "DialogTrigger"]
                .iter()
                .map(|s| s.to_string())
                .collect()
        ),
    );
    let provided = js.provided_by_primitive.clone();
    gaps.push(format!(
        "provided by Dialog and therefore not re-implemented: {}",
        provided.join("; ")
    ));
    Ok((
        Comp {
            source,
            data: None,
            ui: [Primitive::Dialog].into(),
            gaps,
            props: props.clone(),
            // `states_code` always holds the open state.
            interactive: true,
        },
        accordion_types,
    ))
}

// ---------------------------------------------------------------------------

/// Add imports for the components a file rendered (recorded while rendering, not found by
/// searching the generated text).
fn add_imports(cx: &Cx<'_>, source: &str, used: &BTreeSet<String>, own: &str) -> String {
    let imports: String = used
        .iter()
        .filter(|n| n.as_str() != own)
        .map(|n| format!("import {{ {n} }} from '{}'\n", cx.comp_import(n)))
        .collect();
    if imports.is_empty() {
        return source.to_owned();
    }
    let mut lines: Vec<&str> = source.lines().collect();
    let at = lines
        .iter()
        .rposition(|l| l.starts_with("import "))
        .map(|i| i + 1)
        .unwrap_or_else(|| lines.iter().take_while(|l| l.starts_with("//")).count());
    let tail = lines.split_off(at).join("\n");
    let head = lines.join("\n");
    format!(
        "{head}\n{imports}{}{tail}\n",
        if at == 0 { "\n" } else { "" }
    )
}

/// A pattern component that was emitted: match id, component name, props it requires.
type PlaceInfo = (usize, String, Vec<(String, String)>);

/// Do corresponding elements of the instances carry different classes (after the style bridge)
/// or different inline styles? Those are not props of the component, so grouping them would give
/// every instance the first one's look and position.
fn styles_differ(cx: &Cx<'_>, instances: &[NodeId]) -> Option<String> {
    let doc = cx.doc;
    let jsx = cx.jsx();
    let mut level: Vec<Vec<NodeId>> = vec![instances.to_vec()];
    while let Some(nodes) = level.pop() {
        let first = nodes[0];
        if doc.node(first).is_element() {
            let class = jsx.class_value(first);
            let style = doc.node(first).attr("style");
            if nodes[1..]
                .iter()
                .any(|n| jsx.class_value(*n) != class || doc.node(*n).attr("style") != style)
            {
                return Some(format!(
                    "the <{}> at the same place carries different classes or inline styles in the instances",
                    doc.node(first).tag
                ));
            }
        }
        // Blank text may sit in one instance and not in another; the shapes are otherwise equal.
        let kids: Vec<Vec<NodeId>> = nodes
            .iter()
            .map(|n| crate::semantic::components::aligned_children(doc, *n))
            .collect();
        for i in 0..kids[0].len() {
            level.push(kids.iter().filter_map(|k| k.get(i).copied()).collect());
        }
    }
    None
}

/// Can the component be rendered by name wherever its markup stands? The others need something
/// from the page.
pub(super) fn is_seed(m: &Match) -> bool {
    match m.primitive {
        Primitive::Collapsible => parts(m, "Trigger").iter().all(|t| t.node != m.root),
        _ => !plan::needs_page(m),
    }
}

/// The element a component stands for.
pub(super) fn root_of(cx: &Cx<'_>, m: &Match) -> Option<NodeId> {
    let root = || {
        parts(m, "Root")
            .first()
            .or(parts(m, "").first())
            .map(|p| p.node)
    };
    cx.linked(m).map(|l| l.scope).or_else(root)
}

/// Everything a component writes: its part of the page and what it opens, or its parts where they
/// stand apart.
fn pieces(cx: &Cx<'_>, m: &Match) -> Vec<NodeId> {
    let apart = match m.primitive {
        _ if popup::opens(m) => Vec::new(),
        Primitive::Dialog => ["Trigger", "Popup"].map(|p| parts(m, p)).concat(),
        Primitive::Collapsible if !is_seed(m) => ["Trigger", "Panel"].map(|p| parts(m, p)).concat(),
        _ => Vec::new(),
    };
    if !apart.is_empty() {
        return apart.iter().map(|p| p.node).collect();
    }
    let plan = &cx.plans[&m.id];
    let opened = plan.popups.iter().filter(|p| !p.at_rest(cx.doc));
    let opened = opened.flat_map(|p| p.roots.iter().copied());
    plan.region
        .nodes(cx.doc)
        .into_iter()
        .chain(opened)
        .collect()
}

/// Can one component stand for two controls of a kind?
#[derive(PartialEq)]
enum Twin {
    /// Their markup is the same but for what links their parts.
    Same,
    /// The words are the same and something else is not.
    Close(String),
    No,
}

fn twin_gap(m: &Match, why: &str) -> String {
    format!(
        "it also stands for the control at node {}, which differs: {why}",
        m.root
    )
}

fn twin(cx: &Cx<'_>, a: &Match, b: &Match) -> Twin {
    let doc = cx.doc;
    let (first, second) = (pieces(cx, a), pieces(cx, b));
    // Two controls in one element are not one control seen twice.
    if first.len() != second.len() || first.iter().any(|n| second.contains(n)) {
        return Twin::No;
    }
    if !do_the_same(doc, a, b) {
        return Twin::No;
    }
    let own = |id: &str| {
        let node = doc.by_id.get(id).copied();
        let mut around = node
            .into_iter()
            .chain(node.into_iter().flat_map(|n| doc.ancestors(n)));
        node.is_none() || around.any(|n| first.contains(&n) || second.contains(&n))
    };
    let mut result = Twin::Same;
    let mut pairs: Vec<(NodeId, NodeId)> = first.iter().copied().zip(second.clone()).collect();
    while let Some((x, y)) = pairs.pop() {
        let (n, o) = (doc.node(x), doc.node(y));
        if n.tag != o.tag {
            return Twin::No;
        }
        if n.text.is_some() {
            let text = |id| collapse_ws(&doc.run_text(&doc.text_run(id)));
            if text(x) != text(y) {
                return Twin::No;
            }
            continue;
        }
        for name in n.attrs.keys().chain(o.attrs.keys()) {
            let (v, w) = (n.attr(name), o.attr(name));
            if v == w || links_parts(cx, name, [v, w], &own) {
                continue;
            }
            // How it looks and what it was set to; anything else is content.
            let minor = matches!(
                name.as_str(),
                "class"
                    | "style"
                    | "id"
                    | "for"
                    | "name"
                    | "form"
                    | "list"
                    | "open"
                    | "checked"
                    | "selected"
                    | "hidden"
                    | "inert"
            ) || matches!(
                name.strip_prefix("aria-"),
                Some(
                    "selected"
                        | "expanded"
                        | "pressed"
                        | "checked"
                        | "current"
                        | "hidden"
                        | "labelledby"
                        | "describedby"
                )
            );
            if !minor {
                return Twin::No;
            }
            result = Twin::Close(format!("`{name}` of its <{}>", n.tag));
        }
        let kids = |id| crate::semantic::components::aligned_children(doc, id);
        let (k, l) = (kids(x), kids(y));
        if k.len() != l.len() {
            return Twin::No;
        }
        pairs.extend(k.into_iter().zip(l));
    }
    result
}

/// Does an attribute only tie the parts of a control together, or is it for scripts? `own` tells
/// the ids of the controls compared.
fn links_parts(
    cx: &Cx<'_>,
    name: &str,
    values: [Option<&str>; 2],
    own: &dyn Fn(&str) -> bool,
) -> bool {
    let all = |test: &dyn Fn(&str) -> bool| values.iter().all(|v| v.is_some_and(test));
    match name {
        "id" => !values.iter().flatten().any(|id| cx.targets.contains(id)),
        "tabindex" | "headers" => true,
        "aria-controls"
        | "aria-labelledby"
        | "aria-describedby"
        | "aria-owns"
        | "aria-activedescendant"
        | "aria-details" => {
            let mut ids = values.iter().flatten().flat_map(|v| v.split_whitespace());
            ids.all(own)
        }
        // A gradient or a mask that a drawing refers to within itself.
        _ => name.starts_with("data-") || all(&|v| v.contains("url(#")),
    }
}

/// An `id`, or a reference to one, that every instance of a repeated structure has its own of.
struct IdProp {
    path: Vec<usize>,
    attr: &'static str,
    /// Without one the component leaves the attribute out: an id is on a page once.
    name: Option<String>,
    /// One per instance; none for a reference to an id of the instance itself.
    values: Vec<Option<String>>,
}

fn id_props(cx: &Cx<'_>, g: &crate::semantic::components::Group) -> Vec<IdProp> {
    use crate::semantic::components::{differing, element_at};
    let mut taken: BTreeSet<String> = g.slots.iter().filter_map(|s| s.name.clone()).collect();
    let mut out: Vec<IdProp> = Vec::new();
    for (path, values) in differing(cx.doc, &g.instances, "id") {
        let node = cx.doc.node(element_at(cx.doc, g.instances[0], &path));
        let kind = node.role().unwrap_or(&node.tag);
        let names = ["id".to_owned(), format!("{kind}Id")];
        let name = names.into_iter().find(|n| taken.insert(n.clone()));
        out.push(IdProp {
            path,
            attr: "id",
            name,
            values,
        });
    }
    for (attr, name) in [
        ("aria-labelledby", "labelledBy"),
        ("aria-controls", "controls"),
    ] {
        for (path, values) in differing(cx.doc, &g.instances, attr) {
            let within = out.iter().find(|p| p.attr == "id" && p.values == values);
            let (name, values) = match within {
                Some(p) => (p.name.clone(), Vec::new()),
                None => {
                    let name = Some(name.to_owned()).filter(|n| taken.insert(n.clone()));
                    (name, values)
                }
            };
            out.push(IdProp {
                path,
                attr,
                name,
                values,
            });
        }
    }
    out
}

/// Components for repeated structures whose name and every varying slot are semantic.
fn group_components(cx: &mut Cx<'_>, out: &mut Emitted) {
    let doc = cx.doc;
    let a = cx.a;
    // Pattern parts are rendered by the pattern emitters, never as group instances.
    let part_nodes: BTreeSet<NodeId> = a
        .recognition
        .matches
        .iter()
        .flat_map(|m| {
            m.parts
                .iter()
                .map(|p| p.node)
                .chain(std::iter::once(m.root))
                .chain(
                    cx.linked(m)
                        .into_iter()
                        .flat_map(|l| l.groups.iter().flatten().copied()),
                )
        })
        .chain(cx.plans.values().flat_map(|p| p.written.iter().copied()))
        .collect();
    let mut used: BTreeSet<String> = BTreeSet::new();
    struct Pending {
        name: String,
        group: usize,
        ids: Vec<IdProp>,
    }
    let mut pending: Vec<Pending> = Vec::new();
    for (gi, g) in a.components.groups.iter().enumerate() {
        if !g.extractable {
            continue;
        }
        if g.slots.is_empty() {
            out.skipped_groups.push(format!(
                "`{}` ({} identical instances, first node {}): no varying slot, so a component would have no props",
                g.component_name.as_deref().unwrap_or("?"),
                g.instances.len(),
                g.instances[0]
            ));
            continue;
        }
        if g.instances.iter().any(|i| {
            part_nodes.contains(i) || doc.descendants(*i).iter().any(|d| part_nodes.contains(d))
        }) {
            out.skipped_groups.push(format!(
                "`{}` ({} instances, first node {}): instances contain or are parts of a recognized pattern, which the pattern emitters render",
                g.component_name.as_deref().unwrap_or("?"),
                g.instances.len(),
                g.instances[0]
            ));
            continue;
        }
        if let Some(why) = styles_differ(cx, &g.instances) {
            out.skipped_groups.push(format!(
                "`{}` ({} instances, first node {}): {why}; a component renders every instance from the first one, so they stay plain markup",
                g.component_name.as_deref().unwrap_or("?"),
                g.instances.len(),
                g.instances[0]
            ));
            continue;
        }
        let name = g.component_name.clone().unwrap();
        if ui::is_wrapper_name(&name) || !cx.is_free(&name) || !used.insert(kebab(&name)) {
            out.skipped_groups.push(format!(
                "`{name}` ({} instances, first node {}): the name is already used by another component or a ui wrapper",
                g.instances.len(),
                g.instances[0]
            ));
            continue;
        }
        let ids = id_props(cx, g);
        pending.push(Pending {
            name,
            group: gi,
            ids,
        });
    }
    // Calls first (the bodies render nested groups through them).
    for p in &pending {
        let g = &a.components.groups[p.group];
        let mapper = cx.jsx();
        for (ix, inst) in g.instances.iter().enumerate() {
            let own = p.ids.iter().filter_map(|id| {
                let value = id.values.get(ix)?.as_deref()?;
                let name = id.name.as_deref()?;
                Some(format!("{name}={}", super::jsx::attr_value(value)))
            });
            let mut props: Vec<String> = own.collect();
            for s in &g.slots {
                let n = s.name.clone().unwrap();
                // A prop that carries an asset URL goes through the same mapping as inline markup,
                // so the file is copied and the reference points at it.
                let v = &match (s.kind, s.attr.as_deref()) {
                    (crate::semantic::components::SlotKind::Attribute, Some(attr)) => {
                        let el = crate::semantic::components::element_at(doc, *inst, &s.path);
                        mapper.rewrite_url(doc.node(el).tag.as_str(), attr, &s.values[ix])
                    }
                    _ => s.values[ix].clone(),
                };
                props.push(if s.ts_type == "number" {
                    format!("{n}={{{v}}}")
                } else {
                    format!("{n}={}", super::jsx::attr_value(v))
                });
            }
            cx.group_calls.insert(
                *inst,
                (
                    p.name.clone(),
                    format!("<{} {} />", p.name, props.join(" ")),
                ),
            );
        }
    }
    for p in &pending {
        let g = &a.components.groups[p.group];
        let mut jsx = cx.jsx();
        jsx.overrides.remove(&g.instances[0]);
        jsx.override_component.remove(&g.instances[0]);
        let first = g.instances[0];
        let mut fields = Vec::new();
        let mut names = Vec::new();
        for id in &p.ids {
            let at = crate::semantic::components::element_at(doc, first, &id.path);
            let slot = match &id.name {
                Some(name) => format!("{}={{{name}}}", id.attr),
                None => String::new(),
            };
            if doc.node(at).has_attr(id.attr) {
                jsx.attr_slots.insert((at, id.attr.to_owned()), slot);
            } else if !slot.is_empty() {
                jsx.extra_attrs.entry(at).or_default().push(slot);
            }
            if let Some(name) = id.name.clone().filter(|_| !id.values.is_empty()) {
                let optional = if id.values.contains(&None) { "?" } else { "" };
                fields.push(format!("  {name}{optional}: string"));
                names.push(name);
            }
        }
        for s in &g.slots {
            let n = s.name.clone().unwrap();
            let at = crate::semantic::components::element_at(doc, first, &s.path);
            match (s.kind, s.attr.as_deref()) {
                (crate::semantic::components::SlotKind::Text, _) => {
                    jsx.slot_text(at, &format!("{{{n}}}"));
                }
                (_, Some(attr)) => {
                    if let Some(js) = super::jsx::attr_name(attr) {
                        jsx.attr_slots
                            .insert((at, attr.to_owned()), format!("{js}={{{n}}}"));
                    }
                }
                _ => {}
            }
            fields.push(format!("  {n}: {}", s.ts_type));
            names.push(n);
        }
        let body = jsx.render(first, 2);
        let used = std::mem::take(&mut cx.stats.borrow_mut().used_components);
        let source = format!(
            "// Generated by `mochi semantic`: {} identical-structure instances of `{}`; props are the positions where their text or attributes differ.
export interface {n}Props {{
{fields}
}}

export function {n}({{ {list} }}: {n}Props) {{
  return (
{body}  )
}}
",
            g.instances.len(),
            g.name_source.as_deref().unwrap_or(""),
            n = p.name,
            fields = fields.join("\n").replace("\\n", "\n"),
            list = names.join(", "),
        );
        let file = cx.comp_path(&p.name);
        let source = add_imports(cx, &source, &used, &p.name);
        out.files.insert(file.clone(), source);
        out.group_components.push(super::GroupComponent {
            name: p.name.clone(),
            file,
            instances: g.instances.clone(),
            props: names,
            name_source: g.name_source.clone().unwrap_or_default(),
        });
    }
}

/// The TanStack page's binding of an intrinsic: the hook statement, the import it needs and the
/// name the call passes.
fn tanstack_intrinsic(i: Intrinsic) -> (&'static str, &'static str, &'static str) {
    match i {
        Intrinsic::RoutePathname => (
            "const pathname = useRouterState({ select: (state) => state.location.pathname })",
            "import { useRouterState } from '@tanstack/react-router'",
            "pathname",
        ),
    }
}

/// The call a TanStack page writes for a placement.
fn tanstack_call(p: &Placement) -> String {
    let args: String = p
        .props
        .iter()
        .map(|(name, value)| {
            let expr = match value {
                PropValue::Literal(expr) => expr.as_str(),
                PropValue::Intrinsic(i) => tanstack_intrinsic(*i).2,
            };
            format!(" {name}={{{expr}}}")
        })
        .collect();
    format!("<{}{args} />", p.component)
}

/// Render the page body: seeded compositions and repeated components are already overrides;
/// compositions that need props from the page (the dialog, hover navigation) become placements
/// here, and the TanStack page spells their calls and hooks. What cannot be placed is listed
/// with the reason.
fn render_page(
    cx: &Cx<'_>,
    infos: &[PlaceInfo],
    also: &BTreeMap<usize, Vec<usize>>,
    out: &Emitted,
) -> PageBody {
    let doc = cx.doc;
    let mut page = PageBody::default();
    let mut jsx = cx.jsx();
    let mut hooks: Vec<String> = Vec::new();
    let mut imports: BTreeSet<String> = BTreeSet::new();
    // Drop what earlier renders recorded: only this render counts toward coverage and imports.
    cx.stats.borrow_mut().used_components.clear();
    cx.stats.borrow_mut().used_nodes.clear();
    cx.stats.borrow_mut().elements_dropped.clear();
    // Decide every placement first, then commit shallow before deep, so a component is never
    // half placed (its popup removed while its trigger stays) and order cannot change the result.
    // Each candidate carries the later usages of its component, which stay plain markup.
    let mut cands: Vec<(Placement, Vec<usize>)> = Vec::new();
    for (mid, name, props) in infos {
        let m = &cx.a.recognition.matches[*mid];
        let ids: Vec<usize> = std::iter::once(*mid)
            .chain(also.get(mid).cloned().unwrap_or_default())
            .collect();
        if cx.needs.contains_key(mid) {
            // Its calls stand already. The page hands in what a component inside it needs.
            for id in ids {
                let region = &cx.plans[&id].region;
                let mut nodes = region.nodes(doc).into_iter();
                let mut nodes = nodes.by_ref().filter(|n| doc.node(*n).is_element());
                let inside = |n: NodeId| doc.ancestors(n).any(|a| jsx.overrides.contains_key(&a));
                let Some(node) = nodes.next().filter(|n| !inside(*n)) else {
                    continue;
                };
                page.placements.push(Placement {
                    match_id: id,
                    component: name.clone(),
                    node,
                    props: vec![(
                        "pathname".into(),
                        PropValue::Intrinsic(Intrinsic::RoutePathname),
                    )],
                    removes: nodes.collect(),
                });
            }
            continue;
        }
        if !plan::needs_page(m) || out.placed_matches.contains(mid) {
            continue;
        }
        // Components that take page props are placed once; later usages stay plain markup.
        let target = &cx.a.recognition.matches[ids[0]];
        let mut c = Placement {
            match_id: *mid,
            component: name.clone(),
            node: 0,
            props: Vec::new(),
            removes: Vec::new(),
        };
        match m.primitive {
            Primitive::Dialog => {
                let Some(trigger) = parts(target, "Trigger").first().map(|p| p.node) else {
                    continue;
                };
                let mut unsupported = false;
                for (prop, _) in props {
                    if prop == "pathname" {
                        c.props
                            .push((prop.clone(), PropValue::Intrinsic(Intrinsic::RoutePathname)));
                    } else {
                        page.unplaced.push((
                            *mid,
                            format!(
                                "`{name}` requires prop `{prop}`, which the page cannot supply"
                            ),
                        ));
                        unsupported = true;
                    }
                }
                if unsupported {
                    continue;
                }
                // The popup lives elsewhere in the captured DOM (a portal): the component renders it.
                c.removes.push(parts(target, "Popup")[0].node);
                c.node = trigger;
            }
            Primitive::NavigationMenu => {
                let Some(root) = parts(target, "Root").first().map(|p| p.node) else {
                    continue;
                };
                let keys: Vec<String> = parts(target, "Item")
                    .iter()
                    .filter_map(|p| p.key.clone())
                    .collect();
                let map = keys
                    .iter()
                    .map(|k| {
                        if k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                            && !k.starts_with(|c: char| c.is_ascii_digit())
                        {
                            format!("{k}: null")
                        } else {
                            format!("{}: null", ts_string(k))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                c.node = root;
                c.props.push((
                    "dropdowns".into(),
                    PropValue::Literal(format!("{{ {map} }}")),
                ));
            }
            _ => continue,
        }
        cands.push((c, ids[1..].to_vec()));
    }
    let depth = |n: NodeId| doc.ancestors(n).count();
    cands.sort_by_key(|(c, _)| (depth(c.node), c.match_id));
    let mut placed_nodes: Vec<NodeId> = Vec::new();
    for (c, duplicates) in cands {
        let covered = |n: NodeId| {
            doc.ancestors(n)
                .any(|a| jsx.overrides.contains_key(&a) || placed_nodes.contains(&a))
        };
        if covered(c.node) || c.removes.iter().any(|r| covered(*r)) {
            page.unplaced.push((
                c.match_id,
                format!(
                    "`{}` sits inside another component's content, which renders it",
                    c.component
                ),
            ));
            continue;
        }
        placed_nodes.push(c.node);
        for r in &c.removes {
            jsx.overrides.insert(*r, String::new());
        }
        jsx.overrides.insert(c.node, tanstack_call(&c));
        jsx.override_component.insert(c.node, c.component.clone());
        for other in &duplicates {
            page.unplaced.push((
                *other,
                format!(
                    "`{}` is used again at node {}; only the first usage is placed (it needs page state)",
                    c.component,
                    cx.a.recognition.matches[*other].root
                ),
            ));
        }
        page.placements.push(c);
    }
    // The TanStack page binds each intrinsic the placements pass once, in placement order.
    for value in page
        .placements
        .iter()
        .flat_map(|p| p.props.iter().map(|(_, v)| v))
    {
        if let PropValue::Intrinsic(i) = value {
            let (hook, import, _) = tanstack_intrinsic(*i);
            if !hooks.iter().any(|h| h == hook) {
                hooks.push(hook.to_owned());
            }
            imports.insert(import.to_owned());
        }
    }
    let Some(body) = doc.nodes.iter().find(|n| n.tag == "body").map(|n| n.id) else {
        page.unplaced.push((0, "the capture has no <body>".into()));
        return page;
    };
    page.jsx = jsx.children(body, 3);
    let used = std::mem::take(&mut cx.stats.borrow_mut().used_components);
    let used_nodes = std::mem::take(&mut cx.stats.borrow_mut().used_nodes);
    page.elements_dropped = std::mem::take(&mut cx.stats.borrow_mut().elements_dropped);
    for n in &used {
        imports.insert(format!("import {{ {n} }} from '{}'", cx.comp_import(n)));
    }
    page.placed = used.into_iter().collect();
    page.hooks = hooks;
    page.imports = imports.into_iter().collect();
    let in_body: Vec<NodeId> = doc
        .descendants(body)
        .into_iter()
        .filter(|d| doc.node(*d).is_element())
        .collect();
    let mut covered: BTreeSet<NodeId> = BTreeSet::new();
    for n in used_nodes {
        covered.insert(n);
        covered.extend(doc.descendants(n));
    }
    page.covered_nodes = in_body
        .iter()
        .copied()
        .filter(|d| covered.contains(d))
        .collect();
    page.elements = in_body.len();
    page.covered_elements = in_body.iter().filter(|d| covered.contains(d)).count();
    page.raw_elements = page.elements - page.covered_elements;
    page.scripts_omitted = in_body
        .iter()
        .filter(|d| {
            matches!(
                doc.node(**d).tag.as_str(),
                "script" | "style" | "noscript" | "template"
            )
        })
        .count();
    let _ = out;
    page
}

/// The components of a page. What a component cannot be written for stays plain markup, and
/// nothing may count on it: the page is then written again without it.
pub fn emit(a: &PageAnalysis, opts: &EmitOptions<'_>) -> Emitted {
    let mut left: BTreeMap<usize, String> = BTreeMap::new();
    loop {
        match emit_without(a, opts, &left) {
            Ok(out) => return out,
            Err(more) => left.extend(more),
        }
    }
}

/// [`emit`] without the matches that are left as they are, each for a reason. `Err`: more of them.
const COMMANDS: &str = "// What a button tells the browser to do to the element that `commandfor` names: open a dialog, or
// close it. React hands both on, and its types do not have them yet.
import type React from 'react'

declare module 'react' {
  interface ButtonHTMLAttributes<T> extends React.HTMLAttributes<T> {
    command?: string
    commandfor?: string
  }
}
";

fn emit_without(
    a: &PageAnalysis,
    opts: &EmitOptions<'_>,
    left: &BTreeMap<usize, String>,
) -> Result<Emitted, BTreeMap<usize, String>> {
    let doc = &a.doc;
    let matches = &a.recognition.matches;
    let mut out = Emitted::default();
    let mut cx = Cx {
        a,
        doc,
        links: Links::build(doc, &a.js),
        opts,
        names: BTreeMap::new(),
        plans: BTreeMap::new(),
        needs: BTreeMap::new(),
        group_calls: HashMap::new(),
        group_texts: BTreeSet::new(),
        moved: BTreeSet::new(),
        commands: Vec::new(),
        state_classes: a
            .js
            .iter()
            .flat_map(|f| f.sites.iter())
            .flat_map(|s| s.class_conditional.iter().map(|(t, _)| t.clone()))
            .collect(),
        stats: Default::default(),
        nested_closers: HashMap::new(),
        unwired_closers: HashMap::new(),
        ns: opts.namespace.to_owned(),
        targets: targets(doc),
    };
    let mut native: BTreeMap<usize, String> = BTreeMap::new();
    for m in matches.iter().filter(|m| popup::is_native(m)) {
        let why = match popup::commands(doc, m) {
            Ok(commands) => {
                cx.commands.extend(commands);
                cx.stats.borrow_mut().commands = true;
                out.native.insert(m.id);
                "the browser opens and closes it, as its buttons tell it to (`command`)".to_owned()
            }
            Err(why) => why,
        };
        native.insert(m.id, why);
    }
    cx.plans = plan::plans(&cx, left);
    // Names; what is written the same way is one component. A project is emitted twice, first
    // to learn which matches are placed (see `switches`), so what decides here is the markup:
    // class names differ between the two.
    let mut also: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut emittable: Vec<&Match> = Vec::new();
    let mut name_sources: BTreeMap<usize, String> = BTreeMap::new();
    let mut twin_gaps: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut more: BTreeMap<usize, String> = BTreeMap::new();
    for m in matches {
        if !cx.plans.contains_key(&m.id) {
            let why = native.get(&m.id).or_else(|| left.get(&m.id)).cloned();
            out.skipped.push(Skipped {
                match_id: m.id,
                primitive: m.primitive,
                reason: why.unwrap_or_else(|| plan::left_as_it_is(&cx, m)),
            });
            continue;
        }
        let of_kind = emittable.iter().filter(|e| e.primitive == m.primitive);
        let twins: Vec<(usize, Twin)> = of_kind.map(|e| (e.id, twin(&cx, e, m))).collect();
        if let Some((first, _)) = twins.iter().find(|(_, t)| *t == Twin::Same) {
            also.entry(*first).or_default().push(m.id);
            continue;
        }
        let names = names(doc, m);
        if let Some((name, source)) = names.iter().find(|(name, _)| cx.is_free(name)) {
            cx.names.insert(m.id, name.clone());
            name_sources.insert(m.id, source.clone());
            emittable.push(m);
            continue;
        }
        let close = twins.iter().find_map(|(first, t)| match t {
            Twin::Close(why) => Some((*first, why)),
            _ => None,
        });
        if let Some((first, why)) = close {
            also.entry(first).or_default().push(m.id);
            twin_gaps.entry(first).or_default().push(twin_gap(m, why));
            continue;
        }
        let why = match names.own {
            Some((name, _)) => format!("name `{name}` is already used by a different pattern; no further semantic name is derivable"),
            None => "no semantic name: no data-component, class block, accessible name or section heading on the pattern".into(),
        };
        more.insert(m.id, why);
    }
    if !more.is_empty() {
        return Err(more);
    }
    // The same markup can look different by where it stands. The styles of a shared component
    // are the first usage's, so a usage with other ones gets a component of its own.
    if cx.states() {
        for first in emittable.clone().into_iter().filter(|m| is_seed(m)) {
            let mut kept: Vec<&Match> = vec![first];
            for id in also.remove(&first.id).unwrap_or_default() {
                let m = &matches[id];
                let differs = |k: &Match| {
                    let mut pairs = pieces(&cx, k).into_iter().zip(pieces(&cx, m));
                    pairs.find_map(|(a, b)| styles_differ(&cx, &[a, b]))
                };
                let alike = kept.iter().find(|k| differs(k).is_none()).copied();
                let names = names(doc, m);
                let free = names.iter().find(|(name, _)| cx.is_free(name));
                match (alike, free) {
                    (None, Some((name, source))) => {
                        cx.names.insert(id, name.clone());
                        name_sources.insert(id, source.clone());
                        emittable.push(m);
                        kept.push(m);
                    }
                    (None, None) => {
                        let why = differs(first).unwrap_or_default();
                        twin_gaps
                            .entry(first.id)
                            .or_default()
                            .push(twin_gap(m, &why));
                        also.entry(first.id).or_default().push(id);
                    }
                    (Some(k), _) => also.entry(k.id).or_default().push(id),
                }
            }
        }
        emittable.sort_by_key(|m| m.id);
    }
    // What is written elsewhere, whatever becomes of it: a popup that has no place of its own, and
    // what lies behind one.
    for plan in cx.plans.values() {
        let at_rest = plan.popups.iter().filter(|p| p.at_rest(doc));
        let lost = at_rest.flat_map(|p| {
            let roots = p.roots.iter().copied();
            roots.filter(|r| p.place.is_none() || *r != p.surface)
        });
        cx.moved.extend(lost);
    }
    group_components(&mut cx, &mut out);
    // A pattern that needs no props can be rendered by name wherever another component's
    // content contains it (a tab set inside an accordion panel).
    let is_part_of_another = |m: &Match, node: NodeId| {
        // A menu that opens from an item of another menu is one of its parts.
        let submenu = |p: &Part| m.primitive == Primitive::Menu && p.part == "Item";
        let mut others = matches.iter().filter(|o| o.id != m.id);
        others.any(|o| o.parts.iter().any(|p| p.node == node && !submenu(p)))
    };
    let mut usages: Vec<(usize, usize)> = Vec::new();
    for m in emittable.iter().filter(|m| is_seed(m)) {
        let same = also.get(&m.id).into_iter().flatten();
        usages.extend(same.chain([&m.id]).map(|id| (*id, m.id)));
    }
    usages.sort();
    for (id, component) in usages {
        let region = cx.plans[&id].region.clone();
        let taken = region
            .nodes(doc)
            .into_iter()
            .any(|n| cx.group_calls.contains_key(&n) || is_part_of_another(&matches[id], n));
        if taken {
            more.insert(
                id,
                "its element is a part of another control, whose component writes it".into(),
            );
            continue;
        }
        let name = cx.names[&component].clone();
        let call = format!("<{name} />");
        cx.call(&region, &name, call);
        out.placed_matches.insert(id);
    }
    if !more.is_empty() {
        return Err(more);
    }
    // Dialogs that need something from the page come first: what they need is known once they
    // are written, and the components around them hand it on. Nested in them are others (an
    // accordion inside a dialog).
    let (on_the_page, by_themselves): (Vec<&Match>, Vec<&Match>) = emittable
        .iter()
        .partition(|m| m.primitive == Primitive::Dialog && plan::needs_page(m));
    let mut nested_of: BTreeMap<usize, Vec<&Match>> = BTreeMap::new();
    for d in &on_the_page {
        let popup = parts(d, "Popup")[0].node;
        for n in emittable.iter().filter(|n| n.id != d.id) {
            if doc.is_ancestor(popup, n.root) {
                nested_of.entry(d.id).or_default().push(n);
            }
        }
    }
    let also_all = also.clone();
    let mut infos: Vec<PlaceInfo> = Vec::new();
    for d in &on_the_page {
        let closers = dialog_closers(&cx, d);
        for n in nested_of.get(&d.id).map(Vec::as_slice).unwrap_or(&[]) {
            let inside: Vec<NodeId> = closers
                .iter()
                .map(|(node, _)| *node)
                .filter(|node| *node == n.root || doc.is_ancestor(n.root, *node))
                .collect();
            // A closer inside a repeated-structure component has no click prop to carry it.
            let (unwired, wired): (Vec<NodeId>, Vec<NodeId>) =
                inside.into_iter().partition(|node| {
                    doc.ancestors(*node)
                        .take_while(|a| *a != n.root)
                        .chain(std::iter::once(*node))
                        .any(|a| {
                            a != n.root
                                && cx
                                    .group_calls
                                    .get(&a)
                                    .is_some_and(|(c, _)| !cx.names.values().any(|v| v == c))
                        })
                });
            if !wired.is_empty() {
                cx.nested_closers.insert(n.id, wired);
            }
            if !unwired.is_empty() {
                cx.unwired_closers.entry(d.id).or_default().extend(unwired);
            }
        }
    }
    for m in on_the_page.into_iter().chain(by_themselves) {
        let name = cx.names[&m.id].clone();
        let name_source = name_sources[&m.id].clone();
        let result = match m.primitive {
            Primitive::Tabs => tabs(&cx, m, &name),
            Primitive::ToggleGroup => toggle_group(&cx, m, &name),
            Primitive::Toggle => toggle(&cx, m, &name),
            Primitive::Accordion | Primitive::Collapsible => disclosure(&cx, m, &name),
            Primitive::Switch => switch(&cx, m, &name),
            Primitive::RadioGroup => choice::radio_group(&cx, m, &name),
            Primitive::Checkbox => choice::checkbox(&cx, m, &name),
            Primitive::Field => choice::field(&cx, m, &name),
            Primitive::Button => choice::button(&cx, m, &name),
            Primitive::Menubar => popup::menubar(&cx, m, &name),
            Primitive::NavigationMenu if popup::opens(m) => popup::navigation(&cx, m, &name),
            Primitive::NavigationMenu => hover_navigation(&cx, m, &name),
            Primitive::Dialog if !popup::opens(m) => {
                let nested = nested_of.get(&m.id).map(Vec::as_slice);
                dialog(&cx, m, &name, nested.unwrap_or(&[])).map(|(c, _)| c)
            }
            _ => popup::popup(&cx, m, &name),
        };
        let mut c = match result {
            Ok(c) => c,
            Err(why) => {
                more.insert(m.id, why);
                continue;
            }
        };
        c.gaps.extend(twin_gaps.remove(&m.id).unwrap_or_default());
        let file = cx.comp_path(&name);
        let mut source = format!(
            "// Generated by `mochi semantic` from rule `{}` (confidence {:.2}).\n// Evidence and gaps: see the semantic report. Original class names are kept until the styles workstream replaces them.\n{}",
            m.rule, m.confidence, c.source
        );
        if !source.ends_with('\n') {
            source.push('\n');
        }
        let used = std::mem::take(&mut cx.stats.borrow_mut().used_components);
        let source = add_imports(&cx, &source, &used, &name);
        out.files.insert(file.clone(), source);
        let data_file = c.data.map(|(path, text)| {
            out.files.insert(path.clone(), text);
            path
        });
        if plan::needs_page(m) && hand_on(&mut cx, m, &name, &c.props, &emittable) {
            out.placed_matches.insert(m.id);
        }
        out.ui_primitives.extend(c.ui.iter().copied());
        infos.push((m.id, name.clone(), c.props));
        out.components.push(EmittedComponent {
            match_id: m.id,
            primitive: m.primitive,
            name,
            name_source,
            file,
            data_file,
            also_matches: also.remove(&m.id).unwrap_or_default(),
            gaps: c.gaps,
            interactive: c.interactive,
        });
    }
    if !more.is_empty() {
        return Err(more);
    }
    out.components.sort_by_key(|c| c.match_id);
    if opts.page {
        let page = render_page(&cx, &infos, &also_all, &out);
        out.placed_matches
            .extend(page.placements.iter().map(|p| p.match_id));
        out.page = Some(page);
    }
    // What stands in something that a control opens is there when the component of that is.
    loop {
        let shows = |state: usize| {
            let mut placed = matches
                .iter()
                .filter(|m| out.placed_matches.contains(&m.id));
            placed.any(|m| m.shown.iter().any(|s| s.state == state))
        };
        let gone = |id: &usize| doc.added_by(matches[*id].root).is_some_and(|s| !shows(s));
        let gone: Vec<usize> = out.placed_matches.iter().copied().filter(gone).collect();
        if gone.is_empty() {
            break;
        }
        for id in gone {
            out.placed_matches.remove(&id);
        }
    }
    let signs = (cx.plans.iter())
        .filter(|(id, _)| out.placed_matches.contains(id))
        .filter_map(|(id, plan)| Some((*id, plan.sign?)));
    out.signs = signs.collect();
    // The popup of a dialog that the page places itself is not where the page had it, either.
    let dialogs = matches
        .iter()
        .filter(|m| out.placed_matches.contains(&m.id));
    let dialogs = dialogs.filter(|m| m.primitive == Primitive::Dialog && plan::needs_page(m));
    out.portaled = cx.moved.clone();
    out.portaled
        .extend(dialogs.flat_map(|m| parts(m, "Popup")).map(|p| p.node));
    {
        let st = cx.stats.borrow();
        out.inline_style_attributes_dropped = st.inline_style_attributes_dropped;
        out.state_classes_dropped = st.state_classes_dropped.clone();
        out.svg_subtrees = st.svg_subtrees;
        out.custom_attributes = st.custom_attributes;
        if st.commands {
            out.files
                .insert("src/types/commands.d.ts".into(), COMMANDS.into());
        }
        if !st.custom_elements.is_empty() {
            let decls: String = st
                .custom_elements
                .iter()
                .map(|t| format!("      '{t}': React.DetailedHTMLProps<React.HTMLAttributes<HTMLElement>, HTMLElement>\n"))
                .collect();
            out.files.insert(
                "src/types/custom-elements.d.ts".into(),
                format!("// Custom elements rendered by the captured page, declared so TSX accepts them.\nimport type React from 'react'\n\ndeclare module 'react' {{\n  namespace JSX {{\n    interface IntrinsicElements {{\n{decls}    }}\n  }}\n}}\n"),
            );
            out.custom_elements = st.custom_elements.clone();
        }
    }
    for p in out.ui_primitives.clone() {
        if let Some((path, text)) = ui::file(p) {
            out.files.insert(path, text);
        }
    }
    Ok(out)
}

/// A component that needs something from the page and stands in others gets it from them. Put its
/// call there; `false` when no other is around it, or when one of those takes nothing.
fn hand_on(
    cx: &mut Cx<'_>,
    m: &Match,
    name: &str,
    props: &[(String, String)],
    emittable: &[&Match],
) -> bool {
    let doc = cx.doc;
    let first = |part: &str| parts(m, part).first().map(|p| p.node);
    let (Some(trigger), Some(popup)) = (first("Trigger"), first("Popup")) else {
        return false;
    };
    let holds = |id: usize| {
        let plan = &cx.plans[&id];
        let mut opened = plan.popups.iter().flat_map(|p| &p.roots);
        plan.region.holds(doc, trigger)
            || opened.any(|r| *r == trigger || doc.is_ancestor(*r, trigger))
    };
    let around: Vec<usize> = (emittable.iter())
        .map(|o| o.id)
        .filter(|id| *id != m.id && holds(*id))
        .collect();
    let all = around.iter().all(|id| cx.plans[id].hands_on);
    if around.is_empty() || !all || props.iter().any(|(prop, _)| prop != "pathname") {
        return false;
    }
    let handed: String = props.iter().map(|(p, _)| format!(" {p}={{{p}}}")).collect();
    let call = format!("<{name}{handed} />");
    cx.group_calls.insert(trigger, (name.to_owned(), call));
    cx.moved.insert(popup);
    if handed.is_empty() {
        return true;
    }
    for id in around {
        cx.needs.insert(id, props.to_vec());
        let name = cx.names[&id].clone();
        for (called, call) in cx.group_calls.values_mut() {
            if *called == name && !call.is_empty() {
                *call = format!("<{name}{handed} />");
            }
        }
    }
    true
}
