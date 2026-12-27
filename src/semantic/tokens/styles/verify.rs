//! Equality proof for a translation: the author declarations of every element, at every
//! width interval and forced state, resolved from the original (tokenized) stylesheets must be
//! the same as those resolved from the translated output (compiled utilities + recipes) with
//! the elements carrying the new class names.

use super::super::capture::Snapshot;
use super::super::cascade::{Cascade, SheetInput};
use super::super::css::{self, Sheet};
use super::super::eval::Metrics;
use super::super::verify::{environment, signature};
use super::closing::Closed;
use super::layers::{ForcedDom, Layer, Overlay, REVERT, Settle, State, atoms, layer_for, layer_of};
use super::par;
use super::switches::{EditedDom, Look, Overrides, Pages, SwitchPlan};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone, Serialize)]
pub struct StyleDifference {
    pub width: u32,
    pub state: Option<String>,
    pub node: usize,
    pub element: String,
    pub property: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StyleCheck {
    pub widths: Vec<u32>,
    pub states: Vec<String>,
    pub element_states: usize,
    /// Pseudo-element comparisons among `element_states`.
    pub pseudo_elements: usize,
    pub compared: usize,
    pub equal: usize,
    pub different: usize,
    /// Properties skipped because a condition on them cannot be decided from a capture.
    pub skipped_uncertain: usize,
    /// Comparisons not counted because the "before" value was settled to the captured end state or recovered from the captured
    /// computed style (frozen at the resting value): the output carries the same text, so equality
    /// would be a self-comparison, not evidence.
    pub recovered_unverified: usize,
    /// Element-states compared against another captured viewport's own layer.
    pub overlay_compared: usize,
    pub samples: Vec<StyleDifference>,
}

impl StyleCheck {
    fn add(
        &mut self,
        snapshot: &Snapshot,
        node: usize,
        width: u32,
        state: Option<String>,
        (equal, different, skipped, recovered): Comparison,
    ) {
        self.recovered_unverified += recovered;
        self.equal += equal;
        self.skipped_uncertain += skipped;
        self.compared += equal + different.len();
        self.different += different.len();
        for (property, before, after) in different {
            if self.samples.len() < SAMPLES {
                self.samples.push(StyleDifference {
                    width,
                    state: state.clone(),
                    node,
                    element: describe(snapshot, node),
                    property,
                    before,
                    after,
                });
            }
        }
    }
}

/// Per node: `(from, to, plan)`, the reveal of the width intervals `from..to` (0 = unbounded).
pub type RevealRanges = Vec<(u32, u32, Vec<Settle>)>;

const SAMPLES: usize = 40;

fn describe(snapshot: &Snapshot, node: usize) -> String {
    let Some(e) = snapshot.element(node) else {
        return String::new();
    };
    let class = e
        .attributes
        .iter()
        .find(|(k, _)| k == "class")
        .map_or("", |(_, v)| v.as_str());
    let class: String = class.chars().take(50).collect();
    if class.is_empty() {
        e.tag.clone()
    } else {
        format!("{}.{}", e.tag, class.replace(' ', "."))
    }
}

/// Equal declarations, different ones `(property, before, after)`, undecidable and unverified.
type Comparison = (usize, Vec<(String, String, String)>, usize, usize);

/// Does a `revert` that comes later take something from this declaration?
fn cut(layer: &Layer, prop: &str) -> bool {
    let after = layer.order.iter().rev().take_while(|p| *p != prop);
    let mut reverted = after.filter(|p| layer.decls.get(*p).is_some_and(|v| v == REVERT));
    reverted.any(|p| !atoms(p).is_disjoint(&atoms(prop)))
}

/// Compare two layers; `revert` means "no author declaration" on either side.
fn compare(before: &Layer, after: &Layer, metrics: &Metrics) -> Comparison {
    let mut equal = 0;
    let mut different = Vec::new();
    let mut skipped = 0;
    let mut recovered = 0;
    let props: BTreeSet<&String> = before.decls.keys().chain(after.decls.keys()).collect();
    for prop in props {
        if before.recovered.iter().any(|r| r == prop) || before.settled.iter().any(|r| r == prop) {
            recovered += 1;
            continue;
        }
        if before.uncertain.contains(prop) || after.uncertain.contains(prop) {
            skipped += 1;
            continue;
        }
        let [b, a] = [before, after].map(|layer| layer.decls.get(prop).filter(|v| *v != REVERT));
        // `border-left` where a later `border-left-width: revert` took the width from it.
        if b.is_some() && a.is_some() && !cut(before, prop) && cut(after, prop) {
            different.push((
                prop.clone(),
                b.cloned().unwrap_or_default(),
                "(in part)".into(),
            ));
            continue;
        }
        match (b, a) {
            (None, None) => {}
            (Some(b), Some(a)) if b == a => equal += 1,
            (Some(b), Some(a)) => {
                let (sb, sa) = (
                    signature(prop, &css::parse_components(b), metrics),
                    signature(prop, &css::parse_components(a), metrics),
                );
                if sb == sa {
                    equal += 1;
                } else {
                    different.push((prop.clone(), b.clone(), a.clone()));
                }
            }
            (Some(b), None) => different.push((prop.clone(), b.clone(), "(none)".into())),
            (None, Some(a)) => different.push((prop.clone(), "(none)".into(), a.clone())),
        }
    }
    (equal, different, skipped, recovered)
}

/// What the output says on purpose where it departs from the primary capture's stylesheets, and
/// the looks each element is compared in.
pub struct Expected<'a> {
    /// The looks that ended up the way the capture shows them, with what a script did there.
    pub settle: &'a HashMap<usize, (Vec<Look>, Vec<Settle>)>,
    pub reveals: &'a HashMap<usize, RevealRanges>,
    /// Parts shown by assumption: the look, and the declarations dropped in it.
    pub shown: &'a HashMap<usize, (Look, Vec<Settle>)>,
    /// What takes closed panels out of sight, per width interval that starts at `bounds`.
    pub closed: &'a Closed,
    pub bounds: &'a [u32],
    pub overlays: &'a [Overlay],
    pub switches: &'a SwitchPlan,
    /// The original's page for every look.
    pub pages: &'a Pages,
}

/// One look of an element: the switches that are on, the original's page and the rebuilt one.
type OnBoth<'a> = (Look, &'a [usize], &'a Overrides, &'a Overrides);

#[allow(clippy::too_many_arguments)]
pub fn check(
    snapshot: &Snapshot,
    before_inputs: &[SheetInput<'_>],
    after: &Sheet,
    classes: &HashMap<usize, String>,
    nodes: &[usize],
    widths: &[u32],
    states: &BTreeSet<State>,
    state_nodes: &(dyn Fn(usize) -> bool + Sync),
    pseudo_nodes: &[(usize, Vec<String>)],
    expected: &Expected<'_>,
) -> StyleCheck {
    let overlays = expected.overlays;
    // Every element's looks with both pages: the original with what its script changes, the rebuilt
    // one with the attributes its parts carry.
    let looks_of: HashMap<usize, Vec<(Look, Vec<usize>)>> = (nodes.iter())
        .map(|&n| (n, expected.switches.looks(n)))
        .collect();
    let sets: BTreeSet<&[usize]> = (looks_of.values().flatten())
        .map(|(_, on)| on.as_slice())
        .collect();
    let rebuilt = expected.switches.rebuilt(snapshot, sets);
    let looks: HashMap<usize, Vec<OnBoth<'_>>> = (looks_of.iter())
        .map(|(&n, looks)| {
            let on_both = looks.iter().map(|(look, on)| {
                let original = expected.pages.at(expected.switches, n, on);
                (*look, on.as_slice(), original, &rebuilt[on.as_slice()])
            });
            (n, on_both.collect())
        })
        .collect();
    let label = |node: usize, look: Look, state: Option<&str>| -> Option<String> {
        let gate = match look {
            Look::Resting => None,
            Look::Gated(at) => Some(expected.switches.gates(node)[at].gate.variant()),
        };
        match (gate, state) {
            (Some(g), Some(s)) => Some(format!("{g}:{s}")),
            (g, s) => g.or(s.map(str::to_string)),
        }
    };
    let mut result = StyleCheck {
        widths: widths.to_vec(),
        states: states.iter().map(|s| s.variant().to_string()).collect(),
        ..Default::default()
    };
    let metrics = Metrics {
        font_size: 16.0,
        root_font_size: snapshot.root_font_size_px().unwrap_or(16.0),
        vw: f64::from(snapshot.width),
        vh: f64::from(snapshot.height),
        layout_rounding: false,
    };
    let after_inputs = [SheetInput {
        sheet: after,
        index: 0,
        media: "",
    }];
    // Widths that activate the same rules on both sides compare the same thing: check one of each.
    let reduced_motion = states.contains(&State::ReducedMotion);
    let mut seen: BTreeSet<Vec<Vec<u8>>> = BTreeSet::new();
    let unique: Vec<u32> = widths
        .iter()
        .copied()
        .filter(|&w| {
            let mut env = environment(snapshot);
            env.width = f64::from(w);
            let mut fp = vec![
                Cascade::build(before_inputs, &env).fingerprint(),
                Cascade::build(&after_inputs, &env).fingerprint(),
            ];
            // Widths that follow another capture's layer are a different comparison.
            fp.push(
                overlays
                    .iter()
                    .map(|o| u8::from(w >= o.lo && (o.hi == 0 || w < o.hi)))
                    .collect(),
            );
            if reduced_motion {
                env.reduced_motion = true;
                fp.push(Cascade::build(before_inputs, &env).fingerprint());
                fp.push(Cascade::build(&after_inputs, &env).fingerprint());
            }
            seen.insert(fp)
        })
        .collect();
    let parts: Vec<StyleCheck> = par::map_with(
        &unique,
        || (),
        |(), &width| {
            let mut result = StyleCheck::default();
            let mut env = environment(snapshot);
            env.width = f64::from(width);
            let cascade_before = Cascade::build(before_inputs, &env);
            let cascade_after = Cascade::build(&after_inputs, &env);
            env.reduced_motion = true;
            let reduced_before = Cascade::build(before_inputs, &env);
            let reduced_after = Cascade::build(&after_inputs, &env);
            let mut scenarios: Vec<Option<State>> = vec![None];
            scenarios.extend(states.iter().copied().map(Some));
            for state in scenarios {
                for &node in nodes {
                    if state.is_some() && !state_nodes(node) {
                        continue;
                    }
                    let is_motion = state == Some(State::ReducedMotion);
                    let forced = state.filter(|_| !is_motion).map(|s| (node, s));
                    let (cb, ca) = if is_motion {
                        (&reduced_before, &reduced_after)
                    } else {
                        (&cascade_before, &cascade_after)
                    };
                    for &(look, on, original, rebuilt) in &looks[&node] {
                        let dom_before = EditedDom {
                            inner: snapshot,
                            overrides: original,
                        };
                        let dom_after = EditedDom {
                            inner: snapshot,
                            overrides: rebuilt,
                        };
                        let recover = snapshot.computed(node);
                        let before = ForcedDom {
                            inner: &dom_before,
                            forced,
                            classes: None,
                        };
                        let mut lb = layer_of(cb, &before, node, recover);
                        if let Some((looks, plan)) = expected.settle.get(&node)
                            && looks.contains(&look)
                        {
                            lb.apply_settle(plan);
                        }
                        // Reveals are decided per group of widths: only the one active at this
                        // width.
                        for (from, to, plan) in expected.reveals.get(&node).into_iter().flatten() {
                            if width >= *from && (*to == 0 || width < *to) {
                                lb.apply_settle(plan);
                            }
                        }
                        // Widths that follow another captured viewport compare with that capture's
                        // own layer of the paired element.
                        for o in overlays {
                            if width < o.lo || (o.hi != 0 && width >= o.hi) {
                                continue;
                            }
                            let Some(target) = o.layer(node, look, state) else {
                                continue;
                            };
                            lb = target.clone();
                            result.overlay_compared += 1;
                        }
                        if let Some((shown, plan)) = expected.shown.get(&node)
                            && *shown == look
                        {
                            lb.apply_settle(plan);
                        }
                        if let Some((switch, decls)) = expected.closed.get(&node)
                            && !on.contains(switch)
                        {
                            let at = expected.bounds.iter().rposition(|&b| b <= width);
                            lb.declare(&decls[at.unwrap_or(0)]);
                        }
                        let after = ForcedDom {
                            inner: &dom_after,
                            forced,
                            classes: Some(classes),
                        };
                        let la = layer_of(ca, &after, node, None);
                        result.element_states += 1;
                        let state = label(node, look, state.map(State::variant));
                        result.add(snapshot, node, width, state, compare(&lb, &la, &metrics));
                    }
                }
            }
            // ::before / ::after at rest.
            for (node, keys) in pseudo_nodes {
                for &(look, _, original, rebuilt) in &looks[node] {
                    let dom_before = EditedDom {
                        inner: snapshot,
                        overrides: original,
                    };
                    let dom_after = EditedDom {
                        inner: snapshot,
                        overrides: rebuilt,
                    };
                    let after = ForcedDom {
                        inner: &dom_after,
                        forced: None,
                        classes: Some(classes),
                    };
                    for key in keys {
                        let recover = snapshot
                            .element(*node)
                            .and_then(|e| e.pseudo.get(key))
                            .map(|s| &snapshot.styles[*s]);
                        let lb = layer_for(&cascade_before, &dom_before, *node, Some(key), recover);
                        let la = layer_for(&cascade_after, &after, *node, Some(key), None);
                        result.element_states += 1;
                        result.pseudo_elements += 1;
                        let state = label(*node, look, Some(&format!("::{key}")));
                        result.add(snapshot, *node, width, state, compare(&lb, &la, &metrics));
                    }
                }
            }
            result
        },
    );
    for part in parts {
        result.element_states += part.element_states;
        result.pseudo_elements += part.pseudo_elements;
        result.compared += part.compared;
        result.equal += part.equal;
        result.different += part.different;
        result.skipped_uncertain += part.skipped_uncertain;
        result.recovered_unverified += part.recovered_unverified;
        result.overlay_compared += part.overlay_compared;
        let room = SAMPLES.saturating_sub(result.samples.len());
        result.samples.extend(part.samples.into_iter().take(room));
    }
    result
}

/// Rule counts that explain what a resting, self-state analysis cannot reach.
pub fn unreachable_state_rules(cascade: &Cascade) -> (usize, Vec<String>) {
    use super::super::selector::Simple;
    fn has_state(simples: &[Simple]) -> bool {
        simples.iter().any(|s| match s {
            Simple::Pseudo(n) => matches!(
                n.as_str(),
                "hover" | "active" | "focus" | "focus-visible" | "focus-within"
            ),
            Simple::Is(l) | Simple::Where(l) | Simple::Not(l) | Simple::Has(l) => {
                l.0.iter()
                    .any(|c| c.compounds.iter().any(|k| has_state(&k.simples)))
            }
            _ => false,
        })
    }
    let mut count = 0;
    let mut samples = BTreeMap::new();
    for rule in &cascade.rules {
        let c = &rule.complex;
        let Some((last, rest)) = c.compounds.split_last() else {
            continue;
        };
        let on_ancestor = rest.iter().any(|k| has_state(&k.simples));
        let on_pseudo_element = last.pseudo_element().is_some() && has_state(&last.simples);
        // `.card:has(a:hover)`: the state sits on a descendant, which is never forced here.
        let on_descendant = last.simples.iter().any(|s| match s {
            Simple::Has(l) => {
                l.0.iter()
                    .any(|c| c.compounds.iter().any(|k| has_state(&k.simples)))
            }
            _ => false,
        });
        if on_ancestor || on_pseudo_element || on_descendant {
            count += 1;
            if samples.len() < 8 {
                samples.insert(c.to_css(), ());
            }
        }
    }
    (count, samples.into_keys().collect())
}
