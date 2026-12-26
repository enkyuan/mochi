//! Placements -> class lists, and plain-CSS recipes for what utilities cannot express
//! unambiguously (overlapping shorthands, pseudo-elements, unsafe values).

use super::super::css;
use super::classes::{self, Theme};
use super::layers::{Layer, Placed, REVERT, State, implied, overlaps};
use super::switches::Gate;
use std::collections::BTreeMap;

/// `min-[600px]:data-open:hover:`; reduced motion is a condition of the page and comes before the
/// element's own.
pub fn variant_prefix(min: Option<u32>, state: Option<State>, gate: Option<&Gate>) -> String {
    let mut out = String::new();
    if let Some(w) = min {
        out.push_str(&format!("min-[{w}px]:"));
    }
    let mut variants = vec![
        gate.map(Gate::variant),
        state.map(|s| s.variant().to_string()),
    ];
    if state == Some(State::ReducedMotion) {
        variants.reverse();
    }
    for v in variants.into_iter().flatten() {
        out.push_str(&v);
        out.push(':');
    }
    out
}

/// Four-sided families that collapse into their shorthand when all sides agree.
const SIDES: &[(&str, [&str; 4])] = &[
    (
        "padding",
        [
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ],
    ),
    (
        "margin",
        ["margin-top", "margin-right", "margin-bottom", "margin-left"],
    ),
    ("inset", ["top", "right", "bottom", "left"]),
    (
        "border-width",
        [
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
        ],
    ),
    (
        "border-style",
        [
            "border-top-style",
            "border-right-style",
            "border-bottom-style",
            "border-left-style",
        ],
    ),
    (
        "border-color",
        [
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
        ],
    ),
    (
        "border-radius",
        [
            "border-top-left-radius",
            "border-top-right-radius",
            "border-bottom-right-radius",
            "border-bottom-left-radius",
        ],
    ),
];

fn render_one(prop: &str, value: &Option<String>, theme: &Theme) -> Option<String> {
    match value {
        None => classes::render(prop, &css::parse_components(REVERT), theme)
            .filter(|c| c.starts_with('[')),
        Some(v) => classes::render(prop, &css::parse_components(v), theme),
    }
}

/// Utilities for a set of placements, sorted deterministically. `None` when some value has no
/// safe class spelling (the element then goes to a plain-CSS recipe).
pub fn render_classes(placed: &[Placed], theme: &Theme) -> Option<Vec<String>> {
    type Variant<'a> = (Option<&'a Gate>, Option<u32>, Option<State>);
    let mut groups: BTreeMap<Variant<'_>, BTreeMap<&str, &Option<String>>> = BTreeMap::new();
    for p in placed {
        groups
            .entry((p.gate.as_ref(), p.min, p.state))
            .or_default()
            .insert(p.prop.as_str(), &p.value);
    }
    let mut out = Vec::new();
    for ((gate, min, state), mut props) in groups {
        let prefix = variant_prefix(min, state, gate);
        for (short, sides) in SIDES {
            let first: Option<&Option<String>> = props.get(sides[0]).copied();
            let all_equal = first.is_some_and(|f| {
                f.is_some() && sides.iter().all(|s| props.get(s).copied() == Some(f))
            });
            if all_equal {
                let first = first.expect("checked");
                for s in sides {
                    props.remove(s);
                }
                props.insert(short, first);
            }
        }
        for (prop, value) in props {
            out.push(format!("{prefix}{}", render_one(prop, value, theme)?));
        }
    }
    Some(out)
}

fn block(selector: &str, decls: &[(String, String)], indent: &str) -> String {
    let mut out = format!("{indent}{selector} {{\n");
    for (p, v) in decls {
        out.push_str(&format!("{indent}  {p}: {v};\n"));
    }
    out.push_str(&format!("{indent}}}\n"));
    out
}

/// What a block has to write on top of what is already in force (`prev`): `revert` for what
/// disappeared, then the changed declarations in precedence order. A declaration that did not
/// change is written again when an earlier one in the block overlaps it (a shorthand resets its
/// longhands), so the cascade inside the block ends where the layer does.
fn delta(
    order: &[String],
    decls: &BTreeMap<String, String>,
    prev: &BTreeMap<String, String>,
    prev_order: &[String],
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // Two overlapping declarations (`background` / `background-color`) that swapped places keep
    // their values but change who wins: write the whole layer.
    let position = |list: &[String], p: &str| list.iter().position(|x| x == p);
    let reordered = !prev_order.is_empty()
        && order.iter().enumerate().any(|(i, a)| {
            order[i + 1..].iter().any(|b| {
                overlaps(a, b)
                    && matches!(
                        (position(prev_order, a), position(prev_order, b)),
                        (Some(x), Some(y)) if x > y
                    )
            })
        });
    if reordered {
        return prev
            .keys()
            .filter(|p| !decls.contains_key(*p))
            .map(|p| (p.clone(), REVERT.to_string()))
            .chain(
                order
                    .iter()
                    .filter_map(|p| decls.get(p).map(|v| (p.clone(), v.clone()))),
            )
            .collect();
    }
    let mut written: Vec<&String> = Vec::new();
    for p in prev.keys() {
        if !decls.contains_key(p) {
            out.push((p.clone(), REVERT.to_string()));
            written.push(p);
        }
    }
    for p in order {
        let Some(v) = decls.get(p) else { continue };
        if prev.get(p) != Some(v) || written.iter().any(|q| overlaps(q, p)) {
            out.push((p.clone(), v.clone()));
            written.push(p);
        }
    }
    out
}

fn ordered(layer: &Layer, previous: Option<&Layer>) -> Vec<(String, String)> {
    let none = BTreeMap::new();
    delta(
        &layer.order,
        &layer.decls,
        previous.map_or(&none, |p| &p.decls),
        previous.map_or(&[][..], |p| &p.order),
    )
}

fn wrap(min: Option<u32>, inner: String) -> String {
    match min {
        None => inner,
        Some(w) => {
            let indented: String = inner.lines().map(|l| format!("  {l}\n")).collect();
            format!("@media (width >= {w}px) {{\n{indented}}}\n")
        }
    }
}

/// The layers of an element behind one gate, per width interval and per forced state.
#[derive(Debug, Clone)]
pub struct GateLayers {
    pub gate: Gate,
    pub rest: Vec<Layer>,
    pub states: BTreeMap<State, Vec<Layer>>,
}

/// One rule of a recipe: where it applies, how strong it is and what it declares.
struct Block {
    min: Option<u32>,
    state: Option<State>,
    gate: Option<Gate>,
    decls: Vec<(String, String)>,
}

impl Block {
    /// `pseudo` is written after every condition on the element: `.icon[data-open]::after`.
    fn css(&self, class: &str, pseudo: &str) -> String {
        let mut own = match &self.gate {
            Some(g) => g.selector(class),
            None => class.to_string(),
        };
        if let Some(s) = self.state.filter(|s| *s != State::ReducedMotion) {
            own.push_str(&format!(":{}", s.variant()));
        }
        own.push_str(pseudo);
        let mut css = block(&own, &self.decls, "");
        let condition = match self.state {
            Some(State::ReducedMotion) => Some("(prefers-reduced-motion: reduce)"),
            Some(State::Hover) => Some("(hover: hover)"),
            _ => None,
        };
        if let Some(condition) = condition {
            let indented: String = css.lines().map(|l| format!("  {l}\n")).collect();
            css = format!("@media {condition} {{\n{indented}}}\n");
        }
        wrap(self.min, css)
    }

    fn strength(&self) -> u32 {
        u32::from(self.state.is_some_and(|s| s != State::ReducedMotion))
            + self.gate.as_ref().map_or(0, Gate::conditions)
    }
}

/// The blocks a gate needs after the ones already written: at every width, at rest and in every
/// state, what those do not give while the gate holds.
fn gate_blocks(bounds: &[u32], written: &mut Vec<Block>, gated: &GateLayers) {
    let environments = std::iter::once((None, &gated.rest)).chain(
        State::ALL
            .iter()
            .filter_map(|s| gated.states.get(s).map(|l| (Some(*s), l))),
    );
    for (state, layers) in environments {
        let holding = implied(state);
        for (i, layer) in layers.iter().enumerate() {
            // The winners in force, weakest first: specificity, then source order.
            let mut applied: Vec<(u32, usize, usize, &String, &String)> = Vec::new();
            for (at, b) in written.iter().enumerate() {
                if b.min.is_some_and(|m| m > bounds[i])
                    || b.state.is_some_and(|s| !holding.contains(&s))
                    || b.gate.as_ref().is_some_and(|g| *g != gated.gate)
                {
                    continue;
                }
                for (n, (p, v)) in b.decls.iter().enumerate() {
                    applied.push((b.strength(), at, n, p, v));
                }
            }
            applied.sort_unstable_by_key(|(strength, at, n, ..)| (*strength, *at, *n));
            let mut prev: BTreeMap<String, String> = BTreeMap::new();
            let mut order: Vec<String> = Vec::new();
            for (.., p, v) in applied {
                order.retain(|q| q != p);
                if v == REVERT {
                    prev.remove(p);
                } else {
                    prev.insert(p.clone(), v.clone());
                    order.push(p.clone());
                }
            }
            let decls = delta(&layer.order, &layer.decls, &prev, &order);
            if !decls.is_empty() {
                written.push(Block {
                    min: (i > 0).then(|| bounds[i]),
                    state,
                    gate: Some(gated.gate.clone()),
                    decls,
                });
            }
        }
    }
}

/// Plain CSS for an element whose declarations cannot be ordered as utilities.
pub fn recipe_css(
    name: &str,
    bounds: &[u32],
    rest: &[Layer],
    states: &BTreeMap<State, Vec<Layer>>,
    gates: &[GateLayers],
) -> String {
    let class = format!(".{name}");
    blocks(bounds, rest, states, gates)
        .iter()
        .map(|b| b.css(&class, ""))
        .collect()
}

/// Plain CSS for a pseudo-element of an element (`::before`, `::after`), at rest and behind each
/// gate.
pub fn pseudo_css(
    name: &str,
    pseudo: &str,
    bounds: &[u32],
    layers: &[Layer],
    gates: &[GateLayers],
) -> String {
    let (class, pseudo) = (format!(".{name}"), format!("::{pseudo}"));
    blocks(bounds, layers, &BTreeMap::new(), gates)
        .iter()
        .map(|b| b.css(&class, &pseudo))
        .collect()
}

/// Every width interval as a full layer, then each forced state as the declarations that differ,
/// then the same for the look behind each gate.
fn blocks(
    bounds: &[u32],
    rest: &[Layer],
    states: &BTreeMap<State, Vec<Layer>>,
    gates: &[GateLayers],
) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let min_of = |i: usize| (i > 0).then(|| bounds[i]);
    for (i, layer) in rest.iter().enumerate() {
        let decls = ordered(layer, if i == 0 { None } else { Some(&rest[i - 1]) });
        if !decls.is_empty() {
            blocks.push(Block {
                min: min_of(i),
                state: None,
                gate: None,
                decls,
            });
        }
    }
    let mut carried: BTreeMap<State, BTreeMap<String, Option<String>>> = BTreeMap::new();
    for state in State::ALL {
        let Some(layers) = states.get(&state) else {
            continue;
        };
        for (i, layer) in layers.iter().enumerate() {
            // What is in force when this state applies: the state it builds on (its full layer at
            // this interval) or the plain layer, plus what earlier intervals of this state carried.
            let mut effective = match state.parent().and_then(|p| states.get(&p)) {
                Some(parent) => parent[i].decls.clone(),
                None => rest[i].decls.clone(),
            };
            for (p, v) in carried.get(&state).into_iter().flatten() {
                match v {
                    Some(v) => {
                        effective.insert(p.clone(), v.clone());
                    }
                    None => {
                        effective.remove(p);
                    }
                }
            }
            let decls = delta(&layer.order, &layer.decls, &effective, &[]);
            let entry = carried.entry(state).or_default();
            for (p, v) in &decls {
                entry.insert(p.clone(), (v != REVERT).then(|| v.clone()));
            }
            if !decls.is_empty() {
                blocks.push(Block {
                    min: min_of(i),
                    state: Some(state),
                    gate: None,
                    decls,
                });
            }
        }
    }
    for gated in gates {
        gate_blocks(bounds, &mut blocks, gated);
    }
    blocks
}

/// A recipe made of utilities: `.name { @apply a b c; }`, over several lines when there are many.
/// Tailwind puts the utilities of one `@apply` in the order of their variants, as it does for the
/// classes of an element; several rules would apply one after the other.
pub fn apply_css(name: &str, classes: &[String]) -> String {
    let lines: Vec<String> = classes.chunks(6).map(|line| line.join(" ")).collect();
    format!(".{name} {{\n  @apply {};\n}}\n", lines.join("\n    "))
}

#[cfg(test)]
mod tests {
    use super::super::layers::place;
    use super::*;

    fn theme() -> Theme {
        let names = ["--color-ink".to_string()];
        Theme::from_definitions(names.iter(), Some(4.0))
    }

    fn layer(pairs: &[(&str, &str)]) -> Layer {
        Layer {
            decls: pairs
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            order: pairs.iter().map(|(a, _)| a.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn classes_carry_variants_and_collapse_equal_sides() {
        let rest = vec![
            layer(&[
                ("padding-top", "calc(var(--spacing) * 4)"),
                ("padding-right", "calc(var(--spacing) * 4)"),
                ("padding-bottom", "calc(var(--spacing) * 4)"),
                ("padding-left", "calc(var(--spacing) * 4)"),
                ("display", "none"),
                ("color", "var(--color-ink)"),
            ]),
            layer(&[
                ("padding-top", "calc(var(--spacing) * 8)"),
                ("padding-right", "calc(var(--spacing) * 4)"),
                ("padding-bottom", "calc(var(--spacing) * 4)"),
                ("padding-left", "calc(var(--spacing) * 4)"),
                ("color", "var(--color-ink)"),
            ]),
        ];
        let mut states = BTreeMap::new();
        states.insert(
            State::Hover,
            vec![
                layer(&[
                    ("display", "none"),
                    ("color", "red"),
                    ("padding-top", "calc(var(--spacing) * 4)"),
                    ("padding-right", "calc(var(--spacing) * 4)"),
                    ("padding-bottom", "calc(var(--spacing) * 4)"),
                    ("padding-left", "calc(var(--spacing) * 4)"),
                ]),
                layer(&[
                    ("padding-top", "calc(var(--spacing) * 8)"),
                    ("padding-right", "calc(var(--spacing) * 4)"),
                    ("padding-bottom", "calc(var(--spacing) * 4)"),
                    ("padding-left", "calc(var(--spacing) * 4)"),
                    ("color", "red"),
                ]),
            ],
        );
        let placed = place(&[0, 600], &rest, &states).placed;
        let classes = render_classes(&placed, &theme()).unwrap();
        assert!(classes.contains(&"p-4".to_string()), "{classes:?}");
        assert!(classes.contains(&"hidden".to_string()));
        assert!(classes.contains(&"text-ink".to_string()));
        assert!(
            classes.contains(&"min-[600px]:pt-8".to_string()),
            "{classes:?}"
        );
        assert!(
            classes.contains(&"min-[600px]:[display:revert]".to_string()),
            "{classes:?}"
        );
        assert!(
            classes.contains(&"hover:[color:red]".to_string()),
            "{classes:?}"
        );
    }

    #[test]
    fn unsafe_values_have_no_class_and_recipes_keep_order_and_reverts() {
        let placed = vec![Placed {
            min: None,
            state: None,
            gate: None,
            prop: "background".into(),
            value: Some("url(a]b.png)".into()),
        }];
        assert!(render_classes(&placed, &theme()).is_none());
        let rest = vec![
            layer(&[("background", "red"), ("background-color", "blue")]),
            layer(&[("background", "green")]),
        ];
        let css = recipe_css("hero", &[0, 600], &rest, &BTreeMap::new(), &[]);
        assert!(
            css.starts_with(".hero {\n  background: red;\n  background-color: blue;\n}"),
            "{css}"
        );
        assert!(css.contains("@media (width >= 600px) {\n  .hero {\n    background-color: revert;\n    background: green;\n  }\n}"), "{css}");
    }

    #[test]
    fn a_gate_is_written_on_the_part_or_through_its_group() {
        let gate = |variant: &str| Gate::parse(variant);
        let prefix = |min, state, g: &str| variant_prefix(min, state, gate(g).as_ref());
        assert_eq!(prefix(None, None, "data-open"), "data-open:");
        assert_eq!(
            prefix(Some(600), Some(State::Hover), "group-data-open/item"),
            "min-[600px]:group-data-open/item:hover:"
        );
        assert_eq!(
            prefix(Some(600), Some(State::ReducedMotion), "data-open"),
            "min-[600px]:motion-reduce:data-open:"
        );
    }

    /// The look behind a gate comes after the states in the file and is one attribute stronger
    /// than the class, so a state has to be written again where the gate would override it.
    #[test]
    fn a_recipe_writes_the_look_behind_a_gate_after_the_states() {
        let rest = vec![
            layer(&[("background", "red"), ("background-color", "blue")]),
            layer(&[("background", "green")]),
        ];
        let states = BTreeMap::from([(
            State::Hover,
            vec![
                layer(&[("background", "red"), ("background-color", "pink")]),
                layer(&[("background", "green")]),
            ],
        )]);
        let open = GateLayers {
            gate: Gate::parse("group-data-open/item").unwrap(),
            rest: vec![
                layer(&[("background", "red"), ("background-color", "white")]),
                layer(&[("background", "green"), ("opacity", "1")]),
            ],
            states: BTreeMap::from([(
                State::Hover,
                vec![
                    layer(&[("background", "red"), ("background-color", "pink")]),
                    layer(&[("background", "green"), ("opacity", "1")]),
                ],
            )]),
        };
        let css = recipe_css("hero", &[0, 600], &rest, &states, &[open]);
        let inside = ":where(.group\\/item)[data-open] .hero";
        assert!(
            css.contains(&format!("{inside} {{\n  background-color: white;\n}}")),
            "{css}"
        );
        assert!(
            css.contains(&format!("  {inside}:hover {{\n    background-color: pink;")),
            "{css}"
        );
        assert!(
            css.contains(&format!("  {inside} {{\n    background-color: revert;\n    background: green;\n    opacity: 1;")),
            "{css}"
        );
        let own = GateLayers {
            gate: Gate::parse("data-open").unwrap(),
            rest: vec![layer(&[("content", "'-'")])],
            states: BTreeMap::new(),
        };
        assert_eq!(
            pseudo_css(
                "icon",
                "after",
                &[0],
                &[layer(&[("content", "'+'")])],
                &[own]
            ),
            ".icon::after {\n  content: '+';\n}\n.icon[data-open]::after {\n  content: '-';\n}\n"
        );
    }

    #[test]
    fn apply_recipes_group_utilities() {
        let css = apply_css(
            "nav-link",
            &["flex".into(), "p-4".into(), "min-[600px]:p-8".into()],
        );
        assert_eq!(css, ".nav-link {\n  @apply flex p-4 min-[600px]:p-8;\n}\n");
        // One rule, however many there are: Tailwind orders variants within a rule only.
        let many: Vec<String> = (0..8).map(|n| format!("m-{n}")).collect();
        let lines = "  @apply m-0 m-1 m-2 m-3 m-4 m-5\n    m-6 m-7;\n";
        assert_eq!(apply_css("card", &many), format!(".card {{\n{lines}}}\n"));
    }
}
