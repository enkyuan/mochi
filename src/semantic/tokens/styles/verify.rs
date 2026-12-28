//! Equality proof for a translation: the author declarations of every element, at every
//! width interval and forced state, resolved from the original (tokenized) stylesheets must be
//! the same as those resolved from the translated output (compiled utilities + recipes) with
//! the elements carrying the new class names.

use super::super::capture::Snapshot;
use super::super::cascade::{Cascade, SheetInput};
use super::super::css::Sheet;
use super::super::verify::environment;
use super::classes;
use super::closing::Closed;
use super::contained::{InContainer, Queried};
use super::inherited::Inherited;
use super::layers::{ForcedDom, Layer, Overlay, Settle, State, layer_for, layer_of};
use super::normal::Normal;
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

/// Compare two layers by what they come to: the values of the same longhands, without those that
/// have no effect ([`Normal::layer`]).
fn compare(before: &Layer, after: &Layer, tag: &str, normal: &Normal) -> Comparison {
    let mut equal = 0;
    let mut different = Vec::new();
    let mut skipped = 0;
    let mut recovered = 0;
    let [before, after] = [before, after].map(|layer| normal.layer(layer, tag));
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
        let none = || "(none)".to_owned();
        match (before.decls.get(prop), after.decls.get(prop)) {
            (Some(b), Some(a)) if normal.same(prop, b, a) => equal += 1,
            // A key of Tailwind's theme that a class reads is a variable of the page.
            (None, Some(a)) if classes::is_default(prop, a) => {}
            (b, a) => different.push((
                prop.clone(),
                b.cloned().unwrap_or_else(none),
                a.cloned().unwrap_or_else(none),
            )),
        }
    }
    (equal, different, skipped, recovered)
}

/// What the output says on purpose where it departs from the primary capture's stylesheets, and
/// the looks each element is compared in.
pub struct Expected<'a> {
    /// The looks that ended up the way the capture shows them, with what a script did there.
    pub settle: &'a HashMap<usize, (Vec<usize>, Vec<Settle>)>,
    pub reveals: &'a HashMap<usize, RevealRanges>,
    /// Parts shown by assumption: the look, and the declarations dropped in it.
    pub shown: &'a HashMap<usize, (usize, Vec<Settle>)>,
    /// What takes closed panels out of sight, per width interval that starts at `bounds`.
    pub closed: &'a Closed,
    /// Custom properties that an element has from what is around it.
    pub said_again: &'a Inherited,
    pub bounds: &'a [u32],
    pub overlays: &'a [Overlay],
    pub switches: &'a SwitchPlan,
    /// The original's page for every look.
    pub pages: &'a Pages,
    /// The sizes of its container an element is looked at in.
    pub queried: &'a HashMap<usize, Queried>,
    pub normal: &'a Normal,
}

/// One look of an element: its place among them (first every state in the narrowest container), the
/// switches that are on, the original's page and the rebuilt one.
type OnBoth<'a> = (usize, &'a [usize], &'a Overrides, &'a Overrides);

#[allow(clippy::too_many_arguments)]
pub fn check(
    snapshot: &Snapshot,
    before_inputs: &[SheetInput<'_>],
    after: &Sheet,
    classes: &HashMap<usize, String>,
    styles: &HashMap<usize, String>,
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
            let sizes = expected.queried.get(&n).map_or(1, Queried::sizes);
            let all = (0..sizes).flat_map(|_| looks).enumerate();
            let on_both = all.map(|(at, (_, on))| {
                let original = expected.pages.at(expected.switches, n, on);
                (at, on.as_slice(), original, &rebuilt[on.as_slice()])
            });
            (n, on_both.collect())
        })
        .collect();
    // The size of the container and the state of the controls that a look stands for.
    let parts = |node: usize, look: usize| {
        let states = expected.switches.gates(node).len() + 1;
        (look / states, look % states)
    };
    let label = |node: usize, look: usize, state: Option<&str>| -> Option<String> {
        let (size, at) = parts(node, look);
        let within = expected.queried.get(&node).and_then(|q| q.within(size));
        let gate = at.checked_sub(1);
        let gate = gate.map(|at| expected.switches.gates(node)[at].gate.variant());
        let all = within.map(|w| w.variant()).into_iter().chain(gate);
        let all: Vec<String> = all.chain(state.map(str::to_string)).collect();
        (!all.is_empty()).then(|| all.join(":"))
    };
    let mut result = StyleCheck {
        widths: widths.to_vec(),
        states: states.iter().map(|s| s.variant().to_string()).collect(),
        ..Default::default()
    };
    let normal = expected.normal;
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
            let interval = expected.bounds.iter().rposition(|&b| b <= width);
            let interval = interval.unwrap_or(0);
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
                            styles: None,
                        };
                        let queried = expected.queried.get(&node);
                        let size = parts(node, look).0;
                        let before = InContainer {
                            inner: &before,
                            node,
                            queried,
                            width: interval,
                            size,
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
                            if o.gone.contains(&node) {
                                lb.hide();
                                result.overlay_compared += 1;
                                continue;
                            }
                            let Some(target) = o.layer(node, look, state) else {
                                continue;
                            };
                            lb = target.clone();
                            result.overlay_compared += 1;
                        }
                        if let Some((shown, plan)) = expected.shown.get(&node)
                            && *shown == parts(node, look).1
                        {
                            lb.apply_settle(plan);
                        }
                        if let Some((switch, decls)) = expected.closed.get(&node)
                            && !on.contains(switch)
                        {
                            lb.declare(&decls[interval]);
                        }
                        if let Some(props) = expected.said_again.get(&node) {
                            lb.leave_out(props);
                        }
                        let after = ForcedDom {
                            inner: &dom_after,
                            forced,
                            classes: Some(classes),
                            styles: Some(styles),
                        };
                        let after = InContainer {
                            inner: &after,
                            node,
                            queried,
                            width: interval,
                            size,
                        };
                        let la = layer_of(ca, &after, node, None);
                        result.element_states += 1;
                        let state = label(node, look, state.map(State::variant));
                        let tag = snapshot.element(node).map_or("", |e| e.tag.as_str());
                        result.add(snapshot, node, width, state, compare(&lb, &la, tag, normal));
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
                        styles: Some(styles),
                    };
                    let queried = expected.queried.get(node);
                    let size = parts(*node, look).0;
                    let dom_before = InContainer {
                        inner: &dom_before,
                        node: *node,
                        queried,
                        width: interval,
                        size,
                    };
                    let after = InContainer {
                        inner: &after,
                        node: *node,
                        queried,
                        width: interval,
                        size,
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
                        let tag = format!("::{key}");
                        result.add(
                            snapshot,
                            *node,
                            width,
                            state,
                            compare(&lb, &la, &tag, normal),
                        );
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
