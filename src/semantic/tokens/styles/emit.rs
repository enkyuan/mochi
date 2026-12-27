//! Placements -> class lists, and plain-CSS recipes for what utilities cannot express
//! unambiguously (overlapping shorthands, pseudo-elements, unsafe values).

use super::super::css;
use super::base::Floor;
use super::classes::{self, Theme};
use super::layers::{Layer, Placed, REVERT, State, Widths, implied, overlaps};
use super::switches::Gate;
use std::collections::{BTreeMap, BTreeSet};

/// `min-[600px]:data-open:hover:`; reduced motion is a condition of the page and comes before the
/// element's own.
pub fn variant_prefix(widths: Widths, state: Option<State>, gate: Option<&Gate>) -> String {
    let mut out = widths.variants();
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
    type Variant<'a> = (Option<&'a Gate>, Widths, Option<State>);
    let mut groups: BTreeMap<Variant<'_>, BTreeMap<&str, &Option<String>>> = BTreeMap::new();
    for p in placed {
        groups
            .entry((p.gate.as_ref(), p.widths, p.state))
            .or_default()
            .insert(p.prop.as_str(), &p.value);
    }
    let mut out = Vec::new();
    for ((gate, widths, state), mut props) in groups {
        let prefix = variant_prefix(widths, state, gate);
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

fn wrap(condition: &str, inner: &str) -> String {
    let indented: String = inner.lines().map(|l| format!("  {l}\n")).collect();
    format!("@media {condition} {{\n{indented}}}\n")
}

/// Rules that follow each other and are for the same widths share an `@media`.
fn written(blocks: &[Block], class: &str, pseudo: &str) -> String {
    let together = blocks.chunk_by(|a, b| a.widths == b.widths);
    let css = together.map(|blocks| {
        let rules: String = blocks.iter().map(|b| b.css(class, pseudo)).collect();
        match blocks[0].widths.media() {
            Some(condition) => wrap(&condition, &rules),
            None => rules,
        }
    });
    css.collect()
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
    widths: Widths,
    state: Option<State>,
    gate: Option<Gate>,
    decls: Vec<(String, String)>,
}

impl Block {
    /// Without its widths. `pseudo` is written after every condition on the element:
    /// `.icon[data-open]::after`.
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
            css = wrap(condition, &css);
        }
        css
    }

    fn strength(&self) -> u32 {
        u32::from(self.state.is_some_and(|s| s != State::ReducedMotion))
            + self.gate.as_ref().map_or(0, Gate::conditions)
    }
}

/// The declarations that the blocks give an element at one width, in one state, while `gate`
/// holds, and their order: the winners by specificity, then by source order. One that something
/// written later took a part of is empty here: it has to be written again. The base layer comes
/// before all of them.
fn in_force(
    written: &[Block],
    width: u32,
    states: &[State],
    gate: Option<&Gate>,
    floor: Option<&Layer>,
) -> (BTreeMap<String, String>, Vec<String>) {
    let applies = |b: &&Block| {
        b.widths.hold(width)
            && b.state.is_none_or(|s| states.contains(&s))
            && b.gate.as_ref().is_none_or(|g| Some(g) == gate)
    };
    let mut applied: Vec<&Block> = written.iter().filter(applies).collect();
    applied.sort_by_key(|b| b.strength());
    let mut now = floor.map(|f| f.decls.clone()).unwrap_or_default();
    let mut order = floor.map(|f| f.order.clone()).unwrap_or_default();
    for (p, v) in applied.iter().flat_map(|b| &b.decls) {
        order.retain(|q| q != p);
        if v != REVERT {
            now.insert(p.clone(), v.clone());
            order.push(p.clone());
            continue;
        }
        now.remove(p);
        for q in order.iter().filter(|q| overlaps(p, q)) {
            now.insert(q.clone(), String::new());
        }
    }
    (now, order)
}

/// The blocks that an element needs in one state and behind one gate after the ones already
/// written, for the widths at which it does ([`super::layers::place`] says why).
fn state_blocks(
    bounds: &[u32],
    floor: &Floor,
    written: &mut Vec<Block>,
    state: Option<State>,
    gate: Option<&Gate>,
    layers: &[Layer],
) {
    let holding = implied(state);
    type Declared = (String, String);
    // By interval, what is to be written on top of the blocks so far.
    let needed: Vec<Vec<Declared>> = (bounds.iter().zip(layers).enumerate())
        .map(|(i, (&width, layer))| {
            let floor = floor.at(i, state);
            let (now, order) = in_force(written, width, &holding, gate, floor);
            free(delta(&layer.order, &layer.decls, &now, &order), floor)
        })
        .collect();
    // Declarations that write to the same longhand stay together, in their order.
    let names: BTreeSet<&str> = needed.iter().flatten().map(|(p, _)| p.as_str()).collect();
    let bound: BTreeSet<&str> = (names.iter().copied())
        .filter(|p| names.iter().any(|q| q != p && overlaps(p, q)))
        .collect();
    let together: Vec<Vec<&Declared>> = (needed.iter())
        .map(|all| {
            all.iter()
                .filter(|(p, _)| bound.contains(p.as_str()))
                .collect()
        })
        .collect();
    let value_at = |i: usize, prop: &str| {
        let found = needed.get(i)?.iter().find(|(p, _)| p == prop);
        found.map(|(_, value)| value)
    };
    // Where the value that a property has at an interval ends; one that the next interval has
    // anyway may as well go on through it.
    let end_of = |from: usize, prop: &str| {
        let mut last = value_at(from, prop);
        let mut end = from + 1;
        while end < layers.len() {
            let goes_on = value_at(end, prop).or_else(|| {
                let same = last.filter(|v| *v != REVERT);
                same.filter(|v| layers[end].decls.get(prop) == Some(*v))
            });
            if goes_on.is_none() {
                break;
            }
            last = goes_on;
            end += 1;
        }
        end
    };
    let mut carried: BTreeMap<&str, (&str, usize)> = BTreeMap::new();
    for (i, all) in needed.iter().enumerate() {
        carried.retain(|_, (_, end)| *end > i);
        let mut blocks: BTreeMap<usize, Vec<Declared>> = BTreeMap::new();
        let repeated = i > 0 && together[i] == together[i - 1];
        let same = together[i..].iter().take_while(|t| **t == together[i]);
        let until = i + same.count();
        for (prop, value) in all {
            let end = if bound.contains(prop.as_str()) {
                if repeated {
                    continue;
                }
                until
            } else {
                let end = carried.get(prop.as_str()).map(|(_, end)| *end);
                let end = end.unwrap_or_else(|| end_of(i, prop));
                if carried
                    .insert(prop, (value, end))
                    .is_some_and(|(v, _)| v == value)
                {
                    continue;
                }
                end
            };
            blocks
                .entry(end)
                .or_default()
                .push((prop.clone(), value.clone()));
        }
        written.extend(blocks.into_iter().map(|(end, decls)| Block {
            widths: Widths::of(bounds, i, end),
            state,
            gate: gate.cloned(),
            decls,
        }));
    }
}

/// Without the declarations that an `!important` one of the base layer decides.
fn free(decls: Vec<(String, String)>, floor: Option<&Layer>) -> Vec<(String, String)> {
    let mut decls = decls;
    decls.retain(|(p, _)| floor.is_none_or(|f| !f.forced.contains(p)));
    decls
}

/// Plain CSS for an element whose declarations cannot be ordered as utilities.
pub fn recipe_css(
    name: &str,
    bounds: &[u32],
    floor: &Floor,
    rest: &[Layer],
    states: &BTreeMap<State, Vec<Layer>>,
    gates: &[GateLayers],
) -> String {
    written(
        &blocks(bounds, floor, rest, states, gates),
        &format!(".{name}"),
        "",
    )
}

/// Plain CSS for a pseudo-element of an element (`::before`, `::after`), at rest and behind each
/// gate.
pub fn pseudo_css(
    name: &str,
    pseudo: &str,
    bounds: &[u32],
    floor: &Floor,
    layers: &[Layer],
    gates: &[GateLayers],
) -> String {
    let blocks = blocks(bounds, floor, layers, &BTreeMap::new(), gates);
    written(&blocks, &format!(".{name}"), &format!("::{pseudo}"))
}

/// The states an element was resolved in: one that builds on another comes after it.
fn in_order(states: &BTreeMap<State, Vec<Layer>>) -> impl Iterator<Item = (State, &Vec<Layer>)> {
    let all = State::ALL.into_iter();
    all.filter_map(|s| Some((s, states.get(&s)?)))
}

/// Every width interval as the declarations that differ from the one before, then each forced
/// state as those that differ from the look at rest, then the same for the look behind each gate.
fn blocks(
    bounds: &[u32],
    floor: &Floor,
    rest: &[Layer],
    states: &BTreeMap<State, Vec<Layer>>,
    gates: &[GateLayers],
) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    for (i, layer) in rest.iter().enumerate() {
        let floor = floor.at(i, None);
        let (now, order) = in_force(&blocks, bounds[i], &[], None, floor);
        let decls = free(delta(&layer.order, &layer.decls, &now, &order), floor);
        if !decls.is_empty() {
            blocks.push(Block {
                widths: Widths {
                    min: (i > 0).then(|| bounds[i]),
                    max: None,
                },
                state: None,
                gate: None,
                decls,
            });
        }
    }
    let ungated = in_order(states).map(|(state, layers)| (None, Some(state), layers));
    let gated = gates.iter().flat_map(|g| {
        let states = in_order(&g.states).map(|(state, layers)| (Some(state), layers));
        let looks = std::iter::once((None, &g.rest)).chain(states);
        looks.map(|(state, layers)| (Some(&g.gate), state, layers))
    });
    for (gate, state, layers) in ungated.chain(gated) {
        state_blocks(bounds, floor, &mut blocks, state, gate, layers);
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
        let placed = place(&[0, 600], &Floor::default(), &rest, &states).placed;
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
            widths: Widths::default(),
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
        let css = recipe_css(
            "hero",
            &[0, 600],
            &Floor::default(),
            &rest,
            &BTreeMap::new(),
            &[],
        );
        assert!(
            css.starts_with(".hero {\n  background: red;\n  background-color: blue;\n}"),
            "{css}"
        );
        assert!(css.contains("@media (width >= 600px) {\n  .hero {\n    background-color: revert;\n    background: green;\n  }\n}"), "{css}");
    }

    #[test]
    fn a_gate_is_written_on_the_part_or_through_its_group() {
        let gate = |variant: &str| Gate::parse(variant);
        let prefix = |min, state, g: &str| {
            let widths = Widths { min, max: None };
            variant_prefix(widths, state, gate(g).as_ref())
        };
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
        let css = recipe_css(
            "hero",
            &[0, 600],
            &Floor::default(),
            &rest,
            &states,
            &[open],
        );
        let expected = r"
.hero {
  background: red;
  background-color: blue;
}
@media (width >= 600px) {
  .hero {
    background-color: revert;
    background: green;
  }
}
@media (width < 600px) {
  @media (hover: hover) {
    .hero:hover {
      background-color: pink;
    }
  }
  :where(.group\/item)[data-open] .hero {
    background-color: white;
  }
}
@media (width >= 600px) {
  :where(.group\/item)[data-open] .hero {
    opacity: 1;
  }
}
@media (width < 600px) {
  @media (hover: hover) {
    :where(.group\/item)[data-open] .hero:hover {
      background-color: pink;
    }
  }
}
";
        assert_eq!(css, expected.trim_start());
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
                &Floor::default(),
                &[layer(&[("content", "'+'")])],
                &[own]
            ),
            ".icon::after {\n  content: '+';\n}\n.icon[data-open]::after {\n  content: '-';\n}\n"
        );
    }

    /// `border-left-width: revert` leaves nothing of the width that a weaker `border-left` gave,
    /// and what holds at some widths only is not said again for the others.
    #[test]
    fn a_shorthand_is_written_again_where_a_part_of_it_was_taken_back() {
        let one = |pairs: &[(&str, &str)]| vec![layer(pairs)];
        let open = |rest: Vec<Layer>, hover: Vec<Layer>| GateLayers {
            gate: Gate::parse("data-open").unwrap(),
            rest,
            states: BTreeMap::from([(State::Hover, hover)]),
        };
        let css = recipe_css(
            "tab",
            &[0],
            &Floor::default(),
            &one(&[("border-left", "6px solid"), ("border-left-width", "1px")]),
            &BTreeMap::new(),
            &[open(
                one(&[("border-left", "6px solid")]),
                one(&[("border-left", "6px solid"), ("color", "red")]),
            )],
        );
        let gated = css.split_once("}\n").expect("two rules").1;
        assert_eq!(
            gated,
            ".tab[data-open] {\n  border-left-width: revert;\n  border-left: 6px solid;\n}\n\
             @media (hover: hover) {\n  .tab[data-open]:hover {\n    color: red;\n  }\n}\n"
        );
        let bounds = [0, 600, 900];
        let plain = || layer(&[("color", "red")]);
        let both = |width: &str| {
            layer(&[
                ("color", "red"),
                ("border", "1px solid"),
                ("border-width", width),
            ])
        };
        let css = recipe_css(
            "tab",
            &bounds,
            &Floor::default(),
            &[plain(), plain(), plain()],
            &BTreeMap::new(),
            &[open(
                vec![both("2px"), both("2px"), plain()],
                vec![both("2px"), both("4px"), plain()],
            )],
        );
        let gated = css.split_once("}\n").expect("rules").1;
        let expected = "
@media (width < 900px) {
  .tab[data-open] {
    border: 1px solid;
    border-width: 2px;
  }
}
@media (width >= 600px) and (width < 900px) {
  @media (hover: hover) {
    .tab[data-open]:hover {
      border-width: 4px;
    }
  }
}
";
        assert_eq!(gated, expected.trim_start());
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
