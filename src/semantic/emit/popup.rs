//! What a control opens: a list, a menu, a dialog, a tip. The page at rest does not have it, or
//! has it out of sight. The component puts it where the page has it while it is open, with the
//! markup it had then.
use super::draft::Draft;
use super::effects::Says;
use super::jsx::prop;
use super::naming::names;
use super::patterns::{Comp, Cx, element, indent_block, laid_out, plain_label};
use super::region::{Point, is_page};
use super::ts::{ident, kebab, ts_string};
use crate::evidence::operated::{Action, State};
use crate::semantic::ir::{Doc, NodeId, Rect, is_blank};
use crate::semantic::patterns::{
    Match, NATIVE_DIALOG, Part, Primitive, floats, is_in_sight, placed_by_script,
};

#[derive(Debug, Clone)]
pub(super) struct Popup {
    /// The member of a control with several.
    pub key: Option<String>,
    pub trigger: NodeId,
    pub surface: NodeId,
    /// The outermost elements that come with it.
    pub roots: Vec<NodeId>,
    /// Its place in [`Doc::states`]; `None` when nobody operated the control.
    pub state: Option<usize>,
    /// Where the page has it. `None` for the end of the page.
    pub place: Option<Point>,
}

impl Popup {
    /// Is it in the page all the time?
    pub fn at_rest(&self, doc: &Doc) -> bool {
        self.surface < doc.at_rest
    }

    /// Does the page show it although nobody saw the control do so? As a component it would be
    /// out of sight until then.
    pub fn is_out_already(&self, doc: &Doc) -> bool {
        self.state.is_none() && self.at_rest(doc) && is_in_sight(doc, self.surface)
    }

    /// Does the page keep the visitor out of it while it is closed?
    fn is_kept_away(&self, doc: &Doc) -> bool {
        self.at_rest(doc) && doc.node(self.surface).has_attr("inert")
    }

    /// Does an attribute take it out of the page while it is closed? Its styles do not say so.
    fn is_taken_out(&self, doc: &Doc) -> bool {
        let hidden = |n: NodeId| {
            let hidden = doc.node(n).attr("hidden");
            hidden.is_some_and(|v| v != "until-found")
        };
        self.at_rest(doc) && hidden(self.surface)
    }
}

/// Is the control one whose component writes what it opens?
pub(super) fn opens(m: &Match) -> bool {
    match m.primitive {
        Primitive::AlertDialog
        | Primitive::Combobox
        | Primitive::Menu
        | Primitive::Menubar
        | Primitive::Popover
        | Primitive::Select
        | Primitive::Tooltip => true,
        Primitive::NavigationMenu => {
            let content = m.parts.iter().any(|p| p.part == "Content");
            content && m.rule != "navigation-menu.popup-links"
        }
        // One whose state the original keeps in a script that could be read is written after that.
        Primitive::Dialog => !is_native(m) && m.js.as_ref().is_none_or(|js| js.state.is_none()),
        _ => false,
    }
}

/// Is it a window that the browser has itself?
pub(super) fn is_native(m: &Match) -> bool {
    m.rule == NATIVE_DIALOG
}

/// Attributes for the elements of the page that have to do with a window that the browser has
/// itself: its buttons then open and close it without a script. `Err` says why they cannot.
pub(super) fn commands(doc: &Doc, m: &Match) -> Result<Vec<(NodeId, String)>, String> {
    let nodes = |name: &str| {
        let parts = m.parts.iter().filter(|p| p.part == name).map(|p| p.node);
        parts.collect::<Vec<NodeId>>()
    };
    let is_button = |n: &NodeId| doc.node(*n).tag == "button";
    let openers = nodes("Trigger");
    if openers.is_empty() {
        return Err("nobody saw what opens it".into());
    }
    if m.props.get("modal").is_some_and(|v| v == "false") {
        return Err("a script of the original shows it beside the page, which no button can tell the browser to do".into());
    }
    if !openers.iter().any(is_button) {
        return Err("what opens it is no <button>, and only these can tell the browser to".into());
    }
    let mut out = Vec::new();
    let id = match doc.node(m.root).attr("id") {
        Some(id) => id.to_owned(),
        None => {
            let name = names(doc, m)
                .own
                .map_or("dialog".to_owned(), |(name, _)| kebab(&name));
            let mut all = std::iter::once(name.clone()).chain((2..).map(|n| format!("{name}-{n}")));
            let id = all.find(|id| !doc.by_id.contains_key(id)).unwrap_or(name);
            out.push((m.root, prop("id", &id)));
            id
        }
    };
    let tells = |nodes: Vec<NodeId>, command: &str| {
        let own = [prop("command", command), prop("commandfor", &id)];
        let buttons = nodes.into_iter().filter(is_button);
        buttons
            .flat_map(|n| own.clone().map(|a| (n, a)))
            .collect::<Vec<_>>()
    };
    out.extend(tells(openers, "show-modal"));
    out.extend(tells(nodes("Close"), "close"));
    Ok(out)
}

/// What each control of a match opens.
pub(super) fn popups(doc: &Doc, m: &Match) -> Vec<Popup> {
    let is_surface = |p: &&Part| match p.part.as_str() {
        "Popup" | "Content" => true,
        "List" => matches!(m.primitive, Primitive::Select | Primitive::Combobox),
        _ => false,
    };
    let of = |surface: &Part| {
        let mut controls = m.parts.iter();
        let operated = |p: &&Part| matches!(p.part.as_str(), "Trigger" | "Input");
        let trigger = controls.find(|p| operated(p) && p.key == surface.key)?;
        let shown = m.shown.iter().find(|s| s.key == surface.key);
        let mut popup = Popup {
            key: surface.key.clone(),
            trigger: trigger.node,
            surface: surface.node,
            roots: vec![surface.node],
            state: shown.map(|s| s.state),
            place: Some(Point::Node(surface.node)),
        };
        if let Some(state) = doc.added_by(surface.node) {
            let (roots, place) = added_with(doc, &doc.states()[state], surface.node)?;
            popup.roots = roots;
            popup.place = Some(place).filter(|p| !is_page(doc, p.node()));
        } else {
            // What lies over the page behind it comes and goes with it.
            let behind = m.parts.iter().filter(|p| p.part == "Backdrop");
            popup
                .roots
                .extend(behind.map(|p| p.node).filter(|n| *n < doc.at_rest));
            popup.roots.sort_unstable();
            // Base UI's own place for it is as good as the one it has.
            if popup.roots.iter().all(|r| stands_anywhere(doc, *r)) {
                popup.place = None;
            }
        }
        Some(popup)
    };
    let mut seen: Vec<Option<&String>> = Vec::new();
    let surfaces = m.parts.iter().filter(is_surface);
    let first = surfaces.filter(|p| {
        let new = !seen.contains(&p.key.as_ref());
        seen.push(p.key.as_ref());
        new
    });
    first.filter_map(of).collect()
}

/// Does an element of the page itself, in no other, have a place that does not depend on what is
/// before it?
fn stands_anywhere(doc: &Doc, node: NodeId) -> bool {
    let n = doc.node(node);
    let Some(page) = n.parent.filter(|p| is_page(doc, *p)) else {
        return false;
    };
    if !matches!(n.style("position"), Some("fixed" | "absolute")) {
        return false;
    }
    let Some(own) = n.bounds.filter(|_| n.style("display") != Some("none")) else {
        // The styles of one without a box say what is not told.
        let told = |a: &str, b: &str| {
            [a, b]
                .iter()
                .any(|s| n.style(s).is_some_and(|v| v != "auto"))
        };
        return told("top", "bottom") && told("left", "right");
    };
    // The browser tells where it is, not why: right after what it follows may be by chance.
    let before = doc.element_children(page).take_while(|c| *c != node);
    let in_flow = before.filter(|c| {
        let c = doc.node(*c);
        c.style("display") != Some("none")
            && !matches!(c.style("position"), Some("fixed" | "absolute"))
    });
    let end = in_flow
        .filter_map(|c| doc.node(c).bounds)
        .map(|b| b.y + b.height)
        .last();
    (own.y - end.unwrap_or(0.0)).abs() > 1.0
}

/// The elements that a state adds beside each other, one of them with `surface` in it, and where.
fn added_with(doc: &Doc, state: &State, surface: NodeId) -> Option<(Vec<NodeId>, Point)> {
    let holds = |n: NodeId| n == surface || doc.is_ancestor(n, surface);
    let main = state.added.iter().find(|a| holds(a.node))?;
    let parent = doc.node(main.node).parent?;
    let unseen = |n: NodeId| {
        let n = doc.node(n);
        matches!(n.tag.as_str(), "script" | "style" | "link" | "template")
            || n.text.as_deref().is_some_and(is_blank)
    };
    let beside = |n: NodeId| doc.node(n).parent == Some(parent) && !unseen(n);
    let roots = state.added.iter().map(|a| a.node).filter(|n| beside(*n));
    let before = after_added(state, main.before);
    Some((roots.collect(), Point::Gap(parent, before)))
}

/// The node of the page that something added stands before: another thing that was added with it
/// is none.
pub(super) fn after_added(state: &State, mut before: Option<NodeId>) -> Option<NodeId> {
    while let Some(next) = (state.added.iter()).find(|a| Some(a.node) == before) {
        before = next.before;
    }
    before
}

/// How long the pointer stays on a control before something opens, and how long that stays when
/// the pointer is on its way there. A script that opens things at once is kept from it: they
/// would open wherever the pointer passes.
const HOVER: &str = "delay={100} closeDelay={100}";

/// Where Base UI has a popup: it measures the control and the popup and writes a place on the
/// element around it.
enum Position {
    /// The popup's own classes say where: the element around it is no box.
    ByStyle,
    /// The popup is a block among others. The element around it is a plain box, which tells the
    /// pointer on its way from the control where to go.
    InFlow,
    /// A script of the original measured, too.
    Measured {
        beside: Vec<String>,
        /// The element that had the place.
        around: NodeId,
    },
}

fn position(doc: &Doc, popup: &Popup) -> Position {
    let root = popup
        .roots
        .iter()
        .find(|r| **r == popup.surface || doc.is_ancestor(**r, popup.surface));
    let Some(&root) = root else {
        return Position::ByStyle;
    };
    let chain = std::iter::once(popup.surface).chain(doc.ancestors(popup.surface));
    let mut within: Vec<NodeId> = chain.take_while(|n| *n >= root).collect();
    within.reverse();
    let measured = within.iter().copied().find(|n| placed_by_script(doc, *n));
    if let (Some(around), Some(state)) = (measured, popup.state)
        && let Some(popup) = doc.node(around).bounds
    {
        let c = &doc.states()[state].bounds;
        let control = Rect {
            x: c.x,
            y: c.y,
            width: c.width,
            height: c.height,
        };
        return Position::Measured {
            beside: beside(control, popup),
            around,
        };
    }
    // A box of its own around one of several in a row would be one of them instead of it.
    let stacked = |n: NodeId, displays: &[&str]| {
        doc.node(n)
            .style("display")
            .is_some_and(|d| displays.contains(&d))
    };
    let block = ["block", "flow-root", "list-item", "flex", "grid", "table"];
    let in_a_block = doc
        .node(root)
        .parent
        .is_some_and(|p| stacked(p, &block[..3]));
    let hovered = popup
        .state
        .is_some_and(|s| doc.states()[s].action == Action::Hover);
    let floating = within.iter().any(|n| floats(doc, *n));
    match hovered && !popup.at_rest(doc) && !floating && in_a_block && stacked(root, &block) {
        true => Position::InFlow,
        false => Position::ByStyle,
    }
}

/// On which side of its control a popup is, how they line up, and the pixels in between.
fn beside(control: Rect, popup: Rect) -> Vec<String> {
    let (right, bottom) = (control.x + control.width, control.y + control.height);
    let (its_right, its_bottom) = (popup.x + popup.width, popup.y + popup.height);
    let sides = [
        ("bottom", popup.y - bottom),
        ("top", control.y - its_bottom),
        ("right", popup.x - right),
        ("left", control.x - its_right),
    ];
    // One that covers its control hangs from it.
    let apart = sides.iter().filter(|(_, gap)| *gap > -2.0);
    let (side, gap) = *apart
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or(&sides[0]);
    let across = match side {
        "bottom" | "top" => (control.x, right, popup.x, its_right),
        _ => (control.y, bottom, popup.y, its_bottom),
    };
    let (from, to, its_from, its_to) = across;
    let lines = [
        ("center", (its_from + its_to - from - to) / 2.0),
        ("start", its_from - from),
        ("end", to - its_to),
    ];
    let (align, off) = *lines
        .iter()
        .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .unwrap_or(&lines[0]);
    let mut out = vec![format!("side=\"{side}\""), format!("align=\"{align}\"")];
    for (name, pixels) in [("sideOffset", gap), ("alignOffset", off)] {
        let pixels = pixels.round();
        if pixels != 0.0 {
            out.push(format!("{name}={{{pixels}}}"));
        }
    }
    out
}

/// The type of the DOM for an element that can say where something goes.
fn dom_type(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "div" => "HTMLDivElement",
        "span" => "HTMLSpanElement",
        "li" => "HTMLLIElement",
        "ul" => "HTMLUListElement",
        "form" => "HTMLFormElement",
        "section" | "article" | "header" | "footer" | "nav" | "main" | "aside" => "HTMLElement",
        _ => return None,
    })
}

/// Is only text allowed where the element is?
fn holds_phrases(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "span"
            | "a"
            | "button"
            | "label"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "em"
            | "strong"
            | "small"
            | "b"
            | "i"
    )
}

impl Draft<'_, '_> {
    /// Leave out where a script of the page had put a popup: Base UI measures that anew.
    fn unplace(&mut self, popup: &Popup) {
        if let Position::Measured { around, .. } = position(self.cx.doc, popup) {
            self.jsx.placeless.insert(around);
        }
    }

    /// Is it in the page of the project all the time as well? Base UI adds a list for a choice
    /// when it is first asked for.
    fn is_kept(&self, popup: &Popup) -> bool {
        popup.at_rest(self.cx.doc) && self.m.primitive != Primitive::Select
    }

    /// What the caller of `Portal` says about where it goes. `name`: of the variable that holds
    /// the element of that place.
    fn container(&mut self, popup: &Popup, name: &str) -> Vec<String> {
        let doc = self.cx.doc;
        let at_rest = popup.at_rest(doc);
        let kept = self.is_kept(popup);
        let Some(place) = popup.place else {
            return Vec::new();
        };
        for root in popup
            .roots
            .iter()
            .filter(|r| at_rest && **r != popup.surface)
        {
            self.jsx.overrides.insert(*root, String::new());
        }
        // One that is mounted with the page needs the element in its first state.
        let (hook, says) = match kept {
            true => (
                "useState",
                format!("set{}{}", name[..1].to_ascii_uppercase(), &name[1..]),
            ),
            false => ("useRef", name.to_owned()),
        };
        let parent = match place {
            Point::Gap(parent, None) => Some(parent),
            _ => None,
        };
        let plain = parent.filter(|p| {
            let whole = self.plan.region.holds(doc, *p);
            whole && !self.cx.is_part(*p) && !self.jsx.overrides.contains_key(p)
        });
        let tag = plain.map(|p| self.jsx.tag(p));
        let known = tag.as_deref().and_then(dom_type);
        let ty = match (plain, known) {
            (Some(parent), Some(ty)) => {
                let attrs = self.jsx.extra_attrs.entry(parent).or_default();
                attrs.push(format!("ref={{{says}}}"));
                ty
            }
            _ => {
                let around = match place {
                    Point::Gap(parent, _) => Some(parent),
                    Point::Node(node) => doc.node(node).parent,
                };
                let phrase = around.is_some_and(|p| holds_phrases(&doc.node(p).tag));
                let tag = if phrase { "span" } else { "div" };
                let here = format!("<{tag} ref={{{says}}} className=\"contents\" />\n");
                match place {
                    Point::Gap(parent, before) => {
                        self.jsx
                            .inserts
                            .entry((parent, before))
                            .or_default()
                            .push(here);
                    }
                    Point::Node(node) => {
                        self.jsx.overrides.insert(node, here);
                    }
                }
                dom_type(tag).unwrap_or_default()
            }
        };
        self.hook(hook);
        self.before.push(match kept {
            true => format!("const [{name}, {says}] = useState<{ty} | null>(null)"),
            false => format!("const {name} = useRef<{ty}>(null)"),
        });
        vec![format!("container={{{name}}}")]
    }

    /// The popup with everything Base UI has around it. Its parts have to be written before.
    /// `place`: what to call the element that stands where the popup goes.
    fn portal(&mut self, p: Primitive, popup: &Popup, place: &str) -> String {
        let doc = self.cx.doc;
        // First of all what it holds: its place can be the one it has in the page.
        let window = matches!(p, Primitive::Dialog | Primitive::AlertDialog);
        let mut own: Vec<String> = Vec::new();
        let mut inside = None;
        match position(doc, popup) {
            _ if window => {}
            // Base UI hides the element around a closed one, and `contents` would undo that.
            Position::ByStyle if popup.is_taken_out(doc) => {
                own.push("className=\"data-open:contents\"".to_owned());
            }
            Position::ByStyle => own.push("className=\"contents\"".to_owned()),
            Position::InFlow => own.push("className=\"static! transform-none!\"".to_owned()),
            Position::Measured { beside, around } => {
                own.extend(beside);
                if around != popup.surface {
                    let class = self.jsx.class_value(around);
                    own.extend((!class.is_empty()).then(|| prop("className", &class)));
                    inside = Some(self.jsx.children(around, 2));
                }
            }
        }
        let inside = inside.unwrap_or_else(|| {
            let roots = popup.roots.iter().filter(|r| doc.node(**r).is_element());
            let indent = if window { 1 } else { 2 };
            roots.map(|r| self.jsx.render(*r, indent)).collect()
        });
        let mut attrs = self.container(popup, place);
        attrs.push("className=\"contents\"".to_owned());
        if self.is_kept(popup) {
            attrs.push("keepMounted".to_owned());
        }
        let portal = self.part_of(p, "Portal");
        if window {
            return element(&portal, &attrs, Some(&inside), 0);
        }
        if p == Primitive::Select {
            own.push("alignItemWithTrigger={false}".to_owned());
        }
        // One with a box of its own would lose it while it is closed.
        let boxed = !own.iter().any(|a| a == "className=\"contents\"");
        if popup.at_rest(doc) && !popup.is_taken_out(doc) && boxed {
            own.push("hidden={false}".to_owned());
        }
        let positioner = self.part_of(p, "Positioner");
        let positioner = element(&positioner, &own, Some(&inside), 1);
        element(&portal, &attrs, Some(&positioner), 0)
    }

    /// The parts of a menu, from the inside out.
    fn menu(&mut self, menu: NodeId) {
        let doc = self.cx.doc;
        let within = |n: NodeId| {
            let mut around = doc.ancestors(n);
            around.find(|a| doc.node(*a).role() == Some("menu")) == Some(menu)
        };
        let p = Primitive::Menu;
        let mut items: Vec<Part> = self
            .m
            .parts
            .iter()
            .filter(|i| within(i.node))
            .cloned()
            .collect();
        let radios: Vec<NodeId> = (items.iter())
            .filter(|i| i.part == "RadioItem")
            .map(|i| i.node)
            .collect();
        items.sort_by_key(|i| std::cmp::Reverse(i.node));
        for item in &items {
            // Another menu opens from it, which is a component of its own.
            if self.jsx.overrides.contains_key(&item.node) {
                continue;
            }
            let on = doc.node(item.node).aria_bool("aria-checked") == Some(true);
            let own = match item.part.as_str() {
                "RadioItem" => vec![prop("value", item.key.as_deref().unwrap_or(""))],
                "CheckboxItem" => vec![format!("defaultChecked={{{on}}}")],
                "Item" | "LinkItem" | "Separator" => Vec::new(),
                _ => continue,
            };
            self.put(item.node, p, &item.part, &own);
        }
        if radios.is_empty() {
            return;
        }
        let checked = (items.iter())
            .filter(|i| i.part == "RadioItem")
            .find(|i| doc.node(i.node).aria_bool("aria-checked") == Some(true));
        let own: Vec<String> = (checked.and_then(|i| i.key.as_deref()))
            .map(|key| prop("defaultValue", key))
            .into_iter()
            .collect();
        let around = doc.lowest_common_ancestor(&radios).unwrap_or(menu);
        if around != menu && doc.node(around).role() == Some("group") {
            self.put(around, p, "RadioGroup", &own);
        } else {
            let group = self.part_of(p, "RadioGroup");
            let mut attrs = own;
            attrs.push("className=\"contents\"".to_owned());
            let inside = element(&group, &attrs, Some(&self.jsx.children(menu, 1)), 1);
            let popup = self.written(menu, p, "Popup", &[], Some(&inside));
            self.jsx.overrides.insert(menu, popup);
        }
    }

    /// The options of a list. The component maps over them when they differ only in their words.
    fn options(&mut self, list: NodeId) -> Result<(), String> {
        let doc = self.cx.doc;
        let p = self.m.primitive;
        let all: Vec<Part> = (self.m.parts.iter())
            .filter(|i| i.part == "Item" && doc.is_ancestor(list, i.node))
            .cloned()
            .collect();
        if all.is_empty() || all.iter().any(|i| i.key.is_none()) {
            return Err("the page does not have the options of the list".into());
        }
        let key = |i: &Part| ts_string(i.key.as_deref().unwrap_or(""));
        let label = |i: &Part| ts_string(&doc.visible_text(i.node, 200));
        let rows: String = (all.iter())
            .map(|i| format!("  {{ value: {}, label: {} }},\n", key(i), label(i)))
            .collect();
        self.above
            .push_str(&format!("\nconst items = [\n{rows}]\n"));
        let parent = |i: &Part| doc.node(i.node).parent;
        let plain = |i: &Part| {
            let differs = |a: &str| {
                !matches!(a, "id" | "class" | "role" | "tabindex" | "type" | "value")
                    && !a.starts_with("data-")
                    && !a.starts_with("aria-")
            };
            plain_label(doc, i.node).is_some()
                && doc.element_children(i.node).next().is_none()
                && !doc.node(i.node).attrs.keys().any(|a| differs(a))
        };
        let first = &all[0];
        let same = |i: &Part| {
            parent(i) == parent(first)
                && doc.node(i.node).tag == doc.node(first.node).tag
                && self.jsx.class_value(i.node) == self.jsx.class_value(first.node)
        };
        let holds = parent(first).map_or(0, |list| doc.element_children(list).count());
        let mapped = holds == all.len() && all.iter().all(|i| plain(i) && same(i));
        if p == Primitive::Combobox {
            if !mapped {
                self.gaps.push("the options of the list differ in more than their words: all are written like the first, with their words alone".into());
            }
            let own = ["key={item.value}".to_owned(), "value={item}".to_owned()];
            let item = self.written(first.node, p, "Item", &own, Some("  {item.label}\n"));
            let list = parent(first).unwrap_or(list);
            let each = format!(
                "{{(item: (typeof items)[number]) => (\n{})}}\n",
                indent_block(&item, 1)
            );
            self.over_children(list, &each);
            return Ok(());
        }
        if mapped {
            let own = [
                "key={item.value}".to_owned(),
                "value={item.value}".to_owned(),
            ];
            let item = self.written(first.node, p, "Item", &own, Some("  {item.label}\n"));
            let each = format!("{{items.map((item) => (\n{}))}}\n", indent_block(&item, 1));
            self.over_children(parent(first).unwrap_or(list), &each);
            return Ok(());
        }
        let parts = self.m.parts.iter();
        let mut parts: Vec<Part> = (parts.filter(|i| doc.is_ancestor(list, i.node)))
            .cloned()
            .collect();
        parts.sort_by_key(|i| std::cmp::Reverse(i.node));
        for part in &parts {
            let own = match part.part.as_str() {
                "Item" => vec![prop("value", part.key.as_deref().unwrap_or(""))],
                "Group" | "GroupLabel" => Vec::new(),
                _ => continue,
            };
            self.put(part.node, p, &part.part, &own);
        }
        Ok(())
    }

    /// Let `markup` stand for everything an element holds.
    fn over_children(&mut self, node: NodeId, markup: &str) {
        let children = self.cx.doc.node(node).children.clone();
        let mut markup = Some(markup.to_owned());
        for child in children {
            match self.cx.doc.node(child).is_element() {
                true => self
                    .jsx
                    .overrides
                    .insert(child, markup.take().unwrap_or_default()),
                false => self.jsx.text_slots.insert(child, String::new()),
            };
        }
    }

    /// The text of a button that says which option is chosen.
    fn value(&mut self) {
        let doc = self.cx.doc;
        let Some(text) = self
            .m
            .parts
            .iter()
            .find(|p| p.part == "Value")
            .map(|p| p.node)
        else {
            return;
        };
        let around = doc.node(text).parent.filter(|p| {
            let alone = doc
                .node(*p)
                .children
                .iter()
                .all(|c| *c == text || doc.node(*c).text.as_deref().is_some_and(is_blank));
            alone && !self.cx.is_part(*p)
        });
        let p = self.m.primitive;
        match around {
            Some(around) => {
                let markup = self.written(around, p, "Value", &[], Some(""));
                self.jsx.overrides.insert(around, markup);
            }
            None => {
                let name = self.part("Value");
                self.jsx.text_slots.insert(text, format!("<{name} />"));
            }
        }
    }

    /// What a popup that the page has all the time needs so that it is there while it is closed,
    /// the way it was.
    fn closed(&self, popup: &Popup) -> Vec<String> {
        let mut own = self.there(popup, popup.surface);
        if popup.is_kept_away(self.cx.doc) {
            own.push("inert={!open}".to_owned());
        }
        own
    }

    /// Base UI takes the closed parts of a dialog out of the page. Is this one in it?
    fn there(&self, popup: &Popup, part: NodeId) -> Vec<String> {
        let doc = self.cx.doc;
        let window = matches!(self.m.primitive, Primitive::Dialog | Primitive::AlertDialog);
        match window && popup.at_rest(doc) && laid_out(doc, part) {
            true => vec!["hidden={false}".to_owned()],
            false => Vec::new(),
        }
    }

    /// The parts of a dialog, or of a popup with a title.
    fn window(&mut self, popup: &Popup) {
        let doc = self.cx.doc;
        let mut parts: Vec<Part> = (self.m.parts.iter())
            .filter(|p| {
                matches!(
                    p.part.as_str(),
                    "Title" | "Description" | "Close" | "Backdrop"
                )
            })
            .cloned()
            .collect();
        parts.sort_by_key(|p| std::cmp::Reverse(p.node));
        for part in parts {
            let behind = part.part == "Backdrop";
            // The capture had another component written there.
            if behind || !self.jsx.overrides.contains_key(&part.node) {
                let own = if behind {
                    self.there(popup, part.node)
                } else {
                    Vec::new()
                };
                self.put(part.node, self.m.primitive, &part.part, &own);
            }
        }
        // Base UI leaves it to the page to say what a tip is.
        let role = doc.node(popup.surface).attr("role");
        let tip = role.filter(|r| self.m.primitive == Primitive::Tooltip && *r == "tooltip");
        let mut own: Vec<String> = tip.map(|r| format!("role=\"{r}\"")).into_iter().collect();
        own.extend(self.closed(popup));
        self.put(popup.surface, self.m.primitive, "Popup", &own);
    }

    /// Does the page keep the visitor from scrolling while this is open?
    fn holds_the_page(&self, popup: &Popup) -> bool {
        let Some(state) = popup.state else {
            return false;
        };
        self.cx.doc.states()[state].changed.iter().any(|c| {
            let after = c.after.as_deref().unwrap_or("");
            is_page(self.cx.doc, c.node)
                && (after.contains("hidden") && c.before.as_deref() != Some(after)
                    || c.attribute == "data-scroll-locked")
        })
    }
}

/// A control with one popup.
pub(super) fn popup(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let doc = cx.doc;
    let mut draft = Draft::new(cx, m);
    let [popup] = &draft.plan.popups[..] else {
        return Err("nothing says what it opens".into());
    };
    let p = m.primitive;
    draft.unplace(popup);
    let mut root: Vec<String> = Vec::new();
    if !draft.plan.effects.is_empty() || popup.is_kept_away(doc) {
        draft.state("open", "(false)");
        draft.follow(&Says::flag("open", false));
        root.extend([
            "open={open}".to_owned(),
            "onOpenChange={setOpen}".to_owned(),
        ]);
    }
    let hovered = popup
        .state
        .is_some_and(|s| doc.states()[s].action == Action::Hover);
    let mut trigger: Vec<String> = Vec::new();
    let submenu = p == Primitive::Menu && {
        let mut around = doc.ancestors(popup.trigger);
        around.any(|a| doc.node(a).role() == Some("menu"))
    };
    match p {
        Primitive::Select | Primitive::Combobox => {
            draft.options(popup.surface)?;
            root.insert(0, "items={items}".to_owned());
            let chosen = m.props.get("defaultValue");
            if p == Primitive::Select {
                draft.value();
                root.extend(chosen.map(|key| prop("defaultValue", key)));
                let own = draft.closed(popup);
                draft.put(popup.surface, p, "Popup", &own);
            } else {
                let own = draft.closed(popup);
                let list = draft.written(popup.surface, p, "List", &own, None);
                let around = draft.part("Popup");
                let class = ["className=\"contents\"".to_owned()];
                let around = element(&around, &class, Some(&indent_block(&list, 1)), 0);
                draft.jsx.overrides.insert(popup.surface, around);
            }
        }
        Primitive::Menu => {
            draft.menu(popup.surface);
            if !draft.jsx.overrides.contains_key(&popup.surface) {
                let own = draft.closed(popup);
                draft.put(popup.surface, p, "Popup", &own);
            }
        }
        _ => draft.window(popup),
    }
    // A list and a menu keep the page from scrolling unless told not to; a dialog is told by the
    // page.
    let free = match p {
        Primitive::Select | Primitive::Menu => !submenu && !draft.holds_the_page(popup),
        Primitive::Dialog => m.props.get("modal").is_some_and(|v| v == "false"),
        _ => false,
    };
    if free {
        root.push("modal={false}".to_owned());
    }
    if hovered && !submenu {
        if p != Primitive::Tooltip {
            trigger.push("openOnHover".to_owned());
        }
        trigger.extend(HOVER.split(' ').map(str::to_owned));
    }
    let portal = draft.portal(p, popup, "place");
    let part = match p {
        Primitive::Combobox => "Input",
        _ if submenu => "SubmenuTrigger",
        _ => "Trigger",
    };
    let inside = (part == "Input").then_some("");
    let control = draft.written(popup.trigger, p, part, &trigger, inside);
    draft
        .jsx
        .overrides
        .insert(popup.trigger, format!("{control}{portal}"));
    let root_part = draft.part(if submenu { "SubmenuRoot" } else { "Root" });
    let inside = draft.region(3);
    let markup = element(&root_part, &root, Some(&inside), 2);
    Ok(draft.finish(name, &markup))
}

/// The menus of a menu bar.
pub(super) fn menubar(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let doc = cx.doc;
    let mut draft = Draft::new(cx, m);
    if draft.plan.popups.is_empty() {
        return Err("nothing says what its menus hold".into());
    }
    if !draft.plan.effects.is_empty() {
        draft.gaps.push(
            "what else its menus change on the page while they are open is not written".into(),
        );
    }
    let holds = |popup| draft.holds_the_page(popup);
    let free = !draft.plan.popups.iter().any(holds);
    for popup in &draft.plan.popups {
        draft.unplace(popup);
        draft.menu(popup.surface);
        if !draft.jsx.overrides.contains_key(&popup.surface) {
            draft.put(popup.surface, Primitive::Menu, "Popup", &[]);
        }
        let place = format!("{}Place", ident(popup.key.as_deref().unwrap_or("menu")));
        let portal = draft.portal(Primitive::Menu, popup, &place);
        let control = draft.written(popup.trigger, Primitive::Menu, "Trigger", &[], None);
        let root = draft.part_of(Primitive::Menu, "Root");
        let own: &[String] = if free {
            &["modal={false}".to_owned()]
        } else {
            &[]
        };
        let inside = indent_block(&format!("{control}{portal}"), 1);
        let markup = element(&root, own, Some(&inside), 0);
        draft.jsx.overrides.insert(popup.trigger, markup);
    }
    let bar = m
        .parts
        .iter()
        .find(|p| p.part.is_empty())
        .map_or(m.root, |p| p.node);
    let mut own: Vec<String> = Vec::new();
    if free {
        own.push("modal={false}".to_owned());
    }
    if doc.node(bar).attr("aria-orientation") == Some("vertical") {
        own.push("orientation=\"vertical\"".to_owned());
    }
    draft.put(bar, Primitive::Menubar, "", &own);
    let markup = draft.one(2);
    Ok(draft.finish(name, &markup))
}

/// Menus that open while the pointer is on their buttons, in one place under a navigation.
pub(super) fn navigation(cx: &Cx<'_>, m: &Match, name: &str) -> Result<Comp, String> {
    let doc = cx.doc;
    let p = Primitive::NavigationMenu;
    let mut draft = Draft::new(cx, m);
    let Some(first) = draft.plan.popups.first() else {
        return Err("nothing says what its menus hold".into());
    };
    let list = m
        .parts
        .iter()
        .find(|p| p.part == "List")
        .map_or(m.root, |p| p.node);
    let mut root = vec![
        "render={<div />}".to_owned(),
        "className=\"contents\"".to_owned(),
    ];
    let keys: Vec<String> = (m.parts.iter())
        .filter(|p| p.part == "Trigger")
        .filter_map(|p| p.key.clone())
        .collect();
    if !draft.plan.effects.is_empty() {
        draft.state("value", "<string | null>(null)");
        let shown = m.shown.iter().filter_map(|s| s.key.clone()).collect();
        draft.follow(&Says::OneOf(&keys, shown));
        root.extend([
            "value={value}".to_owned(),
            "onValueChange={setValue}".to_owned(),
        ]);
    }
    if draft.plan.popups.iter().any(|p| p.place != first.place) {
        draft.gaps.push("the menus open in different places on the original and in the place of the first one here".into());
    }
    let container = draft.container(first, "place");
    for popup in &draft.plan.popups {
        let content = match popup.roots[..] {
            [one] => draft.written(one, p, "Content", &[], None),
            _ => {
                let content = draft.part("Content");
                let inside: String = popup
                    .roots
                    .iter()
                    .map(|r| draft.jsx.render(*r, 1))
                    .collect();
                element(
                    &content,
                    &["className=\"contents\"".to_owned()],
                    Some(&inside),
                    0,
                )
            }
        };
        let control = draft.written(popup.trigger, p, "Trigger", &[], None);
        let both = format!("{control}{content}");
        let value = prop("value", popup.key.as_deref().unwrap_or(""));
        let item = (m.parts.iter()).find(|i| i.part == "Item" && i.key == popup.key);
        match item.map(|i| i.node).filter(|i| *i != popup.trigger) {
            Some(item) => {
                draft.jsx.overrides.insert(popup.trigger, both);
                draft.put(item, p, "Item", &[value]);
            }
            // The button is by itself in the list.
            None => {
                let item = draft.part("Item");
                let own = [
                    value,
                    "render={<div />}".to_owned(),
                    "className=\"contents\"".to_owned(),
                ];
                let markup = element(&item, &own, Some(&indent_block(&both, 1)), 0);
                draft.jsx.overrides.insert(popup.trigger, markup);
            }
        }
    }
    // The others in the list that lead somewhere are reached with the same keys.
    for child in doc.element_children(list) {
        if doc.node(child).role() == Some("link") && !draft.jsx.overrides.contains_key(&child) {
            draft.put(child, p, "Link", &[]);
        }
    }
    draft.put(list, p, "List", &[]);
    let viewport = element(
        &draft.part("Viewport"),
        &["className=\"contents\"".to_owned()],
        None,
        3,
    );
    let own = [
        "render={<div />}".to_owned(),
        "className=\"contents\"".to_owned(),
    ];
    let popup = element(&draft.part("Popup"), &own, Some(&viewport), 2);
    let own = ["className=\"static! transform-none!\"".to_owned()];
    let positioner = element(&draft.part("Positioner"), &own, Some(&popup), 1);
    let mut own = container;
    own.push("className=\"contents\"".to_owned());
    let portal = element(&draft.part("Portal"), &own, Some(&positioner), 0);
    let inside = format!("{}{portal}", draft.jsx.overrides[&list]);
    let root_part = draft.part("Root");
    let markup = element(&root_part, &root, Some(&indent_block(&inside, 1)), 0);
    draft.jsx.overrides.insert(list, markup);
    let markup = draft.one(2);
    Ok(draft.finish(name, &markup))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_measured_place_is_a_side_and_an_offset() {
        let control = rect(100.0, 100.0, 80.0, 40.0);
        let at = |x, y| beside(control, rect(x, y, 200.0, 100.0)).join(" ");
        assert_eq!(
            at(100.0, 148.0),
            r#"side="bottom" align="start" sideOffset={8}"#
        );
        assert_eq!(at(-20.0, 140.0), r#"side="bottom" align="end""#);
        assert_eq!(
            at(40.0, -4.0),
            r#"side="top" align="center" sideOffset={4}"#
        );
        assert_eq!(
            at(184.0, 96.0),
            r#"side="right" align="start" sideOffset={4} alignOffset={-4}"#
        );
        // Over its control.
        assert_eq!(
            at(100.0, 96.0),
            r#"side="bottom" align="start" sideOffset={-44}"#
        );
    }
}
