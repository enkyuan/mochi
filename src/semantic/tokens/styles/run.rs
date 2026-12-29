//! Orchestration: tokenize a capture, translate one page's computed author styles into
//! utilities and recipes, prove equality, and describe what could not be translated.

use super::super::capture::{Corpus, Snapshot};
use super::super::cascade::{Cascade, SheetInput};
use super::super::css::{self, Item, Node, Sheet};
use super::super::eval::Metrics;
use super::super::inventory::semantic_class;
use super::super::pipeline::{self, Output};
use super::super::plan::{Options, TokenSet};
use super::super::selector::{Dom, Simple};
use super::super::verify::{environment, theme_as_root_sheet, theme_definitions};
use super::align;
use super::attribute;
use super::base::{Base, Floor, PageSheets};
use super::classes::{Speller, Theme};
use super::closing::Closing;
use super::compose::{Looks, classes_of, floor_of};
use super::contained::{self, Containers, InContainer, Queried, When};
use super::emit::{LookLayers, pseudo_css, recipe_css};
use super::inherited::{self, inherited};
use super::layers::{
    AtWidth, ElementLayers, ForcedDom, Layer, Overlay, Settle, State, Widths, layer_for, layer_of,
    place, place_look, reveal_plan, scrolled_plan, settle_plan, undecided_plan, width_breakpoints,
};
use super::normal::{Normal, Vars};
use super::par;
use super::switches::{
    Controls, EditedDom, NodeGate, Overrides, Slot, SwitchPlan, hides, native_details, shown_value,
};
use super::tailwind;
use super::verify::{Expected, RevealRanges, StyleCheck, check, unreachable_state_rules};
use crate::evidence::operated::Recorded;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct StyleOptions {
    pub tokens: Options,
    /// A Tailwind package directory; `None` locates one (see [`tailwind::locate`]).
    pub tailwind_dir: Option<PathBuf>,
    /// Recipe names already in use by other pages of the same project: this page's recipes take
    /// other names, so one stylesheet can carry the recipes of several pages.
    pub reserved_names: BTreeSet<String>,
    /// The recipes of these pages ([`StylePlan::recipes`]): one that says the same keeps its name.
    pub known_recipes: BTreeMap<String, String>,
    /// Also use the other captured viewports of the same page (`page-00000-375x812.json` next to
    /// `page-00000-1440x900.json`): where an element's styles at a narrower captured width differ
    /// from what the primary snapshot gives there, that width interval follows the capture.
    pub viewport_overlays: bool,
    /// The controls the project rebuilds, with the attribute each part carries at run time: their
    /// open and selected looks become variants on those attributes. `<details>` needs no entry.
    pub controls: Controls,
    /// What operating the controls of the page showed: the switches say which state is theirs.
    pub recorded: Arc<Recorded>,
}

impl StyleOptions {
    pub fn standard() -> StyleOptions {
        StyleOptions {
            tokens: Options::default(),
            tailwind_dir: None,
            reserved_names: BTreeSet::new(),
            known_recipes: BTreeMap::new(),
            viewport_overlays: true,
            controls: Controls::default(),
            recorded: Arc::default(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct StyleReport {
    pub schema_version: u32,
    pub page: String,
    pub status: &'static str,
    /// What produced the CSS the equality check ran against.
    pub oracle: String,
    pub tokens_status: String,
    pub viewport: [u32; 2],
    pub breakpoints: Vec<u32>,
    pub elements_translated: usize,
    pub utilities: UtilityStats,
    pub recipes: RecipeStats,
    pub check: StyleCheck,
    pub switches: SwitchStats,
    pub untranslated: Untranslated,
    pub gaps: Vec<String>,
}

/// What the translation found out about the controls of the page.
#[derive(Debug, Default, Serialize)]
pub struct SwitchStats {
    /// Members of controls (an accordion item, a tab), and how many the capture shows on.
    pub members: usize,
    pub captured_on: usize,
    /// Changes the original makes to its markup when one is operated, by kind of slot.
    pub edits: BTreeMap<String, usize>,
    /// Elements inside a control, and those that look different while it is on.
    pub elements: usize,
    pub elements_that_change: usize,
    /// Members whose stylesheets have no look for the other state.
    pub without_a_second_look: Vec<String>,
    /// Elements something still hid with their control on, at every width: the declaration that
    /// hides them is dropped. An assumption, not a translation.
    pub shown_by_assumption: Vec<String>,
    /// Closed panels that no rule takes out of sight (the page hides them with an attribute the
    /// rebuilt part does not have, or only what is around them clips them): they get what hides
    /// the other closed panels of the control, else `display: none`. An assumption as well.
    pub closed_by_assumption: Vec<String>,
    /// Controls for which that is not possible: the closed panels hold the open one in its place.
    pub closed_in_place: Vec<String>,
    /// Elements that look different in the capture because a control they are not part of is on
    /// (`.switch[aria-checked="true"] ~ .price`), or another member of theirs
    /// (`.list:has(.item.is-open) .item`). Such effects are not translated: the first keep the
    /// captured look, the second look as if the others were off.
    pub changed_by_another_member: usize,
    /// Controls that were seen to change something elsewhere on the page that is not written.
    pub left_out_elsewhere: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct UtilityStats {
    pub distinct_classes: usize,
    pub named_utilities: usize,
    pub token_backed: usize,
    pub arbitrary_properties: usize,
    pub arbitrary_by_property: BTreeMap<String, usize>,
    pub variant_classes: usize,
    pub average_per_element: f64,
}

#[derive(Debug, Default, Serialize)]
pub struct RecipeStats {
    pub fallback_hooks: usize,
    pub pseudo_element_hooks: usize,
    /// Recipes named `styled-<tag>` because no component class identifies them.
    pub nameless_recipes: usize,
    /// Recipes whose name needed a numeric suffix to stay unique (last resort).
    pub numbered_names: usize,
    pub overlap_examples: Vec<String>,
    /// What kept elements out of utilities: pairs of properties that write to the same
    /// longhand, and how many elements have them.
    pub overlaps: BTreeMap<String, usize>,
}

/// `f` on the cascade of each width, computed once per group of widths with the same rules.
pub fn per_width<T: Clone>(
    rep_of: &[usize],
    cascades: &[Cascade],
    f: impl Fn(usize, &Cascade) -> T,
) -> Vec<T> {
    let mut out: Vec<T> = Vec::with_capacity(rep_of.len());
    for (i, &r) in rep_of.iter().enumerate() {
        let v = if r == i {
            f(i, &cascades[i])
        } else {
            out[r].clone()
        };
        out.push(v);
    }
    out
}

/// How many text-bearing elements the emitted styles show or hide at the captured width (a
/// static reading of the translated layers, with opacity, `display` and inherited `visibility`).
#[derive(Debug, Default, Clone, Serialize)]
pub struct TextVisibility {
    pub text_elements: usize,
    pub visible: usize,
    pub hidden_by_opacity: usize,
    pub hidden_by_visibility: usize,
    pub hidden_by_display: usize,
}

/// What one element's final layer says about being seen.
#[derive(Debug, Clone, Copy)]
struct Visual {
    opacity: f64,
    /// `Some(true)` = `visibility: hidden` declared on the element itself.
    visibility_hidden: Option<bool>,
    display_none: bool,
}

/// `0.5`, `.5`, `50%`.
fn parse_opacity(v: &str) -> Option<f64> {
    let v = v.trim();
    match v.strip_suffix('%') {
        Some(p) => p.trim().parse::<f64>().ok().map(|n| n / 100.0),
        None => v.parse::<f64>().ok(),
    }
}

/// `computed` is the captured computed style: an opacity written as an expression (`var(--fade)`,
/// `calc(...)`) is read from it instead of counting as fully visible.
fn visual_of(layer: &Layer, computed: Option<&BTreeMap<String, String>>) -> Visual {
    let decl = |p: &str| layer.decls.get(p).map(|v| v.trim());
    Visual {
        opacity: decl("opacity")
            .map(|v| {
                parse_opacity(v)
                    .or_else(|| {
                        computed
                            .and_then(|c| c.get("opacity"))
                            .and_then(|c| parse_opacity(c))
                    })
                    .unwrap_or(1.0)
            })
            .unwrap_or(1.0),
        visibility_hidden: match decl("visibility") {
            Some("hidden") | Some("collapse") => Some(true),
            Some("visible") => Some(false),
            _ => None,
        },
        display_none: decl("display") == Some("none"),
    }
}

fn text_visibility(snap: &Snapshot, visuals: &HashMap<usize, Visual>) -> TextVisibility {
    let mut out = TextVisibility::default();
    for node in snap.elements() {
        let Some(e) = snap.element(node) else {
            continue;
        };
        if !snap.has_own_text(node) || matches!(e.tag.as_str(), "script" | "style" | "noscript") {
            continue;
        }
        // Text in <head> (the title) is not page text.
        let mut up = Some(node);
        let mut in_head = false;
        while let Some(n) = up {
            if snap.element(n).is_some_and(|x| x.tag == "head") {
                in_head = true;
                break;
            }
            up = snap.element(n).and_then(|x| x.parent);
        }
        if in_head {
            continue;
        }
        out.text_elements += 1;
        let (mut opacity, mut display_none, mut hidden) = (1.0f64, false, None);
        let mut cur = Some(node);
        while let Some(n) = cur {
            if let Some(v) = visuals.get(&n) {
                opacity *= v.opacity;
                display_none |= v.display_none;
                if hidden.is_none() {
                    hidden = v.visibility_hidden;
                }
            }
            cur = snap.element(n).and_then(|e| e.parent);
        }
        if display_none {
            out.hidden_by_display += 1;
        } else if hidden == Some(true) {
            out.hidden_by_visibility += 1;
        } else if opacity < 0.01 {
            out.hidden_by_opacity += 1;
        } else {
            out.visible += 1;
        }
    }
    out
}

#[derive(Debug, Default, Serialize)]
pub struct OverlayReport {
    pub viewport: String,
    /// Widths `from..to` (to = 0 means unbounded) that follow this capture.
    pub from: u32,
    pub to: u32,
    pub aligned_elements: usize,
    /// Primary-snapshot elements with no counterpart in this capture, and the reverse.
    pub primary_only: usize,
    pub other_only: usize,
    /// Property -> elements whose declaration at these widths differs from the primary's.
    pub overridden: BTreeMap<String, usize>,
    pub skipped: Option<String>,
}

/// Other captured viewports of the page `snap` belongs to: `page-00000-375x812.json` for
/// `page-00000-1440x900.json`, narrower than `snap`, widest first.
fn sibling_snapshots<'a>(corpus: &'a Corpus, snap: &Snapshot) -> Vec<&'a Snapshot> {
    let stem = |s: &Snapshot| -> Option<String> {
        let name = s
            .file
            .file_name()?
            .to_str()?
            .strip_suffix(".json")?
            .to_string();
        name.rsplit_once('-').map(|(p, _)| p.to_string())
    };
    let Some(mine) = stem(snap) else {
        return Vec::new();
    };
    let mut out: Vec<&Snapshot> = corpus
        .snapshots
        .iter()
        .filter(|s| s.file != snap.file && s.width < snap.width && stem(s).as_ref() == Some(&mine))
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.width));
    out
}

fn add_counts(into: &mut BTreeMap<String, usize>, from: BTreeMap<String, usize>) {
    for (k, v) in from {
        *into.entry(k).or_default() += v;
    }
}

impl Untranslated {
    /// Add the per-element counts a worker collected.
    fn absorb(&mut self, o: Untranslated) {
        self.canvas_elements += o.canvas_elements;
        self.important_flattened_elements += o.important_flattened_elements;
        add_counts(&mut self.undecidable_properties, o.undecidable_properties);
        add_counts(&mut self.recovered_from_computed, o.recovered_from_computed);
        add_counts(&mut self.recovered_in_states, o.recovered_in_states);
        add_counts(&mut self.settled_from_computed, o.settled_from_computed);
        self.reveal_pre_state_elements += o.reveal_pre_state_elements;
        self.scrolled_end_state_elements += o.scrolled_end_state_elements;
        self.scrolled_stale_properties += o.scrolled_stale_properties;
        for (k, v) in o.viewport_overridden {
            *self.viewport_overridden.entry(k).or_default() += v;
        }
        add_counts(
            &mut self.empty_value_declarations,
            o.empty_value_declarations,
        );
        add_counts(&mut self.animation_properties, o.animation_properties);
        add_counts(
            &mut self.mask_and_timeline_properties,
            o.mask_and_timeline_properties,
        );
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Untranslated {
    /// Property -> elements for which a rule behind an undecidable condition (the height of a
    /// container, an unknown pseudo-class) sets it. The output has what holds without that rule,
    /// or, where the capture shows that it applied, its value.
    pub undecidable_properties: BTreeMap<String, usize>,
    pub important_flattened_elements: usize,
    /// Property -> elements where the capture holds an empty value (a `var()` shorthand artifact).
    pub empty_value_declarations: BTreeMap<String, usize>,
    /// Property -> elements where an empty value (a `var()` shorthand artifact) was replaced by the
    /// captured computed value, frozen at that value.
    pub recovered_from_computed: BTreeMap<String, usize>,
    /// Properties among those that were also recovered in forced-state layers, where the resting
    /// computed value is only an approximation of the state's.
    pub recovered_in_states: BTreeMap<String, usize>,
    /// Property -> elements whose author declaration was replaced by the captured end state
    /// (script-driven reveal: opacity 0 -> 1, translate offset -> none).
    pub settled_from_computed: BTreeMap<String, usize>,
    /// Elements at opacity 0 that look like a once-only reveal (named so, offset with a fade, or
    /// shown under reduced motion) and were written in their revealed state.
    pub reveal_pre_state_elements: usize,
    /// Elements written in the end state measured after scrolling the whole page in a browser,
    /// and measured properties whose load value did not match the snapshot, summed over the
    /// primary capture and the other captured viewports (each with its own scrolled-state file).
    pub scrolled_end_state_elements: usize,
    pub scrolled_stale_properties: usize,
    /// Entries of the scrolled-state files in use that matched no element of their snapshot.
    pub scrolled_unmatched_entries: usize,
    pub text_visibility: TextVisibility,
    /// Conditions under which rules never apply at any sampled width/environment (`@media print`,
    /// `prefers-reduced-motion: reduce`): their declarations are not in the output.
    pub never_applicable_conditions: BTreeMap<String, usize>,
    /// Conditions on features that are fixed, not varied, in the analysis (height, orientation,
    /// resolution, `prefers-*`, hover/pointer) and were evaluated once.
    pub environment_conditions: BTreeMap<String, usize>,
    /// At-rules neither translated nor carried (`@page`, ...).
    pub at_rules_dropped: BTreeMap<String, usize>,
    /// Custom properties used by translated declarations but defined nowhere in the output.
    pub unresolved_variables: Vec<String>,
    /// Custom properties read by the page's own styles but declared nowhere in them either (a bug
    /// of the site): the declaration is invalid at computed-value time before and after, so they
    /// are carried unchanged and do not make the check incomplete.
    pub undefined_in_original: Vec<String>,
    /// Rules that need both a state (hover, focus ...) and a reduced-motion condition: the
    /// combination is not translated.
    pub reduced_motion_with_state: usize,
    /// What the other captured viewports contributed (see `StyleOptions::viewport_overlays`).
    pub viewport_overlays: Vec<OverlayReport>,
    #[serde(skip)]
    viewport_overridden: BTreeMap<(usize, String), usize>,
    pub state_rules_on_ancestors_or_pseudo_elements: usize,
    pub state_rule_examples: Vec<String>,
    pub rules_for_other_pseudo_elements: usize,
    pub other_pseudo_element_examples: Vec<String>,
    pub animation_properties: BTreeMap<String, usize>,
    pub mask_and_timeline_properties: BTreeMap<String, usize>,
    pub canvas_elements: usize,
    pub at_rules_carried_verbatim: BTreeMap<String, usize>,
}

pub struct StylePlan {
    /// Class string per element (capture node index).
    pub classes: HashMap<usize, String>,
    /// What an element keeps in its `style` attribute: values of its own.
    pub styles: HashMap<usize, String>,
    /// The names there are for values, with those that Tailwind brings.
    pub theme: Theme,
    /// Relative path -> content: the token files plus `src/styles/recipes.css`,
    /// `src/styles/at-rules.css`, the class map and the report.
    pub files: BTreeMap<String, String>,
    pub report: StyleReport,
    pub tokens: TokenSet,
    /// Names of the recipes `recipes.css` defines, and of the controls that classes ask for: no
    /// other look may take them.
    pub recipe_names: BTreeSet<String>,
    /// The plain CSS of each recipe, with [`HOOK`] for its name, and that name.
    pub recipes: BTreeMap<String, String>,
    /// The elements around the members of a control that have to say which one is on: a look
    /// asks for it.
    pub signs: BTreeSet<usize>,
}

const SKIPPED_TAGS: &[&str] = &[
    "head", "title", "meta", "link", "style", "script", "base", "noscript", "template",
];

const RESERVED: &[&str] = &[
    "container",
    "prose",
    "sr-only",
    "not-sr-only",
    "truncate",
    "underline",
    "line-through",
    "overline",
    "antialiased",
    "ring",
    "border",
    "shadow",
    "rounded",
    "blur",
    "transition",
    "transform",
    "filter",
    "outline",
    "grid",
    "flex",
    "block",
    "inline",
    "hidden",
    "table",
    "static",
    "fixed",
    "absolute",
    "relative",
    "sticky",
    "invisible",
    "visible",
    "isolate",
    "contents",
    "italic",
    "uppercase",
    "lowercase",
    "capitalize",
    "grow",
    "shrink",
];

fn uses_states(cascade: &Cascade) -> BTreeSet<State> {
    fn visit(simples: &[Simple], out: &mut BTreeSet<State>) {
        for s in simples {
            match s {
                Simple::Pseudo(n) => match n.as_str() {
                    "hover" => {
                        out.insert(State::Hover);
                    }
                    "active" => {
                        out.insert(State::Active);
                    }
                    "focus-within" => {
                        out.insert(State::FocusWithin);
                    }
                    "focus" => {
                        out.insert(State::Focus);
                        out.insert(State::FocusWithin);
                    }
                    "focus-visible" => {
                        out.insert(State::FocusVisible);
                        out.insert(State::Focus);
                        out.insert(State::FocusWithin);
                    }
                    _ => {}
                },
                Simple::Is(l) | Simple::Where(l) | Simple::Not(l) => {
                    for c in &l.0 {
                        for k in &c.compounds {
                            visit(&k.simples, out);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeSet::new();
    for rule in &cascade.rules {
        if let Some(last) = rule.complex.compounds.last() {
            visit(&last.simples, &mut out);
        }
        if rule.condition.contains("prefers-reduced-motion") {
            out.insert(State::ReducedMotion);
        }
    }
    out
}

/// `@keyframes`, `@font-face`, `@property` and friends, outside any style rule, kept as written.
fn at_rules(sheets: &[&Sheet]) -> (String, BTreeMap<String, usize>) {
    fn collect(nodes: &[Node], out: &mut Vec<Node>) {
        for node in nodes {
            if let Node::At(at) = node {
                match at.name.as_str() {
                    "keyframes"
                    | "-webkit-keyframes"
                    | "font-face"
                    | "property"
                    | "counter-style"
                    | "font-feature-values"
                    | "font-palette-values"
                    | "position-try"
                    | "view-transition" => out.push(node.clone()),
                    "layer" | "media" | "supports" => {
                        if let Some(items) = &at.items {
                            let mut inner = Vec::new();
                            let nodes: Vec<Node> = items
                                .iter()
                                .filter_map(|i| match i {
                                    Item::Rule(n) => Some(n.clone()),
                                    Item::Decl(_) => None,
                                })
                                .collect();
                            collect(&nodes, &mut inner);
                            if at.name == "layer" {
                                out.extend(inner);
                            } else if !inner.is_empty() {
                                let mut wrapped = at.clone();
                                wrapped.items = Some(inner.into_iter().map(Item::Rule).collect());
                                out.push(Node::At(wrapped));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let mut nodes = Vec::new();
    for sheet in sheets {
        collect(&sheet.nodes, &mut nodes);
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for n in &nodes {
        if let Node::At(a) = n {
            *counts.entry(a.name.clone()).or_default() += 1;
        }
    }
    (Sheet { nodes }.to_css(), counts)
}

/// Layers per width interval and per forced state.
type Layers = (Vec<Layer>, BTreeMap<State, Vec<Layer>>);

/// One element's cascade at every width, at rest and in every forced state.
struct Resolver<'a> {
    snap: &'a Snapshot,
    cascades: &'a [Cascade],
    /// The same under reduced motion; empty when no rule asks for it.
    reduced: &'a [Cascade],
    /// First width interval with the same active rules, per interval.
    rep_of: &'a [usize],
    states: &'a BTreeSet<State>,
    /// The classes the elements have instead of their own, and of their inline styles.
    classes: Option<&'a HashMap<usize, String>>,
}

impl Resolver<'_> {
    /// `container`: what the queries over the element ask, and the size to look at.
    fn layers(
        &self,
        overrides: &Overrides,
        node: usize,
        container: Option<(&Queried, usize)>,
    ) -> Layers {
        let recover = self.snap.computed(node);
        let edited = EditedDom {
            inner: self.snap,
            overrides,
        };
        let plain = ForcedDom {
            inner: &edited,
            forced: None,
            classes: self.classes,
            styles: None,
        };
        fn sized<'a, D: Dom + ?Sized>(
            inner: &'a D,
            node: usize,
            container: Option<(&'a Queried, usize)>,
            width: usize,
        ) -> InContainer<'a, D> {
            InContainer {
                inner,
                node,
                queried: container.map(|(q, _)| q),
                width,
                size: container.map_or(0, |(_, size)| size),
            }
        }
        let t_rest = std::time::Instant::now();
        let rest: Vec<Layer> = per_width(self.rep_of, self.cascades, |i, c| {
            layer_of(c, &sized(&plain, node, container, i), node, recover)
        });
        tick(&T_REST, t_rest);
        let t_states = std::time::Instant::now();
        let mut states: BTreeMap<State, Vec<Layer>> = BTreeMap::new();
        for &state in self.states {
            if state == State::ReducedMotion {
                // The environment, not the element, changes: resolve under reduced motion
                // wherever that activates a different set of rules.
                let layers: Vec<Layer> = per_width(self.rep_of, self.cascades, |i, c| {
                    if self.reduced[i].fingerprint() == c.fingerprint() {
                        rest[i].clone()
                    } else {
                        layer_of(
                            &self.reduced[i],
                            &sized(&plain, node, container, i),
                            node,
                            recover,
                        )
                    }
                });
                states.insert(state, layers);
                continue;
            }
            let dom = ForcedDom {
                inner: &edited,
                forced: Some((node, state)),
                classes: self.classes,
                styles: None,
            };
            // A state no rule can react to on this element leaves its layer as it rests.
            let layers: Vec<Layer> = per_width(self.rep_of, self.cascades, |i, c| {
                if c.state_matters(&dom, node) {
                    layer_of(c, &sized(&dom, node, container, i), node, recover)
                } else {
                    rest[i].clone()
                }
            });
            states.insert(state, layers);
        }
        tick(&T_STATES, t_states);
        (rest, states)
    }
}

/// To compare declared values of an element with its computed style.
fn metrics(snap: &Snapshot, width: u32, computed: &BTreeMap<String, String>) -> Metrics {
    let px = |v: &String| v.strip_suffix("px")?.parse().ok();
    let root = snap.root_font_size_px().unwrap_or(16.0);
    Metrics {
        font_size: computed.get("font-size").and_then(px).unwrap_or(root),
        root_font_size: root,
        vw: f64::from(width),
        vh: f64::from(snap.height),
        layout_rounding: false,
    }
}

/// The animation an element declares: one that comes with a control's look runs when the control
/// is operated, so its end state is not the resting style.
fn animation(l: &Layer) -> Vec<(&String, &String)> {
    l.decls
        .iter()
        .filter(|(p, _)| p.starts_with("animation"))
        .collect()
}

/// The looks that end up the way the capture shows the element (`at_capture`): the captured one, if
/// it is one of them, and those with the same animation. For a part that exists to be shown
/// (`shows`) only the captured one: what a script did to it belongs to that state. None when the
/// captured look brings an animation the others lack: it runs when the control is operated.
fn settled_looks<'a>(
    looks: impl Iterator<Item = &'a Layer>,
    at_capture: &Layer,
    captured: Option<usize>,
    shows: bool,
) -> Vec<usize> {
    let animated = animation(at_capture);
    let alike: Vec<bool> = looks.map(|l| animation(l) == animated).collect();
    if !animated.is_empty() && !alike.iter().all(|a| *a) {
        return Vec::new();
    }
    (0..alike.len())
        .filter(|&i| Some(i) == captured || (!shows && alike[i]))
        .collect()
}

/// The first few of a list, for a sentence.
/// Pseudo-elements that the browser makes by itself.
const MADE_BY_THE_BROWSER: [&str; 3] = ["backdrop", "marker", "placeholder"];

/// Does the browser make this pseudo-element for an element?
fn has_pseudo(snap: &Snapshot, node: usize, pseudo: &str) -> bool {
    let tag = snap.tag(node);
    match pseudo {
        "backdrop" => tag == "dialog" || snap.attr(node, "popover").is_some(),
        "placeholder" => {
            matches!(tag, "input" | "textarea") && snap.attr(node, "placeholder").is_some()
        }
        "marker" => {
            let display = snap.computed(node).and_then(|c| c.get("display"));
            matches!(tag, "li" | "summary") || display.is_some_and(|d| d.contains("list-item"))
        }
        _ => false,
    }
}

fn some_of(list: &[String]) -> String {
    let distinct: BTreeSet<&str> = list.iter().map(String::as_str).collect();
    let mut out: Vec<&str> = distinct.iter().take(6).copied().collect();
    if distinct.len() > out.len() {
        out.push("...");
    }
    out.join("; ")
}

/// Do two sets of layers declare the same thing at every width and in every state?
fn same_look(a: &Layers, b: &Layers) -> bool {
    let same = |x: &[Layer], y: &[Layer]| {
        x.iter()
            .zip(y)
            .all(|(p, q)| p.decls == q.decls && (p.conflicts.is_empty() || p.order == q.order))
    };
    same(&a.0, &b.0) && (a.1.iter()).all(|(s, l)| b.1.get(s).is_some_and(|m| same(l, m)))
}

/// The looks of an element beside the one at rest in the narrowest container, as far as they
/// differ, and the gates it needs. `looks` has for every size of the container the one at rest
/// and the one behind each gate.
fn other_looks(
    looks: &[Layers],
    gates: &[NodeGate],
    queried: Option<&Queried>,
) -> (Vec<LookLayers>, BTreeSet<usize>) {
    let sizes: Vec<&[Layers]> = looks.chunks(gates.len() + 1).collect();
    let mut out = Vec::new();
    let mut add = |size: usize, look: usize| {
        let (rest, states) = &sizes[size][look];
        out.push(LookLayers {
            when: When {
                within: queried.and_then(|q| q.within(size)),
                gate: look.checked_sub(1).map(|at| gates[at].gate.clone()),
            },
            rest: rest.clone(),
            states: states.clone(),
        });
    };
    if sizes.iter().any(|s| !same_look(&s[0], &sizes[0][0])) {
        (1..sizes.len()).for_each(|size| add(size, 0));
    }
    let mut used = BTreeSet::new();
    for at in 0..gates.len() {
        if sizes.iter().any(|s| !same_look(&s[0], &s[at + 1])) {
            (0..sizes.len()).for_each(|size| add(size, at + 1));
            used.insert(at);
        }
    }
    (out, used)
}

/// What still hides a part while its control is on, when that is so at every width: the original
/// shows it in a way the capture does not tell (a size its script measures, a style it sets), so
/// the declaration that hides it is dropped.
fn show_plan(on: &[Layer], off: &[Layer]) -> Vec<Settle> {
    let mut out: Vec<Settle> = Vec::new();
    for (l, other) in on.iter().zip(off) {
        let clips = ["overflow", "overflow-y"].iter().any(|p| {
            l.decls
                .get(*p)
                .is_some_and(|v| v.contains("hidden") || v.contains("clip"))
        });
        let animated = animation(l) != animation(other);
        let hiding: Vec<(&String, &String)> = l
            .decls
            .iter()
            .filter(|(p, v)| {
                hides(p, v)
                    && match p.as_str() {
                        "opacity" | "visibility" => !animated,
                        "height" | "max-height" | "block-size" | "max-block-size" => clips,
                        _ => true,
                    }
            })
            .collect();
        if hiding.is_empty() {
            return Vec::new();
        }
        for (prop, author) in hiding {
            let settle = Settle {
                prop: prop.clone(),
                author: author.clone(),
                value: shown_value(prop).unwrap_or(super::layers::REVERT).into(),
            };
            if !out.contains(&settle) {
                out.push(settle);
            }
        }
    }
    out
}

static T_REST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static T_STATES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static T_PLACE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static T_PSEUDO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn tick(counter: &std::sync::atomic::AtomicU64, since: std::time::Instant) {
    counter.fetch_add(
        since.elapsed().as_micros() as u64,
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Stands for the name of a recipe until it has one.
pub const HOOK: &str = "recipe-to-be-named";

struct NodeOut {
    part: Parts,
    /// `(from, to, plan)`: the reveal of the width intervals `from..to` (0 = unbounded).
    reveal_ranges: RevealRanges,
    visual: Visual,
    settle: (Vec<usize>, Vec<Settle>),
    shown: (usize, Vec<Settle>),
    /// The element's gates that change it.
    used_gates: BTreeSet<usize>,
    changed_by_another_member: bool,
    sensitive: bool,
    untranslated: Untranslated,
    overlap_example: Option<String>,
    overlaps: BTreeSet<String>,
}

struct Parts {
    node: usize,
    utilities: Vec<String>,
    /// The declarations that stay in the `style` attribute.
    style: String,
    /// Plain CSS for [`HOOK`] when the declarations cannot be ordered as utilities.
    fallback: Option<String>,
    /// The pseudo-elements that have classes or plain CSS.
    pseudo: Vec<String>,
    /// The plain CSS of [`HOOK`] for pseudo-elements that no class can style.
    pseudo_css: String,
    semantic: Option<String>,
}

impl Parts {
    /// What the element needs a name of its own for.
    fn hook(&self) -> Option<String> {
        let css = format!(
            "{}{}",
            self.fallback.as_deref().unwrap_or(""),
            self.pseudo_css
        );
        (!css.is_empty()).then_some(css)
    }
}

fn valid_recipe_name(name: &str) -> bool {
    !name.is_empty()
        && !RESERVED.contains(&name)
        && !name.starts_with(|c: char| c.is_ascii_digit() || c == '-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A capture with its styles tokenized: what the translations of its pages start from.
pub struct Source {
    out: Output,
    corpus: Corpus,
    /// Tokenized sheets by corpus index, and the central file as a `:root` rule.
    rewritten: Vec<Sheet>,
    tokens_plain: Sheet,
    central_text: String,
    central_sheet: Sheet,
}

impl Source {
    pub fn load(capture_dir: &Path, options: &Options) -> Result<Source> {
        let out = pipeline::run(capture_dir, options)?;
        let corpus = Corpus::load(capture_dir)?;
        let central_text = out
            .files
            .get("src/styles/tokens.css")
            .context("tokens.css missing")?
            .clone();
        let central_sheet = css::parse_sheet(&central_text);
        let mut rewritten: Vec<Sheet> = vec![Sheet::default(); corpus.sheets.len()];
        for (index, sheet) in &out.styles_input {
            rewritten[*index] = sheet.clone();
        }
        Ok(Source {
            tokens_plain: theme_as_root_sheet(&central_sheet),
            out,
            corpus,
            rewritten,
            central_text,
            central_sheet,
        })
    }

    fn position(&self, page: &Path) -> Result<usize> {
        let file_name = page.file_name().context("page path has no file name")?;
        (self.corpus.snapshots.iter())
            .position(|s| s.file.file_name() == Some(file_name))
            .with_context(|| format!("no snapshot {} in the capture", page.display()))
    }

    /// The stylesheets of a snapshot in cascade order, the tokens first.
    fn inputs(&self, snap: &Snapshot) -> Vec<SheetInput<'_>> {
        let tokens = SheetInput {
            sheet: &self.tokens_plain,
            index: usize::MAX,
            media: "",
        };
        let own = (snap.sheets.iter())
            .filter(|s| !s.disabled)
            .map(|s| SheetInput {
                sheet: &self.rewritten[s.sheet],
                index: s.sheet,
                media: "",
            });
        std::iter::once(tokens).chain(own).collect()
    }

    /// The base layer that these pages share.
    pub fn base(&self, pages: &[&Path]) -> Result<Base> {
        let mut snapshots = Vec::new();
        for page in pages {
            let snapshot = &self.corpus.snapshots[self.position(page)?];
            snapshots.push((snapshot, self.inputs(snapshot)));
        }
        let pages = snapshots.iter().map(|(snapshot, inputs)| PageSheets {
            snapshot,
            inputs: inputs.as_slice(),
        });
        Ok(Base::of(&pages.collect::<Vec<_>>()))
    }
}

/// Translate one page on its own.
pub fn translate(capture_dir: &Path, page: &Path, opts: &StyleOptions) -> Result<StylePlan> {
    let mut source = Source::load(capture_dir, &opts.tokens)?;
    let base = source.base(&[page])?;
    translate_page(&mut source, &base, page, opts)
}

/// Translate one page of a project whose pages share a base layer.
pub fn translate_page(
    source: &mut Source,
    base: &Base,
    page: &Path,
    opts: &StyleOptions,
) -> Result<StylePlan> {
    let t0 = std::time::Instant::now();
    for t in [&T_REST, &T_STATES, &T_PLACE, &T_PSEUDO] {
        t.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    let lap = |what: &str| {
        if std::env::var_os("MOCHI_TOKENS_TIMING").is_some() {
            eprintln!("[{:>7.2}s] {what}", t0.elapsed().as_secs_f64());
        }
    };
    let at = source.position(page)?;
    source.corpus.snapshots[at].attach_recorded(opts.recorded.clone());
    let source: &Source = source;
    let Source {
        out,
        corpus,
        central_text,
        central_sheet,
        ..
    } = source;
    let snap: &Snapshot = &corpus.snapshots[at];
    let definitions = theme_definitions(central_sheet);
    let inputs = source.inputs(snap);
    let base_sheet = base.sheet();
    let bare: HashMap<usize, String> = HashMap::new();
    let base_input = [SheetInput {
        sheet: &base_sheet,
        index: 0,
        media: "",
    }];
    let sheet_refs: Vec<&Sheet> = inputs.iter().map(|i| i.sheet).collect();

    let root_px = snap.root_font_size_px().unwrap_or(16.0);
    let unit = out.tokens.spacing.as_ref().map(|s| s.base_px);
    let theme = Theme::new(&definitions, unit).with_spacing(root_px);
    let inline = || (snap.elements()).filter_map(|n| snap.attr(n, "style"));
    let own = || inputs.iter().skip(1).map(|i| i.sheet);
    let speller = Speller::new(
        theme.clone(),
        Normal::new(
            Vars::new(theme.definitions(), own(), inline()),
            root_px,
            own(),
            inline(),
        ),
    );

    // Width intervals between every media threshold in the sheets.
    let points = width_breakpoints(&sheet_refs);
    if points.len() > 80 {
        bail!(
            "{} distinct media-query width thresholds; refusing to translate",
            points.len()
        );
    }
    let mut bounds: Vec<u32> = vec![0];
    bounds.extend(points.iter().copied());
    let reps: Vec<u32> = bounds
        .iter()
        .enumerate()
        .map(|(i, &b)| match (i, bounds.get(1)) {
            (0, Some(&next)) => next.saturating_sub(1).max(1),
            (0, None) => snap.width,
            _ => b,
        })
        .collect();
    lap("tokens pipeline + corpus");
    let cascades: Vec<Cascade> = reps
        .iter()
        .map(|&w| {
            let mut env = environment(snap);
            env.width = f64::from(w);
            Cascade::build(&inputs, &env)
        })
        .collect();
    let states_in_play: BTreeSet<State> = cascades.iter().flat_map(uses_states).collect();
    // Widths whose environments activate the same rules (normally and under reduced motion)
    // resolve every element the same way.
    let reduced_main: Vec<Cascade> = if states_in_play.contains(&State::ReducedMotion) {
        reps.iter()
            .map(|&w| {
                let mut env = environment(snap);
                env.width = f64::from(w);
                env.reduced_motion = true;
                Cascade::build(&inputs, &env)
            })
            .collect()
    } else {
        Vec::new()
    };
    let rep_of: Vec<usize> = {
        let fps: Vec<(Vec<u8>, Vec<u8>)> = (0..cascades.len())
            .map(|i| {
                (
                    cascades[i].fingerprint(),
                    reduced_main
                        .get(i)
                        .map(Cascade::fingerprint)
                        .unwrap_or_default(),
                )
            })
            .collect();
        (0..fps.len())
            .map(|i| (0..=i).find(|&j| fps[j] == fps[i]).unwrap_or(i))
            .collect()
    };

    let named_pseudo: BTreeSet<String> = (cascades.iter().flat_map(|c| &c.rules))
        .filter_map(|r| r.complex.pseudo_element().map(str::to_owned))
        .collect();
    lap("cascades built");
    // Per-element layers.
    let mut parts: Vec<Parts> = Vec::new();
    let mut state_sensitive: BTreeSet<usize> = BTreeSet::new();
    let mut untranslated = Untranslated::default();
    let mut recipes = RecipeStats::default();
    let mut arbitrary_by_property: BTreeMap<String, usize> = BTreeMap::new();
    let interval = |width: u32| bounds.iter().rposition(|&b| b <= width).unwrap_or(0);
    let captured_ix = interval(snap.width);
    // The controls of the page: what the original changes when one is operated, and the page's
    // DOM in every combination an element has to be resolved in.
    let switch_plan = {
        let mut controls = opts.controls.clone();
        let numbers = controls.switches.iter().map(|s| s.control + 1);
        let next = numbers.max().unwrap_or(0);
        controls.switches.extend(native_details(snap, next));
        controls.name(snap, &opts.reserved_names);
        SwitchPlan::new(snap, &cascades[0], controls)
    };
    let nodes: Vec<usize> = snap
        .elements()
        .filter(|&n| !SKIPPED_TAGS.contains(&snap.element(n).map_or("", |e| e.tag.as_str())))
        .filter(|&n| switch_plan.has(n))
        .collect();
    let shown_on = switch_plan.shown();
    let pages = switch_plan.pages(snap, &shown_on, Some);
    let alone = switch_plan.alone(snap, &shown_on);
    let mut switch_stats = SwitchStats {
        members: switch_plan.switches.len(),
        captured_on: shown_on.iter().filter(|on| **on).count(),
        left_out_elsewhere: (switch_plan.left_out.iter())
            .map(|(label, why)| format!("{label}: {why}"))
            .collect(),
        ..Default::default()
    };
    for edit in switch_plan.edits.iter().flatten() {
        let kind = match edit.slot {
            Slot::Class(_) => "classes",
            Slot::Attr(_) => "attributes",
            Slot::Style(_) => "inline styles",
        };
        *switch_stats.edits.entry(kind.into()).or_default() += 1;
    }
    let closing = Closing::new(
        snap,
        (&cascades, &rep_of),
        captured_ix,
        &switch_plan,
        &pages,
    );
    switch_stats.closed_by_assumption = closing.assumed;
    switch_stats.closed_in_place = closing.in_place;
    let closed_map = closing.closed;
    // What the elements look like depends on the size of their containers.
    let queried: HashMap<usize, Queried> = {
        let page = contained::Page {
            snap,
            cascades: &cascades,
            rep_of: &rep_of,
        };
        let mut containers = Containers::default();
        let mut of = |node: usize| {
            let on = switch_plan.looks(node);
            let on = on.iter().map(|(_, on)| pages.at(&switch_plan, node, on));
            containers.queried(page, node, &on.collect::<Vec<_>>(), captured_ix, None)
        };
        match cascades.iter().any(|c| c.has_queries) {
            true => (nodes.iter()).filter_map(|&n| Some((n, of(n)?))).collect(),
            false => HashMap::new(),
        }
    };
    let mut settle_map: HashMap<usize, (Vec<usize>, Vec<Settle>)> = HashMap::new();
    let mut shown_map: HashMap<usize, (usize, Vec<Settle>)> = HashMap::new();
    let mut reveal_map: HashMap<usize, RevealRanges> = HashMap::new();
    lap("controls");

    // Other captured viewports: each paired element's own layer at that viewport's width.
    let mut overlays: Vec<Overlay> = Vec::new();
    let mut overlay_reports: Vec<OverlayReport> = Vec::new();
    let mut overlay_ix: Vec<usize> = Vec::new();
    let mut overlay_range: Vec<(usize, usize)> = Vec::new();
    let mut overlay_report_of: Vec<usize> = Vec::new();
    let siblings =
        if opts.viewport_overlays && std::env::var_os("MOCHI_TOKENS_NO_OVERLAYS").is_none() {
            sibling_snapshots(corpus, snap)
        } else {
            Vec::new()
        };
    for other in siblings {
        let label = format!("{}x{}", other.width, other.height);
        let ix = bounds.iter().rposition(|&b| b <= other.width).unwrap_or(0);
        // The run of intervals around `ix` that activate the same rules (widths between two
        // thresholds that change nothing resolve alike).
        let mut lo_i = ix;
        while lo_i > 0 && rep_of[lo_i - 1] == rep_of[ix] {
            lo_i -= 1;
        }
        let mut hi_i = ix;
        while hi_i + 1 < rep_of.len() && rep_of[hi_i + 1] == rep_of[ix] {
            hi_i += 1;
        }
        let (from, to) = (bounds[lo_i], bounds.get(hi_i + 1).copied().unwrap_or(0));
        let mut report = OverlayReport {
            viewport: label.clone(),
            from,
            to,
            ..Default::default()
        };
        let end = |x: u32| if x == 0 { u32::MAX } else { x };
        let clash = (lo_i..=hi_i).contains(&captured_ix)
            || overlays.iter().any(|o| o.lo < end(to) && from < end(o.hi));
        if clash {
            let gone = align::align(snap, other, true).gone.len();
            let shown = match gone {
                0 => String::new(),
                n => format!(", and {n} element(s) that the page does not have there are shown"),
            };
            report.skipped = Some(format!(
                "this width activates the same rules as the primary capture (or another overlay): the primary's styles are kept{shown}"
            ));
            overlay_reports.push(report);
            continue;
        }
        let inputs_other = source.inputs(other);
        let other_points = width_breakpoints(
            &inputs_other
                .iter()
                .map(|i| i.sheet)
                .collect::<Vec<&Sheet>>(),
        );
        if !other_points.is_subset(&points) {
            report.skipped = Some(
                "this capture's stylesheets have width thresholds the primary's lack, so its interval cannot be taken from the primary's"
                    .into(),
            );
            overlay_reports.push(report);
            continue;
        }
        let align::Aligned { pairs, gone } = align::align(snap, other, true);
        let other_elements = other.elements().count();
        report.aligned_elements = pairs.len();
        report.primary_only = nodes.iter().filter(|n| !pairs.contains_key(n)).count();
        report.other_only = other_elements.saturating_sub(pairs.len());
        let mut items: Vec<(usize, usize)> = pairs.into_iter().collect();
        items.sort_unstable();
        // The same controls in this capture, whatever state it shows them in.
        let place: HashMap<usize, usize> = items.iter().copied().collect();
        let shown_other = switch_plan.shown_in(other, |n| place.get(&n).copied());
        let pages_other = switch_plan.pages(other, &shown_other, |n| place.get(&n).copied());
        let states_wanted: Vec<State> = states_in_play.iter().copied().collect();
        let partly = switch_plan.partly(snap, |n| place.get(&n).copied());
        let of_primary = || -> [Vec<Cascade>; 2] {
            let mut env = environment(snap);
            env.width = f64::from(reps[ix]);
            [false, true].map(|reduced| {
                env.reduced_motion = reduced;
                let wanted = !reduced || states_in_play.contains(&State::ReducedMotion);
                wanted
                    .then(|| Cascade::build(&inputs, &env))
                    .into_iter()
                    .collect()
            })
        };
        let captured_other = [Cascade::build(&inputs_other, &{
            let mut env = environment(other);
            env.width = f64::from(other.width);
            env
        })];
        let queried_other: HashMap<usize, Queried> = {
            let page = contained::Page {
                snap: other,
                cascades: &captured_other,
                rep_of: &[0],
            };
            let mut containers = Containers::default();
            let mut of = |w: usize, o: usize| {
                let here = queried.get(&w)?;
                let on = switch_plan.looks(w);
                let on = on.iter().map(|(_, on)| pages_other.at(&switch_plan, w, on));
                let there = containers.queried(page, o, &on.collect::<Vec<_>>(), 0, Some(here))?;
                there.in_sizes_of(here)
            };
            let all = items.iter().filter_map(|&(w, o)| Some((w, of(w, o)?)));
            all.collect()
        };
        let layers = par::map_with(
            &items,
            || {
                let mut env = environment(other);
                env.width = f64::from(other.width);
                let normal = Cascade::build(&inputs_other, &env);
                env.reduced_motion = true;
                let reduced = states_wanted
                    .contains(&State::ReducedMotion)
                    .then(|| Cascade::build(&inputs_other, &env));
                (normal, reduced, None)
            },
            |(cascade, reduced, primary), &(w, o)| {
                let recover = other.computed(o);
                // The paired element resolved on its own DOM and cascade: at rest, in every forced
                // state and under reduced motion (never guessed from the primary's layers).
                let mut resolve = |overrides: &Overrides, size: usize| -> AtWidth {
                    let edited = EditedDom {
                        inner: other,
                        overrides,
                    };
                    let dom = InContainer {
                        inner: &edited,
                        node: o,
                        queried: queried_other.get(&w),
                        width: 0,
                        size,
                    };
                    let layer = layer_of(cascade, &dom, o, recover);
                    let mut states: BTreeMap<State, Layer> = BTreeMap::new();
                    for &state in &states_wanted {
                        let l = if state == State::ReducedMotion {
                            match reduced {
                                Some(r) => layer_of(r, &dom, o, recover),
                                None => layer.clone(),
                            }
                        } else {
                            let forced = ForcedDom {
                                inner: &dom,
                                forced: Some((o, state)),
                                classes: None,
                                styles: None,
                            };
                            if cascade.state_matters(&forced, o) {
                                layer_of(cascade, &forced, o, recover)
                            } else {
                                layer.clone()
                            }
                        };
                        states.insert(state, l);
                    }
                    (layer, states)
                };
                let on = switch_plan.looks(w);
                let sizes = queried.get(&w).map_or(1, Queried::sizes);
                let mut looks: Vec<AtWidth> = (0..sizes)
                    .flat_map(|size| on.iter().map(move |(_, on)| (on, size)))
                    .map(|(on, size)| resolve(pages_other.at(&switch_plan, w, on), size))
                    .collect();
                // What a control adds to the page is not in this capture, nor what it does to
                // the rest: the primary shows what looks different then.
                for at in 0..looks.len() {
                    let (size, gated) = (at / on.len(), at % on.len());
                    if gated == 0 {
                        continue;
                    }
                    let resting = size * on.len();
                    let decls = |(layer, states): &AtWidth| -> Vec<BTreeMap<String, String>> {
                        let all = std::iter::once(layer).chain(states.values());
                        all.map(|l| l.decls.clone()).collect()
                    };
                    if !partly[switch_plan.gates(w)[gated - 1].switch]
                        || decls(&looks[at]) != decls(&looks[resting])
                    {
                        continue;
                    }
                    let [cascades, reduced] = primary.get_or_insert_with(of_primary);
                    let resolver = Resolver {
                        snap,
                        cascades,
                        reduced,
                        rep_of: &[0],
                        states: &states_in_play,
                        classes: None,
                    };
                    // One width of the page has all of these.
                    let container = queried.get(&w).map(|q| q.at_width(ix));
                    let layers = |on: &[usize]| {
                        let overrides = pages.at(&switch_plan, w, on);
                        resolver.layers(overrides, w, container.as_ref().map(|q| (q, size)))
                    };
                    let (from, to) = (layers(&on[0].1), layers(&on[gated].1));
                    let (rest, states) = &looks[resting];
                    let states = states.iter().map(|(state, layer)| {
                        let changed = layer.changed_as(&from.1[state][0], &to.1[state][0]);
                        (*state, changed)
                    });
                    looks[at] = (rest.changed_as(&from.0[0], &to.0[0]), states.collect());
                }
                let size = queried_other.get(&w).map_or(0, Queried::captured);
                let captured = switch_plan.captured_look(w, &shown_other);
                let captured = captured.map(|look| size * on.len() + look.index());
                let shows = switch_plan.shown_by.contains_key(&w);
                let animated = other.animated.contains(&o);
                let mut at_capture = match captured {
                    Some(i) => looks[i].0.clone(),
                    None => layer_of(cascade, other, o, recover),
                };
                if let Some(c) = recover.filter(|_| !at_capture.undecided.is_empty()) {
                    let plan = undecided_plan(&at_capture, c, &metrics(other, other.width, c));
                    at_capture.apply_undecided(&plan);
                    for (layer, states) in &mut looks {
                        for l in std::iter::once(layer).chain(states.values_mut()) {
                            l.apply_undecided(&plan);
                        }
                    }
                }
                let rests = looks.iter().map(|(l, _)| l);
                let settles = settled_looks(rests, &at_capture, captured, shows);
                let mut settle = Vec::new();
                let mut reveal = Vec::new();
                // (stale measured properties, written in the measured end state)
                let mut scrolled = (0, 0);
                if let Some(c) = recover {
                    if !settles.is_empty() {
                        settle = settle_plan(&at_capture, c, animated, other.is_displayed(o));
                    }
                    if let (Some(entries), false) = (other.scrolled.get(&o), shows) {
                        let (measured, stale) = scrolled_plan(&at_capture, entries, c);
                        scrolled = (stale, usize::from(!measured.is_empty()));
                        settle.retain(|x| !measured.iter().any(|m| m.prop == x.prop));
                        reveal = measured;
                    }
                    let opacity = |i: usize| looks[i].0.decls.get("opacity");
                    if !animated && !shows && (1..looks.len()).all(|i| opacity(i) == opacity(0)) {
                        let attributes = other
                            .element(o)
                            .map_or(&[][..], |e| e.attributes.as_slice());
                        let toggles = cascade.opacity_toggles(other, o);
                        let states = looks[0].1.iter().map(|(s, l)| (*s, l)).collect();
                        for r in reveal_plan(attributes, &looks[0].0, &states, c, &toggles) {
                            if !settle.iter().chain(&reveal).any(|x| x.prop == r.prop) {
                                reveal.push(r);
                            }
                        }
                    }
                }
                for (i, (layer, states)) in looks.iter_mut().enumerate() {
                    for l in std::iter::once(layer).chain(states.values_mut()) {
                        if settles.contains(&i) {
                            l.apply_settle(&settle);
                        }
                        l.apply_settle(&reveal);
                    }
                }
                (w, looks, scrolled)
            },
        );
        for (.., (stale, written)) in &layers {
            untranslated.scrolled_stale_properties += stale;
            untranslated.scrolled_end_state_elements += written;
        }
        untranslated.scrolled_unmatched_entries += other.scrolled_unmatched;
        overlay_ix.push(ix);
        overlay_range.push((lo_i, hi_i));
        overlay_report_of.push(overlay_reports.len());
        overlays.push(Overlay {
            label,
            width: other.width,
            lo: from,
            hi: to,
            gone,
            layers: layers
                .iter()
                .map(|(w, looks, _)| (*w, looks[0].0.clone()))
                .collect(),
            states: layers
                .iter()
                .map(|(w, looks, _)| (*w, looks[0].1.clone()))
                .collect(),
            others: layers
                .into_iter()
                .filter(|(_, looks, _)| looks.len() > 1)
                .map(|(w, mut looks, _)| {
                    looks.remove(0);
                    (w, looks)
                })
                .collect(),
        });
        overlay_reports.push(report);
    }
    lap("viewport overlays");
    let said_again = {
        let build = |w: u32| {
            let mut env = environment(snap);
            env.width = f64::from(w);
            Cascade::build(&base_input, &env)
        };
        let base_cascades: Vec<Cascade> = reps.iter().map(|&w| build(w)).collect();
        let (at_rules, _) = at_rules(&sheet_refs);
        let resolver = Resolver {
            snap,
            cascades: &cascades,
            reduced: &reduced_main,
            rep_of: &rep_of,
            states: &states_in_play,
            classes: None,
        };
        let looks = |node: usize| -> inherited::InLooks {
            let looks = switch_plan.looks(node);
            let all = looks.iter().map(|(look, on)| {
                let overrides = pages.at(&switch_plan, node, on);
                let (mut rest, mut states) = resolver.layers(overrides, node, None);
                // Other sizes of the page say it with their own DOM.
                for o in &overlays {
                    rest.extend(o.layer(node, look.index(), None).cloned());
                    for (state, layers) in &mut states {
                        layers.extend(o.layer(node, look.index(), Some(*state)).cloned());
                    }
                }
                (rest, states)
            });
            all.collect()
        };
        let page = inherited::Page {
            parent: &|node| snap.element(node).and_then(|e| e.parent),
            captured: &|node| {
                let looks = switch_plan.looks(node);
                let all = looks.iter().map(|(_, on)| {
                    let dom = EditedDom {
                        inner: snap,
                        overrides: pages.at(&switch_plan, node, on),
                    };
                    layer_of(&cascades[captured_ix], &dom, node, None)
                });
                all.collect()
            },
            looks: &looks,
            floor: &|node| {
                let dom = ForcedDom {
                    inner: snap,
                    forced: None,
                    classes: Some(&bare),
                    styles: None,
                };
                per_width(&rep_of, &base_cascades, |_, c| {
                    layer_of(c, &dom, node, None)
                })
            },
            inline: &|node| {
                let style = snap.attr(node, "style").unwrap_or_default();
                let all = style.split(';').filter_map(|d| d.split_once(':'));
                all.map(|(p, _)| p.trim().to_owned()).collect()
            },
            switches: &switch_plan,
            at_rules: &at_rules,
        };
        inherited(&page, &nodes)
    };
    lap("custom properties said again");
    let outs: Vec<NodeOut> = par::map_with(
        &nodes,
        || {
            let build = |inputs: &[SheetInput<'_>], reduced: bool| -> Vec<Cascade> {
                reps.iter()
                    .map(|&w| {
                        let mut env = environment(snap);
                        env.width = f64::from(w);
                        env.reduced_motion = reduced;
                        Cascade::build(inputs, &env)
                    })
                    .collect()
            };
            let both = |inputs: &[SheetInput<'_>]| {
                let reduced = match states_in_play.contains(&State::ReducedMotion) {
                    true => build(inputs, true),
                    false => Vec::new(),
                };
                (build(inputs, false), reduced)
            };
            (both(&inputs), both(&base_input))
        },
        |((cascades, reduced), (base_cascades, base_reduced)), &node| {
            let mut untranslated = Untranslated::default();
            let element = snap.element(node).expect("element");
            if element.tag == "canvas" {
                untranslated.canvas_elements += 1;
            }
            let recover = snap.computed(node);
            // What a control showed may have been seen at another width.
            let seen_at = snap.seen_at(node);
            let captured_ix = interval(seen_at);
            let resolver = Resolver {
                snap,
                cascades,
                reduced,
                rep_of: &rep_of,
                states: &states_in_play,
                classes: None,
            };
            // The element at rest, then as it looks behind each of its gates.
            // The same follows for every wider size of its container.
            let gates = switch_plan.gates(node);
            let queried = queried.get(&node);
            let sizes = queried.map_or(1, Queried::sizes);
            let on = switch_plan.looks(node);
            let mut looks: Vec<(usize, &Overrides, Layers)> = (0..sizes)
                .flat_map(|size| on.iter().map(move |(_, on)| (on, size)))
                .enumerate()
                .map(|(at, (on, size))| {
                    let overrides = pages.at(&switch_plan, node, on);
                    let layers = resolver.layers(overrides, node, queried.map(|q| (q, size)));
                    (at, overrides, layers)
                })
                .collect();
            let captured = switch_plan
                .captured_look(node, &shown_on)
                .map(|look| queried.map_or(0, Queried::captured) * on.len() + look.index());
            let shows = switch_plan.shown_by.get(&node).copied();
            let animated = snap.animated.contains(&node);
            // End states reached by the original's script (reveals): see `settle_plan`.
            // Elements the capture lists with an animation (`animation_states`) carry the end values
            // of that animation as their computed style, which is the state to keep.
            let mut at_capture = match captured {
                Some(i) => looks[i].2.0[captured_ix].clone(),
                None => layer_of(&cascades[captured_ix], snap, node, recover),
            };
            if let Some(c) = recover.filter(|_| !at_capture.undecided.is_empty()) {
                let plan = undecided_plan(&at_capture, c, &metrics(snap, seen_at, c));
                at_capture.apply_undecided(&plan);
                for (.., (rest, states)) in &mut looks {
                    for l in rest.iter_mut().chain(states.values_mut().flatten()) {
                        l.apply_undecided(&plan);
                    }
                }
            }
            let rests = looks.iter().map(|(.., (rest, _))| &rest[captured_ix]);
            let settles = settled_looks(rests, &at_capture, captured, shows.is_some());
            let settle: Vec<Settle> = match recover {
                Some(c) if !settles.is_empty() => {
                    settle_plan(&at_capture, c, animated, snap.is_displayed(node))
                }
                _ => Vec::new(),
            };
            at_capture.apply_settle(&settle);
            // Reveals are decided per group of widths that activate the same rules (the reveal
            // rule can be inactive at some widths), and not for elements the capture lists with an
            // animation: it owns their opacity and may not have finished. Nor where a control
            // changes the opacity: hidden is then one of its states.
            let mut reveals: Vec<(usize, Vec<Settle>)> = Vec::new();
            if let Some(c) = recover
                && !animated
                && shows.is_none()
            {
                let attributes = element.attributes.as_slice();
                let (rest, states) = &looks[0].2;
                for r in 0..rest.len() {
                    let opacity = |i: usize| looks[i].2.0[r].decls.get("opacity");
                    if rep_of[r] != r || (1..looks.len()).any(|i| opacity(i) != opacity(0)) {
                        continue;
                    }
                    let at_states: BTreeMap<State, &Layer> =
                        states.iter().map(|(s, v)| (*s, &v[r])).collect();
                    let toggles = cascades[r].opacity_toggles(snap, node);
                    let plan = reveal_plan(attributes, &rest[r], &at_states, c, &toggles);
                    if !plan.is_empty() {
                        reveals.push((r, plan));
                    }
                }
                if reveals.iter().any(|(r, _)| *r == rep_of[captured_ix]) {
                    untranslated.reveal_pre_state_elements += 1;
                }
            }
            if !settle.is_empty() {
                for &i in &settles {
                    let (rest, states) = &mut looks[i].2;
                    for l in rest.iter_mut().chain(states.values_mut().flatten()) {
                        l.apply_settle(&settle);
                    }
                }
                for sp in &settle {
                    *untranslated
                        .settled_from_computed
                        .entry(sp.prop.clone())
                        .or_default() += 1;
                }
            }
            // The end state measured after scrolling the whole page (collector output) at the
            // captured width, which wins over the reveal guess of that width's group for the same
            // property. Like the reveal, it is applied only to the widths that activate the same
            // rules: elsewhere the page's own rules decide (they may not show the element at all).
            // It replaces the captured width's declaration after the settle list (a capture
            // taken mid-fade), so state layers that declare their own value keep it.
            if let (Some(c), Some(entries), None) = (recover, snap.scrolled.get(&node), shows) {
                let (plan, stale) = scrolled_plan(&at_capture, entries, c);
                untranslated.scrolled_stale_properties += stale;
                if !plan.is_empty() {
                    untranslated.scrolled_end_state_elements += 1;
                    let group = rep_of[captured_ix];
                    match reveals.iter_mut().find(|(r, _)| *r == group) {
                        Some((_, reveal)) => {
                            reveal.retain(|x| !plan.iter().any(|p| p.prop == x.prop));
                            reveal.extend(plan);
                        }
                        None => reveals.push((group, plan)),
                    }
                }
            }
            let reveal_ranges: RevealRanges = (0..bounds.len())
                .filter_map(|i| {
                    reveals
                        .iter()
                        .find(|(r, _)| *r == rep_of[i])
                        .map(|(_, plan)| {
                            (
                                bounds[i],
                                bounds.get(i + 1).copied().unwrap_or(0),
                                plan.clone(),
                            )
                        })
                })
                .collect();
            for (r, plan) in &reveals {
                for (.., (rest, states)) in &mut looks {
                    for i in 0..rest.len() {
                        if rep_of[i] != *r {
                            continue;
                        }
                        rest[i].apply_settle(plan);
                        for layers in states.values_mut() {
                            layers[i].apply_settle(plan);
                        }
                    }
                }
                if *r == rep_of[captured_ix] {
                    at_capture.apply_settle(plan);
                    // A property the settle list already counted is counted once.
                    for sp in plan
                        .iter()
                        .filter(|sp| !settle.iter().any(|s| s.prop == sp.prop))
                    {
                        *untranslated
                            .settled_from_computed
                            .entry(sp.prop.clone())
                            .or_default() += 1;
                    }
                }
            }
            // Another captured viewport's own styles for this element (see `Overlay`).
            for (oi, o) in overlays.iter().enumerate() {
                if o.gone.contains(&node) {
                    let (from, to) = overlay_range[oi];
                    for (_, _, (rest, states)) in &mut looks {
                        for layers in std::iter::once(rest).chain(states.values_mut()) {
                            layers[from..=to].iter_mut().for_each(Layer::hide);
                        }
                    }
                    continue;
                }
                let Some(target) = o.layers.get(&node) else {
                    continue;
                };
                let base = &looks[0].2.0[overlay_ix[oi]];
                let differ = |a: &Layer, b: &Layer, any: bool| -> Vec<String> {
                    a.decls
                        .iter()
                        .filter(|(p, v)| match b.decls.get(*p) {
                            Some(w) => any && w != *v,
                            None => true,
                        })
                        .map(|(p, _)| p.clone())
                        .collect()
                };
                for p in differ(base, target, true)
                    .into_iter()
                    .chain(differ(target, base, false))
                {
                    *untranslated.viewport_overridden.entry((oi, p)).or_default() += 1;
                }
                let (from, to) = overlay_range[oi];
                for (look, _, (rest, states)) in &mut looks {
                    for (state, layers) in states.iter_mut() {
                        let own = o.layer(node, *look, Some(*state)).unwrap_or(target);
                        layers[from..=to].fill(own.clone());
                    }
                    let own = o.layer(node, *look, None).unwrap_or(target);
                    rest[from..=to].fill(own.clone());
                }
            }
            // A part that is there to be shown and that every rule still hides while its control
            // is on.
            let mut shown = (0, Vec::new());
            if let Some(at) = shows {
                let (on, off) = match gates[at].inverted {
                    true => (0, at + 1),
                    false => (at + 1, 0),
                };
                let plan = show_plan(&looks[on].2.0, &looks[off].2.0);
                if !plan.is_empty() {
                    for size in 0..sizes {
                        let (rest, states) = &mut looks[size * (gates.len() + 1) + on].2;
                        for l in rest.iter_mut().chain(states.values_mut().flatten()) {
                            l.apply_settle(&plan);
                        }
                    }
                    shown = (on, plan);
                }
            }
            // A panel its closed look leaves in sight.
            if let Some((switch, decls)) = closed_map.get(&node) {
                for at in 0..looks.len() {
                    if on[at % on.len()].1.contains(switch) {
                        continue;
                    }
                    let (rest, states) = &mut looks[at].2;
                    for layers in std::iter::once(rest).chain(states.values_mut()) {
                        for (l, decls) in layers.iter_mut().zip(decls) {
                            l.declare(decls);
                        }
                    }
                }
            }
            if let Some(props) = said_again.get(&node) {
                for (.., (rest, states)) in &mut looks {
                    for l in rest.iter_mut().chain(states.values_mut().flatten()) {
                        l.leave_out(props);
                    }
                }
            }
            // What a control does to an element that is not part of it, or a member to the others
            // (`.list:has(.item.is-open) .item`): the look cannot follow it.
            let resting = snap.added_by(node).is_none();
            let changed_by_another_member = resting && shown_on.contains(&true) && {
                let c = &cascades[captured_ix];
                let own = EditedDom {
                    inner: snap,
                    overrides: &alone[&switch_plan.captured(node, &shown_on)],
                };
                layer_of(c, snap, node, recover).decls != layer_of(c, &own, node, recover).decls
            };
            let sensitive = looks.iter().any(|(.., (rest, states))| {
                states
                    .values()
                    .any(|layers| layers.iter().zip(rest).any(|(s, r)| s.decls != r.decls))
            });
            let t_place = std::time::Instant::now();
            // What it has without any class.
            let floor = {
                let resolver = Resolver {
                    snap,
                    cascades: base_cascades,
                    reduced: base_reduced,
                    rep_of: &rep_of,
                    states: &states_in_play,
                    classes: Some(&bare),
                };
                let (rest, states) = resolver.layers(looks[0].1, node, None);
                Floor { rest, states }
            };
            // From here on in normal form, which is what classes are chosen from.
            let tag = element.tag.as_str();
            let floor = match element.parent.and_then(|p| snap.element(p)) {
                None => with_theme(floor, &definitions, &looks[0].2.0),
                Some(_) => floor,
            };
            let floor = floor_of(&floor, &speller, tag);
            let normal = |layers: &[Layer]| speller.normal.layers(layers, tag);
            type Normal = (Vec<Layer>, BTreeMap<State, Vec<Layer>>);
            let normal_looks: Vec<Normal> = (looks.iter())
                .map(|(.., (rest, states))| {
                    let states = states.iter().map(|(s, l)| (*s, normal(l)));
                    (normal(rest), states.collect())
                })
                .collect();
            let (rest, states) = &normal_looks[0];
            let mut placed: ElementLayers = place(&bounds, &floor, rest, states);
            let (others, mut used_gates) = other_looks(&normal_looks, gates, queried);
            for l in &others {
                place_look(&bounds, &mut placed, &l.when, &floor, &l.rest, &l.states);
            }
            tick(&T_PLACE, t_place);
            for p in looks
                .iter()
                .flat_map(|(.., (rest, states))| rest.iter().chain(states.values().flatten()))
                .flat_map(|l| &l.uncertain)
                .collect::<BTreeSet<_>>()
            {
                *untranslated
                    .undecidable_properties
                    .entry(p.clone())
                    .or_default() += 1;
            }
            if placed.important > 0 {
                untranslated.important_flattened_elements += 1;
            }
            for p in (looks[0].2.0.iter())
                .flat_map(|l| l.recovered.iter())
                .collect::<BTreeSet<_>>()
            {
                *untranslated
                    .recovered_from_computed
                    .entry(p.clone())
                    .or_default() += 1;
            }
            for p in (looks[0].2.1.values().flatten())
                .flat_map(|l| l.recovered.iter())
                .collect::<BTreeSet<_>>()
            {
                *untranslated
                    .recovered_in_states
                    .entry(p.clone())
                    .or_default() += 1;
            }
            for p in rest
                .iter()
                .flat_map(|l| l.empty.iter())
                .collect::<BTreeSet<_>>()
            {
                *untranslated
                    .empty_value_declarations
                    .entry(p.clone())
                    .or_default() += 1;
            }
            let classes_attr = element
                .attributes
                .iter()
                .find(|(k, _)| k == "class")
                .map_or("", |(_, v)| v.as_str());
            let tokens: Vec<&str> = classes_attr.split_ascii_whitespace().collect();
            let semantic = semantic_class(&tokens);

            let rendered = if placed.overlapping.is_empty() {
                let looks = Looks {
                    tag,
                    bounds: &bounds,
                    rest,
                    states,
                    others: &others,
                };
                classes_of(&placed.placed, &looks, &speller)
            } else {
                None
            };
            let mut style = String::new();
            let kept = (snap.attr(node, "style")).zip(rendered.as_ref());
            let rendered = match kept {
                Some((inline, utilities)) => {
                    let all = normal_looks
                        .iter()
                        .flat_map(|(rest, states)| rest.iter().chain(states.values().flatten()));
                    let all: Vec<&Layer> = all.collect();
                    let (rest, own) = attribute::keep(inline, utilities, &all, &speller);
                    style = own;
                    Some(rest)
                }
                None => rendered,
            };
            let mut overlap_example: Option<String> = None;
            let pairs = placed.overlapping.iter();
            let overlaps: BTreeSet<String> = pairs.map(|(a, b)| format!("{a} {b}")).collect();
            let (mut utilities, fallback) = match rendered {
                Some(u) => (u, None),
                None => {
                    let why = placed.overlapping.first().map_or(
                        "a value that cannot be written inside a class token".to_string(),
                        |(a, b)| format!("{a} and {b} in one variant"),
                    );
                    overlap_example = Some(format!("node {node} ({}): {why}", element.tag));
                    {
                        let css = recipe_css(HOOK, &bounds, &floor, rest, states, &others);
                        (Vec::new(), Some(css))
                    }
                }
            };
            for pl in &placed.placed {
                if pl.prop.starts_with("animation") || pl.prop.starts_with("transition") {
                    *untranslated
                        .animation_properties
                        .entry(pl.prop.clone())
                        .or_default() += 1;
                }
                if pl.prop.starts_with("mask")
                    || pl.prop.starts_with("-webkit-mask")
                    || pl.prop.contains("timeline")
                {
                    *untranslated
                        .mask_and_timeline_properties
                        .entry(pl.prop.clone())
                        .or_default() += 1;
                }
            }
            let t_pseudo = std::time::Instant::now();
            let mut pseudo = Vec::new();
            let mut plain = String::new();
            let mut keys: BTreeSet<&str> = element.pseudo.keys().map(String::as_str).collect();
            // The capture lacks those that are only there while a control is on, or at another
            // width.
            keys.extend(["before", "after"].into_iter().filter(|pseudo| {
                let widths = rep_of.iter().enumerate().filter(|(i, rep)| i == *rep);
                let mut cascades = widths.map(|(i, _)| &cascades[i]);
                !gates.is_empty() || cascades.any(|c| c.makes(snap, node, pseudo))
            }));
            // The capture has no styles of these, and they show without any content of their own.
            let made = MADE_BY_THE_BROWSER.into_iter();
            keys.extend(made.filter(|p| named_pseudo.contains(*p) && has_pseudo(snap, node, p)));
            for key in keys {
                let pseudo_style = element.pseudo.get(key).map(|s| &snap.styles[*s]);
                let layers = looks.iter().map(|(at, overrides, _)| {
                    let edited = EditedDom {
                        inner: snap,
                        overrides,
                    };
                    let layers = per_width(&rep_of, cascades, |width, c| {
                        let dom = InContainer {
                            inner: &edited,
                            node,
                            queried,
                            width,
                            size: at / (gates.len() + 1),
                        };
                        layer_for(c, &dom, node, Some(key), pseudo_style)
                    });
                    (layers, BTreeMap::new())
                });
                let looks: Vec<Layers> = layers.collect();
                let floor = Floor {
                    rest: per_width(&rep_of, base_cascades, |_, c| {
                        layer_for(c, snap, node, Some(key), None)
                    }),
                    states: BTreeMap::new(),
                };
                let generated = |l: &Layer| {
                    l.decls
                        .get("content")
                        .is_some_and(|v| !matches!(v.trim(), "none" | "normal"))
                };
                if pseudo_style.is_none()
                    && matches!(key, "before" | "after")
                    && !looks.iter().flat_map(|(rest, _)| rest).any(generated)
                {
                    continue;
                }
                let tag = format!("::{key}");
                let normal = |layers: &[Layer]| speller.normal.layers(layers, &tag);
                let floor = floor_of(&floor, &speller, &tag);
                let looks: Vec<Layers> = (looks.iter())
                    .map(|(rest, _)| (normal(rest), BTreeMap::new()))
                    .collect();
                let (others, used) = other_looks(&looks, gates, queried);
                let (rest, none) = &looks[0];
                let mut placed = place(&bounds, &floor, rest, none);
                for l in &others {
                    place_look(&bounds, &mut placed, &l.when, &floor, &l.rest, none);
                }
                let looks = Looks {
                    tag: &tag,
                    bounds: &bounds,
                    rest,
                    states: none,
                    others: &others,
                };
                // Tailwind's `marker:` is for the markers of the elements inside as well.
                let sayable = placed.overlapping.is_empty() && key != "marker";
                let classes = sayable.then(|| classes_of(&placed.placed, &looks, &speller));
                match classes.flatten() {
                    Some(classes) if classes.is_empty() => continue,
                    Some(classes) => utilities.extend(classes),
                    None => {
                        let css = pseudo_css(HOOK, key, &bounds, &floor, rest, &others);
                        if css.is_empty() {
                            continue;
                        }
                        plain.push_str(&css);
                    }
                }
                used_gates.extend(used);
                pseudo.push(key.to_string());
            }
            tick(&T_PSEUDO, t_pseudo);
            let at_capture = captured.map_or(&at_capture, |i| &looks[i].2.0[captured_ix]);
            NodeOut {
                reveal_ranges,
                visual: visual_of(at_capture, recover),
                part: Parts {
                    node,
                    utilities,
                    style,
                    fallback,
                    pseudo,
                    pseudo_css: plain,
                    semantic,
                },
                settle: (settles.iter().map(|&i| looks[i].0).collect(), settle),
                shown,
                used_gates,
                changed_by_another_member,
                sensitive,
                untranslated,
                overlap_example,
                overlaps,
            }
        },
    );
    let mut visuals: HashMap<usize, Visual> = HashMap::new();
    let mut used_gates: Vec<(usize, usize)> = Vec::new();
    for out in outs {
        let node = out.part.node;
        visuals.insert(node, out.visual);
        if !out.settle.1.is_empty() {
            settle_map.insert(node, out.settle);
        }
        if !out.shown.1.is_empty() {
            let props: Vec<&str> = out.shown.1.iter().map(|s| s.prop.as_str()).collect();
            let label = switch_plan
                .shown_by
                .get(&node)
                .map(|&at| &switch_plan.switches[switch_plan.gates(node)[at].switch].label);
            switch_stats.shown_by_assumption.push(format!(
                "{}: {} (node {node})",
                label.map_or("", String::as_str),
                props.join(", ")
            ));
            shown_map.insert(node, out.shown);
        }
        switch_stats.elements += usize::from(!switch_plan.gates(node).is_empty());
        switch_stats.elements_that_change += usize::from(!out.used_gates.is_empty());
        switch_stats.changed_by_another_member += usize::from(out.changed_by_another_member);
        used_gates.extend(out.used_gates.into_iter().map(|at| (node, at)));
        if !out.reveal_ranges.is_empty() {
            reveal_map.insert(out.part.node, out.reveal_ranges.clone());
        }
        if out.sensitive {
            state_sensitive.insert(out.part.node);
        }
        for pair in out.overlaps {
            *recipes.overlaps.entry(pair).or_default() += 1;
        }
        if let Some(example) = out.overlap_example
            && recipes.overlap_examples.len() < 8
        {
            recipes.overlap_examples.push(example);
        }
        untranslated.absorb(out.untranslated);
        parts.push(out.part);
    }
    {
        let changing: BTreeSet<usize> = used_gates
            .iter()
            .map(|&(node, at)| switch_plan.gates(node)[at].switch)
            .collect();
        // The browser opens a `<details>` by itself: it needs no rule of its own.
        switch_stats.without_a_second_look = switch_plan
            .switches
            .iter()
            .enumerate()
            .filter(|(i, s)| !changing.contains(i) && s.holders.iter().any(|h| h.attr != "open"))
            .map(|(_, s)| s.label.clone())
            .collect();
    }
    for ((oi, prop), n) in std::mem::take(&mut untranslated.viewport_overridden) {
        *overlay_reports[overlay_report_of[oi]]
            .overridden
            .entry(prop)
            .or_default() += n;
    }
    untranslated.viewport_overlays = std::mem::take(&mut overlay_reports);
    untranslated.scrolled_unmatched_entries += snap.scrolled_unmatched;
    untranslated.text_visibility = text_visibility(snap, &visuals);
    lap(&format!(
        "layers+placement (cpu s: rest {:.1}, states {:.1}, place {:.1}, pseudo {:.1})",
        T_REST.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6,
        T_STATES.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6,
        T_PLACE.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6,
        T_PSEUDO.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6
    ));
    // Names for what needs plain CSS.
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, p) in parts.iter().enumerate() {
        if let Some(key) = p.hook() {
            groups.entry(key).or_default().push(i);
        }
    }
    // Phase 1: which groups become recipes, and the names each could take.
    struct Pending {
        key: String,
        candidates: Vec<String>,
        base: String,
    }
    let tailwind_dir = opts.tailwind_dir.clone().or_else(tailwind::locate);
    let mut pending: Vec<Pending> = Vec::new();
    for (key, members) in &groups {
        let first = &parts[members[0]];
        let mut freq: BTreeMap<&str, usize> = BTreeMap::new();
        for &m in members {
            if let Some(s) = &parts[m].semantic {
                *freq.entry(s.as_str()).or_default() += 1;
            }
        }
        let best = freq
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(n, c)| ((*n).to_string(), *c));
        let base = match best {
            Some((name, count)) if count * 2 >= members.len() && valid_recipe_name(&name) => name,
            _ => {
                let tag: String = snap
                    .element(first.node)
                    .map_or("element", |e| e.tag.as_str())
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                recipes.nameless_recipes += 1;
                format!("styled-{}", if tag.is_empty() { "element" } else { &tag })
            }
        };
        // Separate clashing names by what the element is and where it sits before resorting to
        // a number: `<tag>-<name>`, `<parent>-<name>`, `<grandparent>-<parent>-<name>`.
        let semantic_of = |n: usize| {
            parts
                .iter()
                .find(|x| x.node == n)
                .and_then(|x| x.semantic.clone())
        };
        let element = snap.element(first.node);
        let tag = element.map_or("element", |e| e.tag.as_str());
        let parent = element.and_then(|e| e.parent);
        let parent_name = parent.and_then(semantic_of);
        let grand_name = parent
            .and_then(|p| snap.element(p))
            .and_then(|e| e.parent)
            .and_then(semantic_of);
        let mut candidates = vec![base.clone()];
        if tag != base {
            candidates.push(format!("{tag}-{base}"));
        }
        if let Some(p) = &parent_name {
            candidates.push(format!("{p}-{base}"));
            if let Some(g) = &grand_name {
                candidates.push(format!("{g}-{p}-{base}"));
            }
        }
        candidates.retain(|c| valid_recipe_name(c));
        pending.push(Pending {
            key: key.clone(),
            candidates,
            base,
        });
    }

    // Phase 2: names Tailwind itself generates CSS for (`collapse`, `list-item`, ...) would be
    // styled twice by the project; refuse them. Asked of the real Tailwind when present.
    // Numbered fallbacks (`card-2`) are names too: as many of them as others can have taken.
    let numbers: HashMap<&str, usize> = pending
        .iter()
        .map(|p| {
            let number = |name: &&String| {
                let rest = name.strip_prefix(p.base.as_str());
                let number = rest.and_then(|rest| rest.strip_prefix('-'));
                number.is_some_and(|n| n.parse::<u32>().is_ok())
            };
            let candidates = pending.iter().flat_map(|p| &p.candidates);
            let others = candidates.chain(&opts.reserved_names).filter(number);
            let same = pending.iter().filter(|other| other.base == p.base);
            (p.base.as_str(), others.count() + same.count() + 2)
        })
        .collect();
    let numbered = |stem: &str, up_to: usize| -> Vec<String> {
        let all = (2..=up_to).map(|n| format!("{stem}-{n}"));
        all.collect()
    };
    let candidates = pending.iter().flat_map(|p| p.candidates.iter().cloned());
    let universe: Vec<String> = numbers
        .iter()
        .flat_map(|(base, up_to)| numbered(base, *up_to))
        .chain(candidates)
        .filter(|n| valid_recipe_name(n))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut forbidden: BTreeSet<String> = universe
        .iter()
        .filter(|n| super::classes::expand(n, &theme).is_some())
        .cloned()
        .collect();
    if let Some(dir) = tailwind_dir.as_ref().filter(|_| tailwind::bun_available()) {
        match tailwind::generated_class_names(dir, &universe) {
            Ok(names) => forbidden.extend(names),
            Err(e) => bail!("could not ask Tailwind which recipe names it generates CSS for: {e}"),
        }
    }
    // A class that only names a control must not bring a look with it.
    forbidden.extend(switch_plan.called(&used_gates).into_values());
    let mut taken: BTreeSet<String> = opts.reserved_names.clone();
    let mut recipe_of: HashMap<String, String> = HashMap::new();
    for p in &pending {
        if let Some(known) = opts.known_recipes.get(&p.key) {
            recipe_of.insert(p.key.clone(), known.clone());
            continue;
        }
        let free = |name: &String| !taken.contains(name) && !forbidden.contains(name);
        let name = match p.candidates.iter().find(|c| free(c)) {
            Some(name) => name.clone(),
            None => {
                recipes.numbered_names += 1;
                // Where Tailwind makes something of one number (`col-2`), it does of any other.
                let mut own = numbered(&p.base, numbers[p.base.as_str()]);
                if own.iter().any(|name| forbidden.contains(name)) {
                    own.clear();
                }
                let stem = format!("styled-{}", p.base);
                let more = (2..).map(|n| format!("{stem}-{n}"));
                let mut names = own.into_iter().chain(more);
                names.find(free).context("no free recipe name")?
            }
        };
        taken.insert(name.clone());
        recipe_of.insert(p.key.clone(), name);
    }

    lap("names");
    // CSS of the recipes and the final class strings.
    let mut recipes_css = String::new();
    let mut classes: HashMap<usize, String> = HashMap::new();
    let mut styles: HashMap<usize, String> = HashMap::new();
    let mut inline: BTreeSet<String> = BTreeSet::new();
    for part in &parts {
        inline.extend(part.utilities.iter().cloned());
        classes.insert(part.node, part.utilities.join(" "));
        if !part.style.is_empty() {
            styles.insert(part.node, part.style.clone());
        }
    }
    for (key, members) in &groups {
        let name = &recipe_of[key];
        recipes_css.push_str(&key.replace(HOOK, name));
        let first = &parts[members[0]];
        recipes.fallback_hooks += usize::from(first.fallback.is_some());
        recipes.pseudo_element_hooks += usize::from(!first.pseudo_css.is_empty());
        for &m in members {
            let own = classes.entry(parts[m].node).or_default();
            *own = format!("{name} {own}").trim_end().to_owned();
        }
    }

    // The parts whose state an element inside them reads, and the controls others ask for.
    let groups = switch_plan.marked(&used_gates).into_iter();
    let groups = groups.map(|node| (node, format!("group/{}", switch_plan.markers[&node])));
    for (node, marker) in groups.chain(switch_plan.called(&used_gates)) {
        if let Some(own) = classes.get_mut(&node) {
            *own = if own.is_empty() {
                marker
            } else {
                format!("{marker} {own}")
            };
        }
    }

    lap("recipes css");
    // The CSS the generated project would produce.
    let candidates: Vec<String> = inline.iter().cloned().collect();
    let base_css = &base.css;
    let tailwind_dir =
        tailwind_dir.filter(|d| tailwind::bun_available() && d.join("dist/lib.mjs").is_file());
    let (after_sheet, oracle) = match &tailwind_dir {
        Some(dir) => {
            let theme_css = tailwind::default_theme();
            let input = format!(
                "{theme_css}\n{base_css}\n{central_text}\n{recipes_css}\n@tailwind utilities;\n"
            );
            let compiled = tailwind::compile(dir, &input, &candidates)?;
            (
                css::parse_sheet(&compiled),
                format!("tailwindcss {}", tailwind::version(dir)),
            )
        }
        None => {
            let uses: Vec<(String, String)> = candidates
                .iter()
                .map(|c| (tailwind::class_selector(c), c.clone()))
                .collect();
            let model = tailwind::modelled(&uses, &theme, "")
                .context("a class has no model expansion; install Tailwind (MOCHI_TAILWIND_DIR) to compile it")?;
            let text = format!(
                "{base_css}\n{}\n{model}\n{recipes_css}",
                central_sheet.to_css()
            );
            let sheet = css::parse_sheet(&text);
            (
                Sheet {
                    nodes: theme_as_root_sheet(&sheet).nodes,
                },
                "modelled utilities (no Tailwind found)".to_string(),
            )
        }
    };

    lap("tailwind compile");
    // Equality proof.
    let mut verify_widths: BTreeSet<u32> = reps.iter().copied().collect();
    verify_widths.extend(bounds.iter().skip(1).map(|b| b - 1));
    verify_widths.insert(snap.width);
    let verify_nodes: Vec<usize> = parts.iter().map(|p| p.node).collect();
    let pseudo_nodes: Vec<(usize, Vec<String>)> = parts
        .iter()
        .filter(|p| !p.pseudo.is_empty())
        .map(|p| (p.node, p.pseudo.clone()))
        .collect();
    // For work on the emitters only: the check is most of the run.
    let unchecked = std::env::var_os("MOCHI_TOKENS_NO_CHECK").is_some();
    let (verify_nodes, pseudo_nodes) = match unchecked {
        true => (Vec::new(), Vec::new()),
        false => (verify_nodes, pseudo_nodes),
    };
    let verification = check(
        snap,
        &inputs,
        &after_sheet,
        &classes,
        &styles,
        &verify_nodes,
        &verify_widths.into_iter().collect::<Vec<_>>(),
        &states_in_play,
        &|n| state_sensitive.contains(&n),
        &pseudo_nodes,
        &Expected {
            settle: &settle_map,
            reveals: &reveal_map,
            shown: &shown_map,
            closed: &closed_map,
            said_again: &said_again,
            bounds: &bounds,
            overlays: &overlays,
            switches: &switch_plan,
            pages: &pages,
            queried: &queried,
            normal: &speller.normal,
        },
    );

    lap("equality check");
    // Gaps.
    let (state_rule_count, state_rule_examples) = unreachable_state_rules(&cascades[0]);
    untranslated.state_rules_on_ancestors_or_pseudo_elements = state_rule_count;
    untranslated.state_rule_examples = state_rule_examples;
    let supported: Vec<&str> = MADE_BY_THE_BROWSER
        .into_iter()
        .chain(["before", "after"])
        .collect();
    let mut other_pseudo = BTreeSet::new();
    let mut other_pseudo_count = 0;
    for rule in &cascades[0].rules {
        if let Some(p) = rule.complex.pseudo_element()
            && !supported.contains(&p)
        {
            other_pseudo_count += 1;
            if other_pseudo.len() < 8 {
                other_pseudo.insert(rule.complex.to_css());
            }
        }
    }
    untranslated.rules_for_other_pseudo_elements = other_pseudo_count;
    untranslated.other_pseudo_element_examples = other_pseudo.into_iter().collect();
    untranslated.reduced_motion_with_state = cascades[0]
        .rules
        .iter()
        .filter(|r| {
            r.condition.contains("prefers-reduced-motion")
                && r.complex.compounds.last().is_some_and(|last| {
                    fn state(simples: &[Simple]) -> bool {
                        simples.iter().any(|s| match s {
                            Simple::Pseudo(n) => matches!(
                                n.as_str(),
                                "hover" | "active" | "focus" | "focus-visible" | "focus-within"
                            ),
                            Simple::Is(l) | Simple::Where(l) | Simple::Not(l) => {
                                l.0.iter()
                                    .any(|c| c.compounds.iter().any(|k| state(&k.simples)))
                            }
                            _ => false,
                        })
                    }
                    state(&last.simples)
                })
        })
        .count();
    let (at_css, at_counts) = at_rules(&sheet_refs);
    untranslated.at_rules_carried_verbatim = at_counts;

    // Rules that never apply in any sampled environment, and conditions evaluated only once.
    {
        let mut never: BTreeMap<String, usize> = BTreeMap::new();
        let mut environment: BTreeMap<String, usize> = BTreeMap::new();
        for (i, rule) in cascades[0].rules.iter().enumerate() {
            if rule.condition.is_empty() {
                continue;
            }
            let all_no = cascades.iter().chain(&reduced_main).all(|c| {
                c.rules
                    .get(i)
                    .is_some_and(|r| r.active == super::super::selector::Tri::No)
            });
            // `prefers-reduced-motion` is a translated variant (`motion-reduce:`), not an assumption.
            if !all_no
                && rule.condition.contains("prefers-reduced-motion")
                && !reduced_main.is_empty()
            {
                continue;
            }
            if all_no {
                *never.entry(rule.condition.clone()).or_default() += 1;
            } else if [
                "height",
                "orientation",
                "aspect-ratio",
                "resolution",
                "prefers-",
                "hover",
                "pointer",
                "color-scheme",
            ]
            .iter()
            .any(|f| rule.condition.contains(f))
            {
                *environment.entry(rule.condition.clone()).or_default() += 1;
            }
        }
        untranslated.never_applicable_conditions = never;
        untranslated.environment_conditions = environment;
        untranslated.at_rules_dropped = cascades[0].stats.skipped_at_rules.clone();
    }

    // Every custom property a class or recipe reads must be defined somewhere in the output.
    {
        fn names_after(text: &str, marker: &str) -> BTreeSet<String> {
            let mut out = BTreeSet::new();
            let mut rest = text;
            while let Some(i) = rest.find(marker) {
                let tail = &rest[i + marker.len()..];
                let end = tail
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                    .unwrap_or(tail.len());
                // `var(--x, fallback)` is self-sufficient: no definition is required.
                if !tail[end..].starts_with(',') {
                    out.insert(format!("--{}", &tail[..end]));
                }
                rest = &tail[end..];
            }
            out
        }
        let all_text: String = classes.values().cloned().collect::<Vec<_>>().join(" ")
            + "\n"
            + &recipes_css
            + base_css;
        let mut used = names_after(&all_text, "(--");
        let mut defined: BTreeSet<String> = definitions.keys().cloned().collect();
        // A registered property (`@property --x`, carried in at-rules.css) has its initial value
        // (or the guaranteed-invalid value for syntax `*`) in the browser: nothing to define.
        defined.extend(names_after(&at_css, "@property --"));
        // A custom property only defined behind a condition a capture cannot decide is not in the
        // output, so reading it, even with a fallback, is a real difference.
        for name in untranslated.undecidable_properties.keys() {
            if name.starts_with("--") && all_text.contains(&format!("var({name}")) {
                used.insert(name.clone());
            }
        }
        defined.extend(names_after(&all_text, "[--"));
        // `--x:` inside plain-CSS recipes.
        for line in recipes_css.lines().chain(base_css.lines()) {
            let t = line.trim_start();
            if t.starts_with("--")
                && let Some((n, _)) = t.split_once(':')
            {
                defined.insert(n.to_string());
            }
        }
        let (undefined, unresolved): (Vec<String>, Vec<String>) = used
            .difference(&defined)
            .cloned()
            .partition(|n| !cascades.iter().any(|c| c.declared_custom.contains(n)));
        untranslated.unresolved_variables = unresolved;
        untranslated.undefined_in_original = undefined;
    }

    // Utility statistics.
    let all_classes: BTreeSet<&String> = parts.iter().flat_map(|p| p.utilities.iter()).collect();
    let mut stats = UtilityStats {
        distinct_classes: all_classes.len(),
        ..Default::default()
    };
    for c in &all_classes {
        let body = tailwind::parse_class(c).map_or(c.as_str(), |p| p.body);
        if tailwind::parse_class(c).is_some_and(|p| {
            p.widths != Widths::default() || p.state.is_some() || p.when != When::default()
        }) {
            stats.variant_classes += 1;
        }
        if body.starts_with('[') {
            stats.arbitrary_properties += 1;
            let prop = body
                .trim_start_matches('[')
                .split(':')
                .next()
                .unwrap_or("?")
                .to_string();
            *arbitrary_by_property.entry(prop).or_default() += 1;
        } else {
            stats.named_utilities += 1;
        }
        if c.contains("var(--")
            || body
                .chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphabetic())
                && theme_backed(body, &theme)
        {
            stats.token_backed += 1;
        }
    }
    let mut top: Vec<(String, usize)> = arbitrary_by_property.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    stats.arbitrary_by_property = top.into_iter().take(25).collect();
    let total_inline: usize = classes
        .values()
        .map(|c| c.split_ascii_whitespace().count())
        .sum();
    stats.average_per_element = if classes.is_empty() {
        0.0
    } else {
        total_inline as f64 / classes.len() as f64
    };

    let mut gaps = vec![
        "Pseudo-elements other than ::before, ::after, ::placeholder, ::marker and ::backdrop (those a rule for every page gives are in base.css), and state selectors that sit on an ancestor (`.card:hover .title`) or on a pseudo-element, are not translated; see untranslated.".to_string(),
        "Only hover, focus, focus-visible and active are forced, one at a time on the element itself; combinations (hover + focus) are not.".to_string(),
        "States set by script (open, selected, pressed) are translated for the controls the project rebuilds and for `<details>` (see switches); anywhere else their styles exist only as far as the captured state shows.".to_string(),
        "Widths are sampled at a representative of every interval between the media-query thresholds, plus one pixel below each; viewport height, orientation, resolution and container queries are not varied.".to_string(),
        "`!important` is flattened: each property keeps its winning value.".to_string(),
        "Declarations are the author cascade only: UA defaults and Tailwind preflight are not emitted, so the project must not import a preflight/reset that disagrees with the captured one (the captured site's own reset is part of the author styles).".to_string(),
        "@keyframes, @font-face and @property rules are carried verbatim in at-rules.css; animation-name, transition and animation-timeline declarations are translated but how they move is not verified.".to_string(),
        "SVG presentation attributes and canvas/WebGL drawing are not CSS and are not covered.".to_string(),
        "The equality check is static (cascade engine over the compiled output); it does not replace the browser harness.".to_string(),
    ];
    if tailwind_dir.is_none() {
        gaps.push("No Tailwind package was found: the equality check ran against this crate's own model of the utilities, not a real Tailwind build.".to_string());
    }
    if out.report.status != "static_checks_only_not_browser_verified" {
        gaps.push(format!(
            "The token rewrite reported status {}.",
            out.report.status
        ));
    }
    if !untranslated.recovered_from_computed.is_empty() {
        gaps.push(format!(
            "Empty-valued longhands recovered from the captured computed style ({:?}) are frozen at that resting value at every width and state ({:?} also recovered inside forced states); the static check does not count them ({} comparisons) because the output carries the same text. var()-driven variation of these values is lost.",
            untranslated.recovered_from_computed, untranslated.recovered_in_states, verification.recovered_unverified
        ));
    }
    {
        let t = &untranslated.text_visibility;
        gaps.push(format!(
            "Text elements at the captured width: {} visible, {} hidden by opacity 0, {} by visibility: hidden, {} by display: none (of {}). {} opacity-0 elements were revealed as once-only fades; visibility/display panels (pinned story steps, carousels, responsive duplicates) stay as captured because showing them all at once would stack them.",
            t.visible, t.hidden_by_opacity, t.hidden_by_visibility, t.hidden_by_display,
            t.text_elements, untranslated.reveal_pre_state_elements
        ));
    }
    if !switch_stats.shown_by_assumption.is_empty() {
        gaps.push(format!(
            "{} part(s) of controls are shown when the control opens because nothing in the capture says how the original shows them: the declaration that hides them is dropped in that state ({}). The original's own look there (a size its script measures, for example) is not known.",
            switch_stats.shown_by_assumption.len(),
            some_of(&switch_stats.shown_by_assumption)
        ));
    }
    if !switch_stats.closed_by_assumption.is_empty() {
        gaps.push(format!(
            "{} panel(s) of controls are taken out of sight while closed by an assumption, because no rule of the page does it ({}): they get what hides the other closed panels of the control, or `display: none`.",
            switch_stats.closed_by_assumption.len(),
            some_of(&switch_stats.closed_by_assumption)
        ));
    }
    if !switch_stats.closed_in_place.is_empty() {
        gaps.push(format!(
            "{} control(s) keep their closed panels in the row, clipped by what is around them as in the capture: without their boxes the open panel would move ({}). Choosing another member does not bring its panel into view.",
            switch_stats.closed_in_place.len(),
            some_of(&switch_stats.closed_in_place)
        ));
    }
    if !switch_stats.without_a_second_look.is_empty() {
        gaps.push(format!(
            "{} control(s) look the same in both states: the stylesheets have no rule for the state the capture does not show ({}).",
            switch_stats.without_a_second_look.len(),
            some_of(&switch_stats.without_a_second_look)
        ));
    }
    if switch_stats.changed_by_another_member > 0 {
        gaps.push(format!(
            "{} element(s) look different in the capture because a control they are not part of is on, or another member of theirs (`.switch[aria-checked=\"true\"] ~ .price`, `.list:has(.item.is-open) .item`). Such effects are not translated: outside the control the captured look stays whatever its state, and a member looks as if the others were off.",
            switch_stats.changed_by_another_member
        ));
    }
    if untranslated.reduced_motion_with_state > 0 {
        gaps.push(format!(
            "{} rule(s) combine a state (hover/focus/active) with a prefers-reduced-motion condition: only the state under no-preference and the reduced-motion layer at rest are translated, not their combination.",
            untranslated.reduced_motion_with_state
        ));
    }
    for o in &untranslated.viewport_overlays {
        gaps.push(match &o.skipped {
            Some(why) => format!("Viewport {} not used: {why}.", o.viewport),
            None => format!(
                "Viewport {}: widths {}..{} follow this capture for {} paired elements ({} primary-only, {} only in this capture are not translated); elsewhere the primary capture's cascade decides, so widths between captured viewports, and script-toggled classes at them, are not captured.",
                o.viewport, o.from, if o.to == 0 { "∞".to_string() } else { o.to.to_string() },
                o.aligned_elements, o.primary_only, o.other_only
            ),
        });
    }
    if !untranslated.settled_from_computed.is_empty() {
        gaps.push(format!(
            "End states written instead of the stylesheet's pre-reveal values ({:?}, elements per property): the captured computed style says a script (GSAP, WAAPI, an observer) had revealed these elements (opacity 0 -> 1, an offset translate -> none) while the author declaration is still the hidden one. The reveal itself is not reproduced; the elements start in the end state. The static check does not count these comparisons (included in the {} unverified).",
            untranslated.settled_from_computed, verification.recovered_unverified
        ));
    }
    if !untranslated.undefined_in_original.is_empty() {
        gaps.push(format!(
            "Custom properties read but never defined by the page's own styles ({:?}): carried unchanged; the declarations using them are invalid at computed-value time before and after, and the static check skips them ({} comparisons).",
            untranslated.undefined_in_original, verification.skipped_uncertain
        ));
    }
    for (prop, count) in &untranslated.undecidable_properties {
        gaps.push(format!(
            "{prop}: a rule behind a condition a capture cannot decide sets it on {count} element(s); the condition is not translated, the value is the captured one or the one without that rule."
        ));
        if gaps.len() > 40 {
            break;
        }
    }

    let status = if verification.different > 0 {
        "static_differences_found"
    } else if out.report.status == "static_differences_found" {
        // The comparison's "before" side is the tokenized sheets: if those are not proven equal to
        // the original, neither is this translation.
        "tokens_check_failed"
    } else if verification.compared == 0 {
        "static_check_vacuous"
    } else if !untranslated.unresolved_variables.is_empty()
        || untranslated
            .undecidable_properties
            .keys()
            .any(|p| !p.starts_with("--"))
    {
        // Rules whose conditions a capture cannot decide are left out of the output.
        "static_check_incomplete"
    } else {
        "static_checks_only_not_browser_verified"
    };
    let report = StyleReport {
        schema_version: 1,
        page: page.display().to_string(),
        status,
        oracle,
        tokens_status: out.report.status.to_string(),
        viewport: [snap.width, snap.height],
        breakpoints: bounds.clone(),
        elements_translated: classes.len(),
        utilities: stats,
        recipes,
        check: verification,
        switches: switch_stats,
        untranslated,
        gaps,
    };

    let mut files = out.files.clone();
    files.insert("src/styles/base.css".into(), base.css.clone());
    files.insert("src/styles/recipes.css".into(), recipes_css);
    files.insert("src/styles/at-rules.css".into(), at_css);
    let mut map: BTreeMap<usize, &String> = BTreeMap::new();
    for (k, v) in &classes {
        map.insert(*k, v);
    }
    files.insert(
        "styles.classes.json".into(),
        serde_json::to_string_pretty(&map)?,
    );
    files.insert(
        "styles.report.json".into(),
        serde_json::to_string_pretty(&report)?,
    );
    files.insert("styles.report.md".into(), markdown(&report));
    Ok(StylePlan {
        classes,
        styles,
        theme,
        files,
        report,
        tokens: out.tokens.clone(),
        signs: switch_plan.signs(&used_gates),
        recipe_names: (recipe_of.values().cloned())
            .chain(switch_plan.called(&used_gates).into_values())
            .collect(),
        recipes: recipe_of.into_iter().collect(),
    })
}

/// What the page's own variables are on its root anyway, because the theme defines them there.
fn with_theme(
    mut floor: Floor,
    definitions: &BTreeMap<String, Vec<css::Component>>,
    rest: &[Layer],
) -> Floor {
    let wanted = |name: &String| rest.iter().all(|l| l.decls.contains_key(name));
    let theme: Vec<_> = definitions.iter().filter(|(n, _)| wanted(n)).collect();
    let layers = floor.rest.iter_mut();
    for layer in layers.chain(floor.states.values_mut().flatten()) {
        for (name, value) in &theme {
            if !layer.decls.contains_key(*name) {
                layer.order.insert(0, (*name).clone());
                layer.decls.insert((*name).clone(), css::to_css(value));
            }
        }
    }
    floor
}

fn theme_backed(body: &str, theme: &Theme) -> bool {
    super::classes::expand(body, theme).is_some_and(|d| d.iter().any(|(_, v)| v.contains("var(--")))
}

fn markdown(r: &StyleReport) -> String {
    let u = &r.utilities;
    let mut out = format!(
        "# Style translation report\n\nPage `{}`, status `{}`, checked against {}.\n\n{} elements translated into {} distinct classes ({} named utilities, {} arbitrary properties, {} with width/state variants, {} backed by tokens), {:.1} classes per element on average. {} plain-CSS recipes, {} of them with rules for pseudo-elements.\n\n",
        r.page,
        r.status,
        r.oracle,
        r.elements_translated,
        u.distinct_classes,
        u.named_utilities,
        u.arbitrary_properties,
        u.variant_classes,
        u.token_backed,
        u.average_per_element,
        r.recipes.fallback_hooks,
        r.recipes.pseudo_element_hooks
    );
    let c = &r.check;
    out.push_str(&format!(
        "## Equality\n\nWidths {:?}, states {:?}: {} element-states, {} property comparisons, {} equal, {} different, {} skipped as undecidable.\n\n",
        c.widths, c.states, c.element_states, c.compared, c.equal, c.different, c.skipped_uncertain
    ));
    for d in c.samples.iter().take(10) {
        out.push_str(&format!(
            "- w{} {:?} {} {}: `{}` -> `{}`\n",
            d.width, d.state, d.element, d.property, d.before, d.after
        ));
    }
    let w = &r.switches;
    if w.members > 0 {
        out.push_str(&format!(
            "\n## Controls\n\n{} members of controls ({} on in the capture); what operating them changes in the original's markup: {:?}. {} elements belong to one, {} look different while it is on.\n",
            w.members, w.captured_on, w.edits, w.elements, w.elements_that_change
        ));
    }
    out.push_str("\n## Most used arbitrary properties (no utility fits)\n\n");
    for (p, n) in &u.arbitrary_by_property {
        out.push_str(&format!("- `{p}`: {n}\n"));
    }
    let x = &r.untranslated;
    out.push_str(&format!(
        "\n## Not translated\n\n- undecidable properties: {:?}\n- elements with flattened `!important`: {}\n- empty-valued declarations in the capture: {:?}\n- state rules on ancestors or pseudo-elements: {} {:?}\n- rules for other pseudo-elements: {} {:?}\n- animation/transition properties: {:?}\n- mask/timeline properties: {:?}\n- canvas elements: {}\n- at-rules carried verbatim: {:?}\n",
        x.undecidable_properties, x.important_flattened_elements, x.empty_value_declarations, x.state_rules_on_ancestors_or_pseudo_elements,
        x.state_rule_examples, x.rules_for_other_pseudo_elements, x.other_pseudo_element_examples, x.animation_properties,
        x.mask_and_timeline_properties, x.canvas_elements, x.at_rules_carried_verbatim
    ));
    out.push_str("\n## Explicit gaps\n\n");
    for g in &r.gaps {
        out.push_str(&format!("- {g}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::switches::Pages;
    use super::*;
    use serde_json::json;

    /// html > body > [div.card x2, div.tile x2, button.btn, section.hero] with the given stylesheet.
    fn capture(dir: &Path, rules: &[&str], viewport: (u32, u32)) {
        let pages = dir.join("reconstruction").join("pages");
        std::fs::create_dir_all(&pages).unwrap();
        let el = |parent: Option<usize>, tag: &str, class: &str| {
            json!({"parent": parent, "kind": "element", "tag": tag,
                   "attributes": [{"name": "class", "value": class}], "style": 0, "pseudo": {}})
        };
        let mut nodes = vec![el(None, "html", ""), el(Some(0), "body", "")];
        nodes.push(el(Some(1), "div", "card is-open"));
        nodes.push(el(Some(1), "div", "card"));
        nodes.push(el(Some(1), "div", "tile"));
        nodes.push(el(Some(1), "div", "tile"));
        nodes.push(el(Some(1), "button", "btn"));
        nodes.push(el(Some(1), "section", "hero"));
        nodes[2]["pseudo"] = json!({"::before": 0});
        nodes[3]["pseudo"] = json!({"::before": 0});
        let page = json!({
            "url": "https://t.test/", "viewport": {"width": viewport.0, "height": viewport.1}, "color_scheme": "dark",
            "nodes": nodes,
            "styles": {"strings": ["font-size", "16px", "--brand", "#0a84ff"], "maps": [[[0, 1], [2, 3]]]},
            "stylesheets": [{"href": null, "rules": rules}],
        });
        std::fs::write(
            pages.join(format!("page-00000-{}x{}.json", viewport.0, viewport.1)),
            page.to_string(),
        )
        .unwrap();
    }

    const RULES: &[&str] = &[
        ":root { --brand: #0a84ff }",
        ".card { display: flex; align-items: center; padding: 16px; color: var(--brand); position: relative; margin-top: 8px }",
        "@media (min-width: 600px) { .card { padding: 32px; flex-direction: row } }",
        ".card::before { content: \"x\"; display: block }",
        ".tile { display: grid; gap: 8px; padding: 4px; color: #111 }",
        ".btn { color: #111; background: #fff; border-radius: 4px; cursor: pointer }",
        ".btn:hover { color: #fff; opacity: 0.5 }",
        ".hero { background: red; background-color: blue; z-index: 3 }",
        "html { font-size: 16px }",
    ];

    fn plan(rules: &[&str], tailwind: Option<PathBuf>) -> StylePlan {
        let dir = tempfile::tempdir().unwrap();
        capture(dir.path(), rules, (1000, 800));
        let mut opts = StyleOptions::standard();
        opts.tailwind_dir =
            tailwind.or_else(|| std::env::var("MOCHI_TAILWIND_DIR").ok().map(PathBuf::from));
        translate(
            dir.path(),
            Path::new("reconstruction/pages/page-00000-1000x800.json"),
            &opts,
        )
        .unwrap()
    }

    #[test]
    fn translates_equal_with_variants_recipes_and_fallbacks() {
        let p = plan(RULES, None);
        let r = &p.report;
        assert_eq!(r.check.different, 0, "{:?}", r.check.samples);
        assert!(
            r.check.compared > 0 && r.status == "static_checks_only_not_browser_verified",
            "{}",
            r.status
        );
        assert_eq!(p.classes[&4], "grid gap-2 p-1 text-neutral-800");
        assert_eq!(p.classes[&4], p.classes[&5]);
        // The pseudo-element is said on its element, the width in a variant.
        let card = "relative mt-2 flex items-center p-4 text-(--brand) \
                    before:block before:content-['x'] min-[600px]:p-8";
        let sorted = |c: &str| c.split(' ').map(str::to_owned).collect::<BTreeSet<_>>();
        assert_eq!(sorted(&p.classes[&2]), sorted(card), "{}", p.classes[&2]);
        assert_eq!(p.classes[&2], p.classes[&3]);
        // Of a shorthand and its longhand, what comes last.
        assert_eq!(p.classes[&7], "z-3 bg-[blue]");
        assert_eq!(p.files["src/styles/recipes.css"], "");
        // Hover becomes a variant class on the button.
        let btn = &p.classes[&6];
        assert!(btn.contains("hover:"), "{btn}");
        assert!(btn.contains("cursor-pointer"), "{btn}");
        // The bridge hands the classes to the emitter and counts what it did not cover.
        let bridge = p.bridge();
        let doc = crate::semantic::ir::Doc::from_html("");
        use crate::semantic::emit::StyleBridge;
        assert_eq!(bridge.class_name(&doc, 6, &["btn".into()]), *btn);
        assert_eq!(
            bridge.class_name(&doc, 99, &["x".into(), "y".into()]),
            "x y"
        );
        assert_eq!(bridge.missed.borrow().len(), 1);
    }

    #[test]
    fn a_wrong_translation_is_caught() {
        // Corrupt the output by hand: change a class and re-run the check against the same CSS.
        let p = plan(RULES, None);
        let mut classes = p.classes.clone();
        classes.insert(6, "text-left".into());
        let dir = tempfile::tempdir().unwrap();
        capture(dir.path(), RULES, (1000, 800));
        let corpus = Corpus::load(dir.path()).unwrap();
        let snap = &corpus.snapshots[0];
        let after = css::parse_sheet(".text-left { text-align: left }");
        let before_sheet = css::parse_sheet(RULES.join("\n").as_str());
        let inputs = [SheetInput {
            sheet: &before_sheet,
            index: 0,
            media: "",
        }];
        let check = super::super::verify::check(
            snap,
            &inputs,
            &after,
            &classes,
            &HashMap::new(),
            &[6],
            &[1000],
            &BTreeSet::new(),
            &|_| true,
            &[],
            &Expected {
                settle: &HashMap::new(),
                reveals: &HashMap::new(),
                shown: &HashMap::new(),
                closed: &HashMap::new(),
                said_again: &HashMap::new(),
                bounds: &[0],
                overlays: &[],
                switches: &SwitchPlan::default(),
                pages: &Pages::default(),
                queried: &HashMap::new(),
                normal: &super::super::classes::tests::speller("", None).normal,
            },
        );
        assert!(check.different > 0, "{check:?}");
    }
}
