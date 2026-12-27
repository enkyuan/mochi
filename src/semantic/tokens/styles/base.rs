//! The base layer: a site's rules for every element (`*`), for kinds of elements (`button`,
//! `h1, h2`) and for the page itself, carried over as one stylesheet in `@layer base` instead of
//! being repeated in the classes of every element they reach.
//!
//! Carrying a rule over is never an assumption about an element: what the layer gives it is
//! resolved like any other stylesheet ([`Floor`]), its classes say what is different, and the
//! equality check has the layer in front of the utilities.

use super::super::capture::Snapshot;
use super::super::cascade::{Cascade, FlatRule, SheetInput, layer_cmp};
use super::super::css::{self, Declaration, Sheet, Tok};
use super::super::selector::{Combinator, Complex, SelectorList, Simple, Tri};
use super::super::verify::environment;
use super::layers::{Layer, State, expand_box, overlaps};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The project's `base.css`.
#[derive(Debug, Default, Clone)]
pub struct Base {
    /// With the `@layer base` around it; empty when the site has no such rules.
    pub css: String,
    pub rules: usize,
}

/// One captured page: its snapshot and the stylesheets it uses, in order.
pub struct PageSheets<'a> {
    pub snapshot: &'a Snapshot,
    pub inputs: &'a [SheetInput<'a>],
}

/// What the base layer gives one element: at rest and in every state, per width interval.
#[derive(Debug, Default, Clone)]
pub struct Floor {
    pub rest: Vec<Layer>,
    pub states: BTreeMap<State, Vec<Layer>>,
}

impl Floor {
    pub fn at(&self, interval: usize, state: Option<State>) -> Option<&Layer> {
        let layers = match state {
            Some(state) => self.states.get(&state).unwrap_or(&self.rest),
            None => &self.rest,
        };
        layers.get(interval)
    }
}

/// Is a selector about kinds of elements only? Classes, ids and attributes that scripts change
/// are for the element that carries them.
fn general(complex: &Complex) -> bool {
    complex.leading.is_none()
        && !complex.compounds.is_empty()
        && complex
            .combinators
            .iter()
            .all(|c| *c == Combinator::Descendant)
        && complex
            .compounds
            .iter()
            .all(|c| c.simples.iter().all(general_simple))
}

fn general_simple(simple: &Simple) -> bool {
    let all = |list: &SelectorList| list.0.iter().all(general);
    match simple {
        Simple::Type(_) | Simple::Universal | Simple::PseudoElement { .. } => true,
        Simple::Attr { name, .. } => matches!(name.as_str(), "type" | "href"),
        Simple::Pseudo(name) => matches!(
            name.as_str(),
            "root" | "hover" | "active" | "focus" | "focus-visible" | "focus-within" | "disabled"
        ),
        Simple::Is(list) | Simple::Where(list) | Simple::Not(list) => all(list),
        _ => false,
    }
}

/// The conditions of a rule that the project has to ask for as well: widths and reduced motion.
/// `None` when the rule never applies, or when that cannot be told.
fn conditions(rule: &FlatRule) -> Option<Vec<String>> {
    if rule.condition.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for (i, part) in rule.condition.split(" and @").enumerate() {
        let part = if i == 0 {
            part.to_owned()
        } else {
            format!("@{part}")
        };
        let words = features(&part);
        let translated = |w: &String| w.contains("width") || w == "prefers-reduced-motion";
        if part.starts_with("@media") && words.iter().any(translated) {
            if !words.iter().all(translated) {
                return None;
            }
            out.push(part);
        } else if rule.active != Tri::Yes {
            // A constant of the capture (`print`, `@supports`), and not what holds.
            return None;
        }
    }
    Some(out)
}

/// The media features a condition names.
fn features(condition: &str) -> Vec<String> {
    fn visit(components: &[css::Component], out: &mut Vec<String>) {
        for c in components {
            match c {
                css::Component::Tok(Tok::Ident(name))
                    if !matches!(
                        name.as_str(),
                        "and" | "or" | "only" | "screen" | "all" | "reduce" | "no-preference"
                    ) =>
                {
                    out.push(name.to_ascii_lowercase());
                }
                css::Component::Func(_, inner)
                | css::Component::Paren(inner)
                | css::Component::Square(inner) => visit(inner, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    let text = condition.split_once(' ').map_or("", |(_, rest)| rest);
    visit(&css::parse_components(text), &mut out);
    out
}

/// Names of the ids, classes, tags and attributes on the elements of a page.
#[derive(Default)]
struct Present {
    classes: HashSet<String>,
    ids: HashSet<String>,
    tags: HashSet<String>,
    attributes: HashSet<String>,
}

impl Present {
    fn of(pages: &[PageSheets<'_>]) -> Present {
        let mut out = Present::default();
        for page in pages {
            for node in page.snapshot.elements() {
                let Some(element) = page.snapshot.element(node) else {
                    continue;
                };
                out.tags.insert(element.tag.clone());
                for (name, value) in &element.attributes {
                    out.attributes.insert(name.clone());
                    match name.as_str() {
                        "class" => out
                            .classes
                            .extend(value.split_ascii_whitespace().map(str::to_owned)),
                        "id" => {
                            out.ids.insert(value.clone());
                        }
                        _ => {}
                    }
                }
            }
        }
        out
    }

    /// Can a selector match an element of these pages, whatever state it is in?
    fn may_match(&self, complex: &Complex) -> bool {
        let mut simples = complex.compounds.iter().flat_map(|c| &c.simples);
        simples.all(|s| match s {
            Simple::Class(name) => self.classes.contains(name),
            Simple::Id(name) => self.ids.contains(name),
            Simple::Type(name) => self.tags.contains(name),
            Simple::Attr { name, .. } => self.attributes.contains(name),
            _ => true,
        })
    }
}

type Key = (Option<Vec<usize>>, Vec<String>, String, String);

struct Candidate {
    key: Key,
    selector: String,
    conditions: Vec<String>,
    declarations: Vec<Declaration>,
    layer: Option<Vec<usize>>,
}

fn text(d: &Declaration) -> String {
    let important = if d.important { " !important" } else { "" };
    format!(
        "{}: {}{important};",
        d.name,
        css::to_css(&css::trim(&d.value))
    )
}

fn atoms_of(d: &Declaration) -> Vec<String> {
    match expand_box(&d.name, &d.value) {
        Some(list) => list.into_iter().map(|(name, _)| name).collect(),
        None => vec![d.name.clone()],
    }
}

/// Does another `!important` declaration reach what this one sets? The layer would then win over
/// it: an important declaration beats those of later layers.
fn contested(d: &Declaration, own: &FlatRule, rules: &[FlatRule], present: &Present) -> bool {
    let names = atoms_of(d);
    rules.iter().any(|rule| {
        !std::rc::Rc::ptr_eq(&rule.decls, &own.decls)
            && (rule.active != Tri::No || conditions(rule).is_some_and(|c| !c.is_empty()))
            && rule.decls.iter().any(|other| {
                other.important
                    && atoms_of(other)
                        .iter()
                        .any(|a| names.iter().any(|b| overlaps(a, b)))
            })
            && rule.complex.pseudo_element() == own.complex.pseudo_element()
            && present.may_match(&rule.complex)
    })
}

fn candidates(page: &PageSheets<'_>, present: &Present) -> Vec<Candidate> {
    let mut reduced = environment(page.snapshot);
    reduced.reduced_motion = true;
    let cascade = Cascade::build(page.inputs, &environment(page.snapshot));
    let under_reduced = Cascade::build(page.inputs, &reduced);
    let styled_inline: Vec<Declaration> = page
        .snapshot
        .elements()
        .filter_map(|n| page.snapshot.element(n))
        .flat_map(|e| &e.attributes)
        .filter(|(name, value)| name == "style" && value.contains("!important"))
        .flat_map(|(_, value)| css::parse_declarations(value))
        .filter(|d| d.important)
        .collect();
    let mut out = Vec::new();
    for (at, rule) in cascade.rules.iter().enumerate() {
        // The central file has the page's tokens already.
        if rule.sheet == usize::MAX || !general(&rule.complex) {
            continue;
        }
        let Some(conditions) = conditions(rule) else {
            continue;
        };
        let empty: Vec<&Declaration> = (rule.decls.iter())
            .filter(|d| !d.is_custom() && css::trim(&d.value).is_empty())
            .collect();
        let declarations: Vec<Declaration> = rule
            .decls
            .iter()
            .filter(|d| !empty.iter().any(|e| overlaps(&e.name, &d.name)))
            .filter(|d| {
                let inline = || {
                    styled_inline
                        .iter()
                        .any(|other| overlaps(&other.name, &d.name))
                };
                !d.important
                    || !(inline()
                        || contested(d, &under_reduced.rules[at], &under_reduced.rules, present))
            })
            .cloned()
            .collect();
        if declarations.is_empty() {
            continue;
        }
        let selector = rule.complex.to_css();
        let body: Vec<String> = declarations.iter().map(text).collect();
        out.push(Candidate {
            key: (
                rule.layer.clone(),
                conditions.clone(),
                selector.clone(),
                body.join(" "),
            ),
            selector,
            conditions,
            declarations,
            layer: rule.layer.clone(),
        });
    }
    out
}

impl Base {
    /// The general rules that all pages have, in the order of their layers and then of the
    /// source.
    pub fn of(pages: &[PageSheets<'_>]) -> Base {
        let present = Present::of(pages);
        let mut routes = pages.iter().map(|page| candidates(page, &present));
        let Some(mut rules) = routes.next() else {
            return Base::default();
        };
        for other in routes {
            // Where each rule stands on the other page; one that is not there, or stands before
            // one that it follows here, is left to the classes.
            let mut places: HashMap<&Key, Vec<usize>> = HashMap::new();
            for (at, rule) in other.iter().enumerate().rev() {
                places.entry(&rule.key).or_default().push(at);
            }
            let mut last = None;
            rules.retain(|rule| {
                let Some(at) = places.get_mut(&rule.key).and_then(Vec::pop) else {
                    return false;
                };
                let follows = last.is_none_or(|last| at > last);
                if follows {
                    last = Some(at);
                }
                follows
            });
        }
        rules.sort_by(|a, b| layer_cmp(&a.layer, &b.layer));
        Base {
            css: write(&rules),
            rules: rules.len(),
        }
    }

    pub fn sheet(&self) -> Sheet {
        css::parse_sheet(&self.css)
    }
}

/// Rules that follow each other with the same declarations are one with a list of selectors.
fn write(rules: &[Candidate]) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let mut out = String::from("@layer base {\n");
    // A browser that does not know one selector of a list drops the whole rule.
    let known = |rule: &Candidate| match rule.selector.split_once("::") {
        Some((_, name)) => matches!(name, "before" | "after" | "backdrop" | "placeholder"),
        None => true,
    };
    let together = rules.chunk_by(|a, b| {
        let same = a.key.0 == b.key.0 && a.key.1 == b.key.1 && a.key.3 == b.key.3;
        same && known(a) && known(b)
    });
    for (i, group) in together.enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let first = &group[0];
        let mut indent = String::from("  ");
        for condition in &first.conditions {
            out.push_str(&format!("{indent}{condition} {{\n"));
            indent.push_str("  ");
        }
        let mut seen = BTreeSet::new();
        let selectors: Vec<&str> = group
            .iter()
            .map(|r| r.selector.as_str())
            .filter(|s| seen.insert(*s))
            .collect();
        out.push_str(&format!(
            "{indent}{} {{\n",
            selectors.join(&format!(",\n{indent}"))
        ));
        for d in &first.declarations {
            out.push_str(&format!("{indent}  {}\n", text(d)));
        }
        out.push_str(&format!("{indent}}}\n"));
        for _ in &first.conditions {
            indent.truncate(indent.len() - 2);
            out.push_str(&format!("{indent}}}\n"));
        }
    }
    out.push_str("}\n");
    out
}
